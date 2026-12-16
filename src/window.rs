use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use vte4::prelude::*;

use crate::{
    preferences::Preferences,
    settings_panel::{PreferenceChange, SettingsPanel},
    tab_titles::format_title,
    x11,
};

const WINDOW_CSS: &str = "
    window.ddterm-window, notebook.ddterm-tabs, notebook.ddterm-tabs > stack,
    notebook.ddterm-tabs vte-terminal {
        background-color: transparent;
        background-image: none;
    }
    notebook.ddterm-tabs > header, .ddterm-settings {
        background-color: @theme_bg_color;
        color: @theme_fg_color;
    }
";

struct Tab {
    terminal: vte4::Terminal,
    spawn_cancel: gio::Cancellable,
    title_label: gtk::Label,
    default_title: String,
    manual_title: RefCell<Option<String>>,
    shell_pid: Cell<Option<glib::Pid>>,
}

impl Tab {
    fn refresh_title(&self, preferences: &Preferences) {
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
                &self.default_title,
            )
        } else {
            self.default_title.clone()
        };
        if self.title_label.label() != title.as_str() {
            self.title_label.set_label(&title);
        }
        self.title_label.set_tooltip_text(Some(&title));
    }
}

pub(crate) struct TerminalWindow {
    window: gtk::ApplicationWindow,
    notebook: gtk::Notebook,
    panel: SettingsPanel,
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
        content.append(&notebook);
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
        // VTE's default foreground comes from its built-in ANSI palette.
        let default_foreground = gdk::RGBA::new(0.75, 0.75, 0.75, 1.0);
        let controller = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let weak = weak.clone();
            let panel = SettingsPanel::new(
                &preferences,
                &default_font,
                default_foreground,
                default_background,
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
                window,
                notebook,
                panel,
                preferences: RefCell::new(preferences),
                default_background,
                is_x11,
                tabs: RefCell::new(Vec::new()),
                next_tab_number: Cell::new(1),
            }
        });

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let add_button = gtk::Button::builder()
            .label("+")
            .tooltip_text("New Tab")
            .action_name("win.new-tab")
            .build();
        add_button.update_property(&[gtk::accessible::Property::Label("New Tab")]);
        let settings_button = gtk::ToggleButton::builder().label("Settings").build();
        let weak = Rc::downgrade(&controller);
        settings_button.connect_toggled(move |button| {
            if let Some(window) = weak.upgrade() {
                window.panel.widget.set_visible(button.is_active());
                if !button.is_active() {
                    window.focus_active_terminal();
                }
            }
        });
        controls.append(&add_button);
        controls.append(&settings_button);
        controller
            .notebook
            .set_action_widget(&controls, gtk::PackType::End);
        controller.install_action(app, "new-tab", "<Control><Shift>t", Self::add_tab);
        controller.install_action(app, "close-tab", "<Control><Shift>w", |window| {
            if let Some(terminal) = window.active_terminal() {
                window.close_tab(&terminal);
            }
        });
        controller.install_action(app, "previous-tab", "<Control>Page_Up", |window| {
            window.cycle_tab(-1);
        });
        controller.install_action(app, "next-tab", "<Control>Page_Down", |window| {
            window.cycle_tab(1);
        });

        let weak = Rc::downgrade(&controller);
        controller.notebook.connect_switch_page(move |_, _, _| {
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
            self.window.set_visible(false);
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
            x11::place_at_top(self.window.upcast_ref(), preferences.x11_height, target);
        }
    }

    fn add_tab(self: &Rc<Self>) {
        let terminal = vte4::Terminal::new();
        self.apply_appearance(&terminal, &self.preferences.borrow());
        let title = format!("Terminal {}", self.next_tab_number.get());
        self.next_tab_number.set(self.next_tab_number.get() + 1);
        let (row, title_label) = self.tab_label(&title, &terminal);
        let spawn_cancel = gio::Cancellable::new();
        self.tabs.borrow_mut().push(Tab {
            terminal: terminal.clone(),
            spawn_cancel: spawn_cancel.clone(),
            title_label,
            default_title: title,
            manual_title: RefCell::new(None),
            shell_pid: Cell::new(None),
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
                    window.with_tab(terminal, |tab| tab.refresh_title(&preferences));
                }
            }
        };
        terminal.connect_window_title_notify(update_title.clone());
        terminal.connect_current_directory_uri_notify(update_title);
        let shell = env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let weak_terminal = terminal.downgrade();
        let weak = Rc::downgrade(self);
        terminal.spawn_async(
            vte4::PtyFlags::DEFAULT,
            None,
            &[&shell, "-i"],
            &[],
            glib::SpawnFlags::SEARCH_PATH,
            || {},
            -1,
            Some(&spawn_cancel),
            move |result| {
                let Some(terminal) = weak_terminal.upgrade() else {
                    return;
                };
                match result {
                    Ok(pid) => {
                        if let Some(window) = weak.upgrade() {
                            window.with_tab(&terminal, |tab| {
                                tab.shell_pid.set(Some(pid));
                                tab.refresh_title(&window.preferences.borrow());
                            });
                        }
                    }
                    Err(error) if !error.matches(gio::IOErrorEnum::Cancelled) => {
                        terminal.feed(format!("Could not start shell: {error}\r\n").as_bytes());
                    }
                    Err(_) => {}
                }
            },
        );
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

    fn update_preferences(&self, change: PreferenceChange) {
        let resize = matches!(
            change,
            PreferenceChange::X11Height(_) | PreferenceChange::WaylandHeight(_)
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
        let preferences = {
            let mut preferences = self.preferences.borrow_mut();
            match change {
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
            }
            preferences.clone()
        };
        if resize {
            if self.is_x11 {
                x11::place_at_top(
                    self.window.upcast_ref(),
                    preferences.x11_height,
                    x11::MonitorTarget::Current,
                );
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
        }
        let error = preferences
            .save()
            .err()
            .map(|error| format!("Could not save settings: {error}"));
        self.panel.show_save_error(error.as_deref());
    }

    fn refresh_tab_titles(&self, preferences: &Preferences) {
        for tab in self.tabs.borrow().iter() {
            tab.refresh_title(preferences);
        }
    }

    fn with_tab(&self, terminal: &vte4::Terminal, callback: impl FnOnce(&Tab)) {
        if let Some(tab) = self
            .tabs
            .borrow()
            .iter()
            .find(|tab| &tab.terminal == terminal)
        {
            callback(tab);
        }
    }

    fn tab_label(
        self: &Rc<Self>,
        title: &str,
        terminal: &vte4::Terminal,
    ) -> (gtk::Box, gtk::Label) {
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
            .tooltip_text("Close Tab")
            .focus_on_click(false)
            .css_classes(["flat"])
            .build();
        close.update_property(&[gtk::accessible::Property::Label("Close Tab")]);
        row.append(&label);
        row.append(&close);

        let weak = Rc::downgrade(self);
        let weak_terminal = terminal.downgrade();
        close.connect_clicked(move |_| {
            if let (Some(window), Some(terminal)) = (weak.upgrade(), weak_terminal.upgrade()) {
                window.close_tab(&terminal);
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
                        &tab.title_label,
                        tab.manual_title.borrow().is_some(),
                        move |name| {
                            if let (Some(window), Some(terminal)) =
                                (weak.upgrade(), weak_terminal.upgrade())
                            {
                                window.with_tab(&terminal, |tab| {
                                    tab.manual_title.replace(name);
                                    tab.refresh_title(&window.preferences.borrow());
                                });
                            }
                        },
                    );
                });
            }
        });
        row.add_controller(rename);
        (row, label)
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
        self.notebook.remove_page(Some(page));
        tab.spawn_cancel.cancel();
        if self.notebook.n_pages() == 0 {
            self.window.destroy();
        } else if was_active {
            self.focus_active_terminal();
        }
    }
}

fn rename_tab(
    label: &gtk::Label,
    has_manual_title: bool,
    update: impl Fn(Option<String>) + Clone + 'static,
) {
    let popover = gtk::Popover::new();
    let entry = gtk::Entry::builder()
        .text(label.label())
        .placeholder_text("Tab name")
        .build();
    let actions = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let reset = gtk::Button::with_label("Reset to Automatic Name");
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
