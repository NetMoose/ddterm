use crate::i18n::{Catalog, Msg};
use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use vte4::prelude::*;

use crate::{
    preferences::Preferences,
    settings_panel::{PreferenceChange, SettingsPanel},
    tab_titles::format_title,
    terminal_search::TerminalSearch,
    x11,
};

const WINDOW_CSS: &str = "
    .ddterm-version { font-size: smaller; }
    window.ddterm-window, notebook.ddterm-tabs, notebook.ddterm-tabs > stack,
    notebook.ddterm-tabs vte-terminal {
        background-color: transparent;
        background-image: none;
    }
    notebook.ddterm-tabs > header, .ddterm-settings, .ddterm-search {
        background-color: @theme_bg_color;
        color: @theme_fg_color;
    }
";

struct Tab {
    terminal: vte4::Terminal,
    spawn_cancel: gio::Cancellable,
    title_label: gtk::Label,
    number: u64,
    close: gtk::Button,
    manual_title: RefCell<Option<String>>,
    shell_pid: Cell<Option<glib::Pid>>,
    activity_marker: gtk::Label,
    activity_grid: Cell<(i64, i64)>,
    close_prompt: RefCell<Option<gio::Cancellable>>,
}

impl Tab {
    fn refresh_title(&self, preferences: &Preferences, c: &Catalog) {
        let manual_title = self.manual_title.borrow();
        let title = if let Some(title) = manual_title.as_ref() {
            title.clone()
        } else if preferences.use_vte_titles {
            let directory = self
                .terminal
                .current_directory_uri()
                .and_then(|uri| glib::filename_from_uri(&uri).ok())
                .map(|(path, _)| path)
                .or_else(|| {
                    let pid = self.shell_pid.get()?;
                    fs::read_link(format!("/proc/{}/cwd", pid.0)).ok()
                });
            let title = self.terminal.window_title();
            format_title(
                preferences.tab_title_format,
                title.as_deref(),
                directory.as_deref(),
                &glib::home_dir(),
                &c.title(self.number),
            )
        } else {
            c.title(self.number)
        };
        if self.title_label.label() != title.as_str() {
            self.title_label.set_label(&title);
        }
        self.title_label.set_tooltip_text(Some(&title));
    }

    fn shell_directory(&self) -> Option<PathBuf> {
        let pid = self.shell_pid.get()?;
        fs::read_link(format!("/proc/{}/cwd", pid.0)).ok()
    }

    fn local_directory(&self) -> Option<PathBuf> {
        let directory = if let Some(uri) = self.terminal.current_directory_uri() {
            let (path, host) = glib::filename_from_uri(&uri).ok()?;
            if let Some(host) = host
                && !host.is_empty()
                && !host.eq_ignore_ascii_case("localhost")
                && !host.eq_ignore_ascii_case(&glib::host_name())
            {
                return None;
            }
            path
        } else {
            self.shell_directory()?
        };
        (directory.is_absolute() && directory.is_dir()).then_some(directory)
    }

    fn needs_close_confirmation(&self) -> bool {
        let Some(pid) = self.shell_pid.get() else {
            return false;
        };
        let stat = fs::read_to_string(format!("/proc/{}/stat", pid.0)).ok();
        let Some((group, foreground)) = stat.as_deref().and_then(terminal_process_groups) else {
            return true;
        };
        group != foreground
    }
}

fn terminal_process_groups(stat: &str) -> Option<(i32, i32)> {
    let (_, fields) = stat.rsplit_once(')')?;
    // The fields following comm are state, ppid, pgrp, session, tty_nr and tpgid.
    let mut fields = fields.split_whitespace();
    let group: i32 = fields.nth(2)?.parse().ok()?;
    let foreground: i32 = fields.nth(2)?.parse().ok()?;
    (group > 0 && foreground > 0).then_some((group, foreground))
}

pub(crate) fn tooltip(widget: &impl IsA<gtk::Widget>, label: &str) {
    widget.set_tooltip_text(Some(label));
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(label)]);
}

pub(crate) struct TerminalWindow {
    catalog: RefCell<Catalog>,
    add_button: gtk::Button,
    settings_button: gtk::ToggleButton,
    window: gtk::ApplicationWindow,
    notebook: gtk::Notebook,
    panel: SettingsPanel,
    search: Rc<TerminalSearch>,
    preferences: RefCell<Preferences>,
    default_background: gdk::RGBA,
    is_x11: bool,
    tabs: RefCell<Vec<Tab>>,
    next_tab_number: Cell<u64>,
}

impl TerminalWindow {
    pub(crate) fn new(app: &gtk::Application) -> Rc<Self> {
        let preferences = Preferences::load();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let notebook = gtk::Notebook::builder()
            .hexpand(true)
            .vexpand(true)
            .scrollable(true)
            .show_border(false)
            .build();
        notebook.add_css_class("ddterm-tabs");
        let search = TerminalSearch::new();
        let terminal_area = gtk::Box::new(gtk::Orientation::Vertical, 0);
        terminal_area.append(&search.widget);
        terminal_area.append(&notebook);
        content.append(&terminal_area);
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("ddterm")
            .default_width(900)
            .default_height(preferences.wayland_height)
            .hide_on_close(true)
            .child(&content)
            .build();
        window.add_css_class("ddterm-window");

        let display = gtk::prelude::WidgetExt::display(&window);
        let is_x11 = display.is::<gdk_x11::X11Display>();
        if is_x11 {
            window.set_decorated(false);
        }
        let css = gtk::CssProvider::new();
        css.load_from_data(WINDOW_CSS);
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let terminal = vte4::Terminal::new();
        let default_font = terminal
            .font()
            .unwrap_or_else(|| pango::FontDescription::from_string("Monospace 12"));
        let default_background = terminal.color_background_for_draw();
        let scroll_defaults = (
            i32::try_from(terminal.scrollback_lines()).unwrap_or(i32::MAX),
            terminal.is_scroll_on_output(),
        );
        // VTE's default foreground comes from its built-in ANSI palette.
        let default_foreground = gdk::RGBA::new(0.75, 0.75, 0.75, 1.0);
        let add_button = gtk::Button::builder()
            .label("+")
            .action_name("win.new-tab")
            .build();

        let settings_button = gtk::ToggleButton::new();
        let controller = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let weak = weak.clone();
            let panel = SettingsPanel::new(
                &preferences,
                &default_font,
                default_foreground,
                default_background,
                scroll_defaults,
                is_x11,
                move |change| {
                    if let Some(window) = weak.upgrade() {
                        window.update_preferences(change);
                    }
                },
            );
            panel.widget.set_visible(false);
            content.append(&panel.widget);
            Self {
                catalog: RefCell::new(Catalog::load(&preferences.language)),
                settings_button,
                add_button,
                window,
                notebook,
                panel,
                search,
                preferences: RefCell::new(preferences),
                default_background,
                is_x11,
                tabs: RefCell::new(Vec::new()),
                next_tab_number: Cell::new(1),
            }
        });

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let weak = Rc::downgrade(&controller);
        controller.settings_button.connect_toggled(move |button| {
            if let Some(window) = weak.upgrade() {
                window.panel.widget.set_visible(button.is_active());
                if !button.is_active() {
                    window.focus_active_terminal();
                }
            }
        });
        controls.append(&controller.add_button);
        controls.append(&controller.settings_button);
        controller
            .notebook
            .set_action_widget(&controls, gtk::PackType::End);
        controller.install_action(app, "new-tab", "<Control><Shift>t", Self::add_tab);
        controller.install_action(app, "close-tab", "<Control><Shift>w", |window| {
            if let Some(terminal) = window.active_terminal() {
                window.request_close_tab(&terminal);
            }
        });
        controller.install_action(app, "search", "<Control><Shift>f", |window| {
            if let Some(terminal) = window.active_terminal() {
                window.search.open(terminal);
            }
        });
        controller.install_action(app, "previous-tab", "<Control>Page_Up", |window| {
            window.cycle_tab(-1);
        });
        controller.install_action(app, "next-tab", "<Control>Page_Down", |window| {
            window.cycle_tab(1);
        });

        let weak = Rc::downgrade(&controller);
        controller.notebook.connect_switch_page(move |_, page, _| {
            if let Some(window) = weak.upgrade() {
                window.search.close(false);
                if let Some(terminal) = page.downcast_ref::<vte4::Terminal>() {
                    window.with_tab(terminal, |tab| tab.activity_marker.set_visible(false));
                }
            }
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(window) = weak.upgrade() {
                    window.focus_active_terminal();
                }
            });
        });
        let weak = Rc::downgrade(&controller);
        controller.notebook.connect_page_reordered(move |_, _, _| {
            if let Some(window) = weak.upgrade() {
                window.focus_active_terminal();
            }
        });
        controller.watch_focus();
        controller.translate();
        controller.add_tab();
        controller
    }

    fn install_action(
        self: &Rc<Self>,
        app: &gtk::Application,
        name: &str,
        accelerator: &str,
        activate: impl Fn(&Rc<Self>) + 'static,
    ) {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(self);
        action.connect_activate(move |_, _| {
            if let Some(window) = weak.upgrade() {
                activate(&window);
            }
        });
        self.window.add_action(&action);
        app.set_accels_for_action(&format!("win.{name}"), &[accelerator]);
    }

    pub(crate) fn toggle(&self) {
        if self.window.is_visible() {
            self.hide();
            return;
        }

        // Present during command dispatch so GTK can use the startup context.
        self.window.present();
        self.refresh_tab_titles(&self.preferences.borrow());
        self.focus_active_terminal();
        if self.is_x11 {
            let preferences = self.preferences.borrow();
            let target = if preferences.show_on_pointer_monitor {
                x11::MonitorTarget::Pointer
            } else {
                x11::MonitorTarget::Primary
            };
            self.place_window(&preferences, target);
        }
    }

    fn hide(&self) {
        self.search.close(false);
        self.window.set_visible(false);
        for dialog in self.visible_dialogs() {
            dialog.close();
        }
    }

    fn watch_focus(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            if !window.is_active()
                && let Some(controller) = weak.upgrade()
            {
                controller.check_focus_after_transition();
            }
        });
        let toplevels = gtk::Window::toplevels();
        let weak = Rc::downgrade(self);
        let handler = toplevels.connect_items_changed(move |list, position, _, added| {
            for index in position..position + added {
                let Some(dialog) = list.item(index).and_downcast::<gtk::Window>() else {
                    continue;
                };
                let weak = weak.clone();
                dialog.connect_is_active_notify(move |dialog| {
                    if !dialog.is_active()
                        && let Some(controller) = weak.upgrade()
                        && controller.owns_dialog(dialog)
                    {
                        controller.check_focus_after_transition();
                    }
                });
            }
        });
        let handler = Cell::new(Some(handler));
        self.window.connect_destroy(move |_| {
            if let Some(handler) = handler.take() {
                toplevels.disconnect(handler);
            }
        });
    }

    fn check_focus_after_transition(self: &Rc<Self>) {
        if !self.preferences.borrow().hide_on_focus_loss {
            return;
        }
        let weak = Rc::downgrade(self);
        // Let GTK and the window manager finish transferring focus between surfaces.
        glib::timeout_add_local_once(Duration::from_millis(80), move || {
            if let Some(controller) = weak.upgrade()
                && controller.preferences.borrow().hide_on_focus_loss
                && controller.window.is_visible()
                && !controller.window.is_active()
                && controller
                    .visible_dialogs()
                    .iter()
                    .all(|dialog| !dialog.is_active())
            {
                controller.hide();
            }
        });
    }

    fn visible_dialogs(&self) -> Vec<gtk::Window> {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|widget| widget.downcast().ok())
            .filter(|window: &gtk::Window| window.is_visible() && self.owns_dialog(window))
            .collect()
    }

    fn owns_dialog(&self, window: &gtk::Window) -> bool {
        let mut parent = window.transient_for();
        while let Some(window) = parent {
            if &window == self.window.upcast_ref::<gtk::Window>() {
                return true;
            }
            parent = window.transient_for();
        }
        false
    }

    fn place_window(&self, preferences: &Preferences, target: x11::MonitorTarget) {
        x11::place_window(
            self.window.upcast_ref(),
            preferences.x11_height,
            preferences.x11_width,
            preferences.x11_edge,
            target,
        );
    }

    fn add_tab(self: &Rc<Self>) {
        let preferences = self.preferences.borrow();
        let directory = if preferences.inherit_working_directory {
            self.active_terminal()
                .and_then(|terminal| self.with_tab(&terminal, Tab::local_directory))
                .flatten()
        } else {
            None
        };
        let terminal = vte4::Terminal::new();
        self.apply_appearance(&terminal, &preferences);
        Self::apply_scrolling(&terminal, &preferences);
        drop(preferences);
        let number = self.next_tab_number.get();
        let title = self.catalog.borrow().title(number);
        self.next_tab_number.set(self.next_tab_number.get() + 1);
        let (row, title_label, activity_marker, close) = self.tab_label(&title, &terminal);
        let spawn_cancel = gio::Cancellable::new();
        self.tabs.borrow_mut().push(Tab {
            terminal: terminal.clone(),
            spawn_cancel: spawn_cancel.clone(),
            title_label,
            number,
            close,
            manual_title: RefCell::new(None),
            shell_pid: Cell::new(None),
            activity_marker,
            activity_grid: Cell::new((terminal.column_count(), terminal.row_count())),
            close_prompt: RefCell::new(None),
        });
        let index = self.notebook.append_page(&terminal, Some(&row));
        self.notebook.set_tab_reorderable(&terminal, true);
        self.notebook.set_current_page(Some(index));
        self.focus_active_terminal();

        let weak = Rc::downgrade(self);
        terminal.connect_child_exited(move |terminal, _| {
            if let Some(window) = weak.upgrade() {
                window.close_tab(terminal);
            }
        });
        let weak = Rc::downgrade(self);
        let update_title = move |terminal: &vte4::Terminal| {
            if let Some(window) = weak.upgrade() {
                let preferences = window.preferences.borrow();
                if preferences.use_vte_titles {
                    window.with_tab(terminal, |tab| {
                        tab.refresh_title(&preferences, &window.catalog.borrow())
                    });
                }
            }
        };
        terminal.connect_window_title_notify(update_title.clone());
        terminal.connect_current_directory_uri_notify(update_title);
        let weak = Rc::downgrade(self);
        terminal.connect_contents_changed(move |terminal| {
            if let Some(window) = weak.upgrade() {
                window.update_activity(terminal);
            }
        });
        self.spawn_shell(&terminal, &spawn_cancel, directory);
    }

    fn spawn_shell(
        self: &Rc<Self>,
        terminal: &vte4::Terminal,
        spawn_cancel: &gio::Cancellable,
        directory: Option<PathBuf>,
    ) {
        let shell = env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let weak_terminal = terminal.downgrade();
        let weak = Rc::downgrade(self);
        let directory = directory.as_deref().and_then(|path| path.to_str());
        let inherited_directory = directory.is_some();
        let cancellable = spawn_cancel.clone();
        terminal.spawn_async(
            vte4::PtyFlags::DEFAULT,
            directory,
            &[&shell, "-i"],
            &[],
            glib::SpawnFlags::SEARCH_PATH,
            || {},
            -1,
            Some(spawn_cancel),
            move |result| {
                let Some(terminal) = weak_terminal.upgrade() else {
                    return;
                };
                match result {
                    Ok(pid) => {
                        if let Some(window) = weak.upgrade() {
                            window.with_tab(&terminal, |tab| {
                                tab.shell_pid.set(Some(pid));
                                tab.refresh_title(
                                    &window.preferences.borrow(),
                                    &window.catalog.borrow(),
                                );
                            });
                        }
                    }
                    Err(error)
                        if inherited_directory && !error.matches(gio::IOErrorEnum::Cancelled) =>
                    {
                        if let Some(window) = weak.upgrade() {
                            window.spawn_shell(&terminal, &cancellable, None);
                        }
                    }
                    Err(error) if !error.matches(gio::IOErrorEnum::Cancelled) => {
                        if let Some(window) = weak.upgrade() {
                            let mut message = window.catalog.borrow().with(
                                Msg::ShellError,
                                "error",
                                &error.to_string(),
                            );
                            message.retain(|ch| !ch.is_control());
                            terminal.feed(format!("{message}\r\n").as_bytes());
                        }
                    }
                    Err(_) => {}
                }
            },
        );
    }

    fn update_activity(&self, terminal: &vte4::Terminal) {
        self.with_tab(terminal, |tab| {
            let size = (terminal.column_count(), terminal.row_count());
            if tab.activity_grid.replace(size) != size {
                return;
            }
            if self.preferences.borrow().highlight_tab_activity
                && self.active_terminal().as_ref() != Some(terminal)
            {
                tab.activity_marker.set_visible(true);
            }
        });
    }

    fn apply_scrolling(terminal: &vte4::Terminal, preferences: &Preferences) {
        if let Some(lines) = preferences.scrollback_lines {
            terminal.set_scrollback_lines(lines.into());
        }
        if let Some(scroll) = preferences.scroll_on_output {
            terminal.set_scroll_on_output(scroll);
        }
    }

    fn apply_appearance(&self, terminal: &vte4::Terminal, preferences: &Preferences) {
        if let Some(font) = &preferences.font {
            terminal.set_font(Some(font));
        }
        if let Some(foreground) = &preferences.foreground {
            terminal.set_color_foreground(foreground);
        }
        let mut background = preferences.background.unwrap_or(self.default_background);
        background.set_alpha(1.0 - f32::from(preferences.transparency) / 100.0);
        terminal.set_color_background(&background);
    }

    fn translate(&self) {
        let c = self.catalog.borrow();
        let preferences = self.preferences.borrow();
        self.panel.translate(&c, &preferences.language);
        self.settings_button.set_label(&c.text(Msg::Settings));
        tooltip(&self.add_button, &c.text(Msg::NewTab));
        self.search.translate(&c);
        for tab in self.tabs.borrow().iter() {
            tooltip(&tab.close, &c.text(Msg::CloseTab));
            tooltip(&tab.activity_marker, &c.text(Msg::NewOutput));
            tab.refresh_title(&preferences, &c);
        }
    }

    fn update_preferences(&self, change: PreferenceChange) {
        if let PreferenceChange::Language(tag) = &change
            && *tag == self.preferences.borrow().language
        {
            return;
        }
        let reload = matches!(
            change,
            PreferenceChange::Reload | PreferenceChange::Language(_)
        );
        let resize = matches!(
            change,
            PreferenceChange::X11Height(_)
                | PreferenceChange::X11Width(_)
                | PreferenceChange::X11Edge(_)
                | PreferenceChange::WaylandHeight(_)
        );
        let rename = matches!(
            change,
            PreferenceChange::UseVteTitles(_) | PreferenceChange::TabTitleFormat(_)
        );
        let appearance = matches!(
            change,
            PreferenceChange::Font(_)
                | PreferenceChange::Foreground(_)
                | PreferenceChange::Background(_)
                | PreferenceChange::Transparency(_)
        );
        let scrolling = matches!(
            change,
            PreferenceChange::ScrollbackLines(_) | PreferenceChange::ScrollOnOutput(_)
        );
        let clear_activity = matches!(change, PreferenceChange::HighlightTabActivity(false));
        let preferences = {
            let mut preferences = self.preferences.borrow_mut();
            match change {
                PreferenceChange::Language(tag) => preferences.language = tag,
                PreferenceChange::Reload => (),
                PreferenceChange::Font(font) => preferences.font = Some(font),
                PreferenceChange::Foreground(color) => preferences.foreground = Some(color),
                PreferenceChange::Background(color) => preferences.background = Some(color),
                PreferenceChange::Transparency(value) => preferences.transparency = value,
                PreferenceChange::X11Height(value) => preferences.x11_height = value,
                PreferenceChange::ShowOnPointerMonitor(value) => {
                    preferences.show_on_pointer_monitor = value
                }
                PreferenceChange::WaylandHeight(value) => preferences.wayland_height = value,
                PreferenceChange::UseVteTitles(value) => preferences.use_vte_titles = value,
                PreferenceChange::TabTitleFormat(value) => preferences.tab_title_format = value,
                PreferenceChange::InheritWorkingDirectory(value) => {
                    preferences.inherit_working_directory = value
                }
                PreferenceChange::HighlightTabActivity(value) => {
                    preferences.highlight_tab_activity = value
                }
                PreferenceChange::HideOnFocusLoss(value) => preferences.hide_on_focus_loss = value,
                PreferenceChange::ConfirmCloseBusyTab(value) => {
                    preferences.confirm_close_busy_tab = value
                }
                PreferenceChange::ScrollbackLines(value) => {
                    preferences.scrollback_lines = Some(value)
                }
                PreferenceChange::ScrollOnOutput(value) => {
                    preferences.scroll_on_output = Some(value)
                }
                PreferenceChange::X11Width(value) => preferences.x11_width = value,
                PreferenceChange::X11Edge(value) => preferences.x11_edge = value,
            }
            preferences.clone()
        };
        if reload {
            self.catalog.replace(Catalog::load(&preferences.language));
            self.translate();
        } else if resize {
            if self.is_x11 {
                self.place_window(&preferences, x11::MonitorTarget::Current);
            } else {
                self.window
                    .set_default_size(self.window.width(), preferences.wayland_height);
            }
        } else if rename {
            self.refresh_tab_titles(&preferences);
        } else if appearance {
            for tab in self.tabs.borrow().iter() {
                self.apply_appearance(&tab.terminal, &preferences);
            }
        } else if scrolling {
            for tab in self.tabs.borrow().iter() {
                Self::apply_scrolling(&tab.terminal, &preferences);
            }
        } else if clear_activity {
            for tab in self.tabs.borrow().iter() {
                tab.activity_marker.set_visible(false);
            }
        }
        let error = preferences.save().err().map(|error| {
            self.catalog
                .borrow()
                .with(Msg::SaveError, "error", &error.to_string())
        });
        self.panel.show_save_error(error.as_deref());
    }

    fn refresh_tab_titles(&self, preferences: &Preferences) {
        for tab in self.tabs.borrow().iter() {
            tab.refresh_title(preferences, &self.catalog.borrow());
        }
    }

    fn with_tab<T>(
        &self,
        terminal: &vte4::Terminal,
        callback: impl FnOnce(&Tab) -> T,
    ) -> Option<T> {
        self.tabs
            .borrow()
            .iter()
            .find(|tab| &tab.terminal == terminal)
            .map(callback)
    }

    fn tab_label(
        self: &Rc<Self>,
        title: &str,
        terminal: &vte4::Terminal,
    ) -> (gtk::Box, gtk::Label, gtk::Label, gtk::Button) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let label = gtk::Label::builder()
            .label(title)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .width_chars(10)
            .max_width_chars(24)
            .tooltip_text(title)
            .build();
        let close = gtk::Button::builder()
            .label("×")
            .focus_on_click(false)
            .css_classes(["flat"])
            .build();
        tooltip(&close, &self.catalog.borrow().text(Msg::CloseTab));
        let marker = gtk::Label::builder().label("●").visible(false).build();
        tooltip(&marker, &self.catalog.borrow().text(Msg::NewOutput));
        row.append(&label);
        row.append(&marker);
        row.append(&close);

        let weak = Rc::downgrade(self);
        let weak_terminal = terminal.downgrade();
        close.connect_clicked(move |_| {
            if let (Some(window), Some(terminal)) = (weak.upgrade(), weak_terminal.upgrade()) {
                window.request_close_tab(&terminal);
            }
        });

        let rename = gtk::GestureClick::new();
        rename.set_button(0);
        let weak = Rc::downgrade(self);
        let weak_terminal = terminal.downgrade();
        rename.connect_released(move |gesture, count, _, _| {
            if (gesture.current_button() == 3 || (gesture.current_button() == 1 && count == 2))
                && let (Some(window), Some(terminal)) = (weak.upgrade(), weak_terminal.upgrade())
            {
                window.with_tab(&terminal, |tab| {
                    let weak = Rc::downgrade(&window);
                    let weak_terminal = terminal.downgrade();
                    rename_tab(
                        &window.catalog.borrow(),
                        &tab.title_label,
                        tab.manual_title.borrow().is_some(),
                        move |name| {
                            if let (Some(window), Some(terminal)) =
                                (weak.upgrade(), weak_terminal.upgrade())
                            {
                                window.with_tab(&terminal, |tab| {
                                    tab.manual_title.replace(name);
                                    tab.refresh_title(
                                        &window.preferences.borrow(),
                                        &window.catalog.borrow(),
                                    );
                                });
                            }
                        },
                    );
                });
            }
        });
        row.add_controller(rename);
        (row, label, marker, close)
    }

    fn active_terminal(&self) -> Option<vte4::Terminal> {
        self.notebook
            .current_page()
            .and_then(|index| self.notebook.nth_page(Some(index)))
            .and_downcast()
    }

    fn focus_active_terminal(&self) {
        if let Some(terminal) = self.active_terminal() {
            terminal.grab_focus();
        }
    }

    fn cycle_tab(&self, step: i32) {
        if let Some(current) = self.notebook.current_page() {
            let count = self.notebook.n_pages() as i32;
            let target = (current as i32 + step).rem_euclid(count) as u32;
            self.notebook.set_current_page(Some(target));
            self.focus_active_terminal();
        }
    }

    fn request_close_tab(self: &Rc<Self>, terminal: &vte4::Terminal) {
        let confirm = self.preferences.borrow().confirm_close_busy_tab;
        let Some((pending, busy, title)) = self.with_tab(terminal, |tab| {
            (
                tab.close_prompt.borrow().is_some(),
                confirm && tab.needs_close_confirmation(),
                tab.title_label.label(),
            )
        }) else {
            return;
        };
        if pending {
            return;
        }
        if !busy {
            self.close_tab(terminal);
            return;
        }

        let cancel = gio::Cancellable::new();
        self.with_tab(terminal, |tab| {
            tab.close_prompt.replace(Some(cancel.clone()))
        });
        let c = self.catalog.borrow();
        let dialog = gtk::AlertDialog::builder()
            .message(c.with(Msg::ClosePrompt, "title", &title))
            .detail(c.text(Msg::Busy))
            .modal(true)
            .buttons([c.text(Msg::Cancel), c.text(Msg::CloseTab)])
            .cancel_button(0)
            .default_button(0)
            .build();
        let weak = Rc::downgrade(self);
        let weak_terminal = terminal.downgrade();
        dialog.choose(Some(&self.window), Some(&cancel), move |response| {
            if let (Some(window), Some(terminal)) = (weak.upgrade(), weak_terminal.upgrade()) {
                window.with_tab(&terminal, |tab| tab.close_prompt.take());
                if matches!(response, Ok(1)) {
                    window.close_tab(&terminal);
                }
            }
        });
    }

    fn close_tab(&self, terminal: &vte4::Terminal) {
        let Some(page) = self.notebook.page_num(terminal) else {
            return;
        };
        let mut tabs = self.tabs.borrow_mut();
        let Some(index) = tabs.iter().position(|tab| &tab.terminal == terminal) else {
            return;
        };
        let tab = tabs.remove(index);
        drop(tabs);

        let was_active = self.notebook.current_page() == Some(page);
        if was_active {
            self.search.close(false);
        }
        self.notebook.remove_page(Some(page));
        if let Some(cancel) = tab.close_prompt.take() {
            cancel.cancel();
        }
        tab.spawn_cancel.cancel();
        if self.notebook.n_pages() == 0 {
            self.window.destroy();
        } else if was_active {
            self.focus_active_terminal();
        }
    }
}

fn rename_tab(
    c: &Catalog,
    label: &gtk::Label,
    has_manual_title: bool,
    update: impl Fn(Option<String>) + Clone + 'static,
) {
    let popover = gtk::Popover::new();
    let entry = gtk::Entry::builder()
        .text(label.label())
        .placeholder_text(c.text(Msg::TabName))
        .build();
    let actions = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let reset = gtk::Button::with_label(&c.text(Msg::ResetName));
    reset.set_sensitive(has_manual_title);
    actions.append(&entry);
    actions.append(&reset);
    popover.set_child(Some(&actions));
    popover.set_parent(label);
    let weak_popover = popover.downgrade();
    let rename = update.clone();
    entry.connect_activate(move |entry| {
        let text = entry.text();
        if !text.trim().is_empty() {
            rename(Some(text.trim().to_owned()));
        }
        if let Some(popover) = weak_popover.upgrade() {
            popover.popdown();
        }
    });
    let weak_popover = popover.downgrade();
    reset.connect_clicked(move |_| {
        update(None);
        if let Some(popover) = weak_popover.upgrade() {
            popover.popdown();
        }
    });
    popover.connect_closed(|popover| popover.unparent());
    popover.popup();
    entry.grab_focus();
    entry.select_region(0, -1);
}
