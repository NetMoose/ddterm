use std::cell::{Cell, RefCell};
use std::env;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use vte4::prelude::*;

use crate::{
    preferences::Preferences,
    settings_panel::{PreferenceChange, SettingsPanel},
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
        self.focus_active_terminal();
        if self.is_x11 {
            x11::place_at_top(
                self.window.upcast_ref(),
                self.preferences.borrow().x11_height,
            );
        }
    }

    fn add_tab(self: &Rc<Self>) {
        let terminal = vte4::Terminal::new();
        self.apply_appearance(&terminal, &self.preferences.borrow());
        let title = format!("Terminal {}", self.next_tab_number.get());
        self.next_tab_number.set(self.next_tab_number.get() + 1);
        let label = self.tab_label(&title, &terminal);
        let spawn_cancel = gio::Cancellable::new();
        self.tabs.borrow_mut().push(Tab {
            terminal: terminal.clone(),
            spawn_cancel: spawn_cancel.clone(),
        });
        let index = self.notebook.append_page(&terminal, Some(&label));
        self.notebook.set_tab_reorderable(&terminal, true);
        self.notebook.set_current_page(Some(index));
        self.focus_active_terminal();

        let weak = Rc::downgrade(self);
        terminal.connect_child_exited(move |terminal, _| {
            if let Some(window) = weak.upgrade() {
                window.close_tab(terminal);
            }
        });
        let shell = env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let weak_terminal = terminal.downgrade();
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
                if let Err(error) = result
                    && !error.matches(gio::IOErrorEnum::Cancelled)
                    && let Some(terminal) = weak_terminal.upgrade()
                {
                    terminal.feed(format!("Could not start shell: {error}\r\n").as_bytes());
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
        let preferences = {
            let mut preferences = self.preferences.borrow_mut();
            match change {
                PreferenceChange::Font(font) => preferences.font = Some(font),
                PreferenceChange::Foreground(color) => preferences.foreground = Some(color),
                PreferenceChange::Background(color) => preferences.background = Some(color),
                PreferenceChange::Transparency(value) => preferences.transparency = value,
                PreferenceChange::X11Height(value) => preferences.x11_height = value,
                PreferenceChange::WaylandHeight(value) => preferences.wayland_height = value,
            }
            preferences.clone()
        };
        if resize {
            if self.is_x11 {
                x11::place_at_top(self.window.upcast_ref(), preferences.x11_height);
            } else {
                self.window
                    .set_default_size(self.window.width(), preferences.wayland_height);
            }
        } else {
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

    fn tab_label(self: &Rc<Self>, title: &str, terminal: &vte4::Terminal) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let label = gtk::Label::builder()
            .label(title)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .width_chars(10)
            .max_width_chars(24)
            .tooltip_text("Double-click to rename tab")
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
        let weak_label = label.downgrade();
        rename.connect_released(move |gesture, count, _, _| {
            if (gesture.current_button() == 3 || (gesture.current_button() == 1 && count == 2))
                && let Some(label) = weak_label.upgrade()
            {
                rename_tab(&label);
            }
        });
        row.add_controller(rename);
        row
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

fn rename_tab(label: &gtk::Label) {
    let popover = gtk::Popover::new();
    let entry = gtk::Entry::builder()
        .text(label.label())
        .placeholder_text("Tab name")
        .build();
    popover.set_child(Some(&entry));
    popover.set_parent(label);
    let weak_label = label.downgrade();
    let weak_popover = popover.downgrade();
    entry.connect_activate(move |entry| {
        let text = entry.text();
        if !text.trim().is_empty()
            && let Some(label) = weak_label.upgrade()
        {
            label.set_label(text.trim());
        }
        if let Some(popover) = weak_popover.upgrade() {
            popover.popdown();
        }
    });
    popover.connect_closed(|popover| popover.unparent());
    popover.popup();
    entry.grab_focus();
    entry.select_region(0, -1);
}
