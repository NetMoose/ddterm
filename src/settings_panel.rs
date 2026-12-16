use std::rc::Rc;

use gtk::{gdk, pango, prelude::*};

use crate::preferences::{
    MIN_SCROLLBACK_LINES, Preferences, WAYLAND_MAX_HEIGHT, WAYLAND_MIN_HEIGHT, WindowEdge,
    X11_MAX_HEIGHT, X11_MAX_WIDTH, X11_MIN_HEIGHT, X11_MIN_WIDTH,
};
use crate::tab_titles::TabTitleFormat;

pub(crate) enum PreferenceChange {
    Font(pango::FontDescription),
    Foreground(gdk::RGBA),
    Background(gdk::RGBA),
    Transparency(u8),
    X11Height(u8),
    X11Width(u8),
    X11Edge(WindowEdge),
    ShowOnPointerMonitor(bool),
    WaylandHeight(i32),
    UseVteTitles(bool),
    TabTitleFormat(TabTitleFormat),
    InheritWorkingDirectory(bool),
    HighlightTabActivity(bool),
    HideOnFocusLoss(bool),
    ConfirmCloseBusyTab(bool),
    ScrollbackLines(i32),
    ScrollOnOutput(bool),
}

pub(crate) struct SettingsPanel {
    pub(crate) widget: gtk::Box,
    scroll: gtk::ScrolledWindow,
    save_error: gtk::Label,
}

impl SettingsPanel {
    pub(crate) fn new(
        preferences: &Preferences,
        default_font: &pango::FontDescription,
        default_foreground: gdk::RGBA,
        default_background: gdk::RGBA,
        scroll_defaults: (i32, bool),
        is_x11: bool,
        on_change: impl Fn(PreferenceChange) + 'static,
    ) -> Self {
        let on_change = Rc::new(on_change);
        let items = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&items)
            .build();
        widget.add_css_class("ddterm-settings");
        widget.update_property(&[gtk::accessible::Property::Label("Settings")]);
        widget.append(&scroll);
        widget.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let version = gtk::Label::builder()
            .label(crate::VERSION)
            .selectable(true)
            .css_classes(["dim-label", "ddterm-version"])
            .margin_top(6)
            .margin_bottom(6)
            .build();
        widget.append(&version);

        let save_error = gtk::Label::builder()
            .accessible_role(gtk::AccessibleRole::Alert)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .visible(false)
            .build();
        save_error.add_css_class("error");
        items.append(&save_error);

        let font_dialog = gtk::FontDialog::builder().title("Font and size").build();
        let font = gtk::FontDialogButton::builder()
            .dialog(&font_dialog)
            .level(gtk::FontLevel::Font)
            .font_desc(preferences.font.as_ref().unwrap_or(default_font))
            .build();
        font.connect_font_desc_notify({
            let on_change = on_change.clone();
            move |button| {
                if let Some(font) = button.font_desc() {
                    on_change(PreferenceChange::Font(font));
                }
            }
        });
        append_setting(&items, "Font and size", &font, None);

        let colors = [
            (
                "Text color",
                preferences.foreground.unwrap_or(default_foreground),
                PreferenceChange::Foreground as fn(gdk::RGBA) -> PreferenceChange,
            ),
            (
                "Background color",
                preferences.background.unwrap_or(default_background),
                PreferenceChange::Background,
            ),
        ];
        for (label, color, change) in colors {
            let dialog = gtk::ColorDialog::builder()
                .title(label)
                .with_alpha(false)
                .build();
            let button = gtk::ColorDialogButton::new(Some(dialog));
            button.set_rgba(&color);
            let on_change = on_change.clone();
            button.connect_rgba_notify(move |button| on_change(change(button.rgba())));
            append_setting(&items, label, &button, None);
        }

        let transparency = spin_button(0, 100, i32::from(preferences.transparency));
        transparency.connect_value_changed({
            let on_change = on_change.clone();
            move |spin| on_change(PreferenceChange::Transparency(spin.value_as_int() as u8))
        });
        append_setting(&items, "Background transparency", &transparency, Some("%"));

        let (height, unit) = if is_x11 {
            (
                spin_button(
                    X11_MIN_HEIGHT,
                    X11_MAX_HEIGHT,
                    i32::from(preferences.x11_height),
                ),
                "%",
            )
        } else {
            (
                spin_button(
                    WAYLAND_MIN_HEIGHT,
                    WAYLAND_MAX_HEIGHT,
                    preferences.wayland_height,
                ),
                "px",
            )
        };
        height.connect_value_changed({
            let on_change = on_change.clone();
            move |spin| {
                let value = spin.value_as_int();
                on_change(if is_x11 {
                    PreferenceChange::X11Height(value as u8)
                } else {
                    PreferenceChange::WaylandHeight(value)
                });
            }
        });
        append_setting(&items, "Window height", &height, Some(unit));

        if is_x11 {
            let width = spin_button(
                X11_MIN_WIDTH,
                X11_MAX_WIDTH,
                i32::from(preferences.x11_width),
            );
            width.connect_value_changed({
                let on_change = on_change.clone();
                move |spin| on_change(PreferenceChange::X11Width(spin.value_as_int() as u8))
            });
            append_setting(&items, "Window width", &width, Some("%"));

            let edge = gtk::DropDown::from_strings(&["Top", "Bottom"]);
            edge.set_selected(match preferences.x11_edge {
                WindowEdge::Top => 0,
                WindowEdge::Bottom => 1,
            });
            edge.connect_selected_notify({
                let on_change = on_change.clone();
                move |dropdown| {
                    let edge = match dropdown.selected() {
                        0 => WindowEdge::Top,
                        1 => WindowEdge::Bottom,
                        _ => return,
                    };
                    on_change(PreferenceChange::X11Edge(edge));
                }
            });
            append_setting(&items, "Window edge", &edge, None);

            let follow_pointer = gtk::CheckButton::with_label("Show on monitor under pointer");
            follow_pointer.set_active(preferences.show_on_pointer_monitor);
            follow_pointer.connect_toggled({
                let on_change = on_change.clone();
                move |button| on_change(PreferenceChange::ShowOnPointerMonitor(button.is_active()))
            });
            items.append(&follow_pointer);
        }

        let use_titles = gtk::CheckButton::with_label("Use VTE titles");
        use_titles.set_active(preferences.use_vte_titles);
        let format =
            gtk::DropDown::from_strings(&TabTitleFormat::OPTIONS.map(|(_, label, _)| label));
        format.set_selected(preferences.tab_title_format.position());
        format.set_sensitive(preferences.use_vte_titles);
        use_titles.connect_toggled({
            let format = format.clone();
            let on_change = on_change.clone();
            move |toggle| {
                format.set_sensitive(toggle.is_active());
                on_change(PreferenceChange::UseVteTitles(toggle.is_active()));
            }
        });
        format.connect_selected_notify({
            let on_change = on_change.clone();
            move |dropdown| {
                if let Some(&(format, _, _)) =
                    TabTitleFormat::OPTIONS.get(dropdown.selected() as usize)
                {
                    on_change(PreferenceChange::TabTitleFormat(format));
                }
            }
        });
        items.append(&use_titles);
        append_setting(&items, "Tab title format", &format, None);

        let toggles = [
            (
                "Open new tabs in current directory",
                preferences.inherit_working_directory,
                PreferenceChange::InheritWorkingDirectory as fn(bool) -> PreferenceChange,
            ),
            (
                "Highlight background tab activity",
                preferences.highlight_tab_activity,
                PreferenceChange::HighlightTabActivity,
            ),
            (
                "Hide on focus loss",
                preferences.hide_on_focus_loss,
                PreferenceChange::HideOnFocusLoss,
            ),
            (
                "Confirm closing busy tabs",
                preferences.confirm_close_busy_tab,
                PreferenceChange::ConfirmCloseBusyTab,
            ),
            (
                "Scroll on output",
                preferences.scroll_on_output.unwrap_or(scroll_defaults.1),
                PreferenceChange::ScrollOnOutput,
            ),
        ];
        for (label, active, change) in toggles {
            let toggle = gtk::CheckButton::with_label(label);
            toggle.set_active(active);
            let on_change = on_change.clone();
            toggle.connect_toggled(move |button| on_change(change(button.is_active())));
            items.append(&toggle);
        }

        let scrollback = spin_button(
            MIN_SCROLLBACK_LINES,
            i32::MAX,
            preferences.scrollback_lines.unwrap_or(scroll_defaults.0),
        );
        scrollback.set_width_chars(10);
        scrollback.set_tooltip_text(Some(
            "-1 keeps unlimited history. Lowering the limit can discard older output.",
        ));
        scrollback.connect_value_changed(move |spin| {
            on_change(PreferenceChange::ScrollbackLines(spin.value_as_int()));
        });
        append_setting(&items, "Scrollback lines", &scrollback, Some("per tab"));

        Self {
            widget,
            scroll,
            save_error,
        }
    }

    pub(crate) fn show_save_error(&self, message: Option<&str>) {
        let reveal = message.is_some() && !self.save_error.is_visible();
        self.save_error.set_text(message.unwrap_or_default());
        self.save_error.set_visible(message.is_some());
        if reveal {
            let scroll = self.scroll.vadjustment();
            scroll.set_value(scroll.lower());
        }
    }
}

fn append_setting(
    panel: &gtk::Box,
    title: &str,
    control: &impl IsA<gtk::Widget>,
    unit: Option<&str>,
) {
    let control: &gtk::Widget = control.as_ref();
    let group = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let label = gtk::Label::builder().label(title).xalign(0.0).build();
    control.update_property(&[gtk::accessible::Property::Label(title)]);
    group.append(&label);
    if let Some(unit) = unit {
        let value = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        control.update_property(&[gtk::accessible::Property::Description(unit)]);
        value.append(control);
        value.append(&gtk::Label::new(Some(unit)));
        group.append(&value);
    } else {
        group.append(control);
    }
    panel.append(&group);
}

fn spin_button(min: i32, max: i32, value: i32) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(f64::from(min), f64::from(max), 1.0);
    spin.set_value(f64::from(value));
    spin.set_width_chars(4);
    spin.set_numeric(true);
    spin.set_update_policy(gtk::SpinButtonUpdatePolicy::IfValid);
    spin
}
