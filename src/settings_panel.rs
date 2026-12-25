use crate::i18n::{Catalog, Msg};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::{gdk, pango, prelude::*};

use crate::preferences::{
    MIN_SCROLLBACK_LINES, Preferences, WAYLAND_MAX_HEIGHT, WAYLAND_MIN_HEIGHT, WindowEdge,
    X11_MAX_HEIGHT, X11_MAX_WIDTH, X11_MIN_HEIGHT, X11_MIN_WIDTH,
};
use crate::tab_titles::TabTitleFormat;

pub(crate) enum PreferenceChange {
    Language(String),
    Reload,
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

type Translation = Box<dyn Fn(&Catalog)>;

pub(crate) struct SettingsPanel {
    translations: Vec<Translation>,
    updating: Rc<Cell<bool>>,
    language: gtk::DropDown,
    tags: Rc<RefCell<Vec<String>>>,
    diagnostic: gtk::Label,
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
        let updating = Rc::new(Cell::new(false));
        let on_change = Rc::new({
            let updating = updating.clone();
            move |change| {
                if !updating.get() {
                    on_change(change)
                }
            }
        });
        let mut translations: Vec<Translation> = Vec::new();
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

        let language = gtk::DropDown::from_strings(&[]);
        let tags = Rc::new(RefCell::new(Vec::<String>::new()));
        language.connect_selected_notify({
            let tags = tags.clone();
            let updating = updating.clone();
            let on_change = on_change.clone();
            move |dropdown| {
                if updating.get() {
                    return;
                }
                let tag = tags.borrow().get(dropdown.selected() as usize).cloned();
                if let Some(tag) = tag {
                    // GTK is still using the current model while emitting notify::selected.
                    let on_change = on_change.clone();
                    gtk::glib::idle_add_local_once(move || {
                        on_change(PreferenceChange::Language(tag))
                    });
                }
            }
        });
        append_setting(&mut translations, &items, Msg::Language, &language, None);
        let reload = gtk::Button::new();
        reload.connect_clicked({
            let on_change = on_change.clone();
            move |_| on_change(PreferenceChange::Reload)
        });
        items.append(&reload);
        translations.push(Box::new(move |c| reload.set_label(&c.text(Msg::Reload))));
        let diagnostic = wrapped_label();
        diagnostic.add_css_class("error");
        items.append(&diagnostic);
        let font_dialog = gtk::FontDialog::new();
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
        translations.push(Box::new(move |c| font_dialog.set_title(&c.text(Msg::Font))));
        append_setting(&mut translations, &items, Msg::Font, &font, None);

        let colors = [
            (
                Msg::Foreground,
                preferences.foreground.unwrap_or(default_foreground),
                PreferenceChange::Foreground as fn(gdk::RGBA) -> PreferenceChange,
            ),
            (
                Msg::Background,
                preferences.background.unwrap_or(default_background),
                PreferenceChange::Background,
            ),
        ];
        for (label, color, change) in colors {
            let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
            let button = gtk::ColorDialogButton::new(Some(dialog.clone()));
            button.set_rgba(&color);
            translations.push(Box::new(move |c| dialog.set_title(&c.text(label))));
            let on_change = on_change.clone();
            button.connect_rgba_notify(move |button| on_change(change(button.rgba())));
            append_setting(&mut translations, &items, label, &button, None);
        }

        let transparency = spin_button(0, 100, i32::from(preferences.transparency));
        transparency.connect_value_changed({
            let on_change = on_change.clone();
            move |spin| on_change(PreferenceChange::Transparency(spin.value_as_int() as u8))
        });
        append_setting(
            &mut translations,
            &items,
            Msg::Transparency,
            &transparency,
            Some(Msg::Percent),
        );

        let (height, unit) = if is_x11 {
            (
                spin_button(
                    X11_MIN_HEIGHT,
                    X11_MAX_HEIGHT,
                    i32::from(preferences.x11_height),
                ),
                Msg::Percent,
            )
        } else {
            (
                spin_button(
                    WAYLAND_MIN_HEIGHT,
                    WAYLAND_MAX_HEIGHT,
                    preferences.wayland_height,
                ),
                Msg::Pixels,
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
        append_setting(&mut translations, &items, Msg::Height, &height, Some(unit));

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
            append_setting(
                &mut translations,
                &items,
                Msg::Width,
                &width,
                Some(Msg::Percent),
            );

            let edge = translated_list(&mut translations, vec![Msg::Top, Msg::Bottom]);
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
            append_setting(&mut translations, &items, Msg::Edge, &edge, None);

            let follow_pointer = check_button(&mut translations, Msg::Pointer);
            follow_pointer.set_active(preferences.show_on_pointer_monitor);
            follow_pointer.connect_toggled({
                let on_change = on_change.clone();
                move |button| on_change(PreferenceChange::ShowOnPointerMonitor(button.is_active()))
            });
            items.append(&follow_pointer);
        }

        let use_titles = check_button(&mut translations, Msg::VteTitles);
        use_titles.set_active(preferences.use_vte_titles);
        let format = translated_list(
            &mut translations,
            TabTitleFormat::OPTIONS.map(|(_, label, _)| label).to_vec(),
        );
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
        append_setting(&mut translations, &items, Msg::TitleFormat, &format, None);

        let toggles = [
            (
                Msg::Inherit,
                preferences.inherit_working_directory,
                PreferenceChange::InheritWorkingDirectory as fn(bool) -> PreferenceChange,
            ),
            (
                Msg::Highlight,
                preferences.highlight_tab_activity,
                PreferenceChange::HighlightTabActivity,
            ),
            (
                Msg::Hide,
                preferences.hide_on_focus_loss,
                PreferenceChange::HideOnFocusLoss,
            ),
            (
                Msg::Confirm,
                preferences.confirm_close_busy_tab,
                PreferenceChange::ConfirmCloseBusyTab,
            ),
            (
                Msg::Scroll,
                preferences.scroll_on_output.unwrap_or(scroll_defaults.1),
                PreferenceChange::ScrollOnOutput,
            ),
        ];
        for (label, active, change) in toggles {
            let toggle = check_button(&mut translations, label);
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
        translations.push(Box::new({
            let scrollback = scrollback.clone();
            move |c| scrollback.set_tooltip_text(Some(&c.text(Msg::HistoryHint)))
        }));
        scrollback.connect_value_changed(move |spin| {
            on_change(PreferenceChange::ScrollbackLines(spin.value_as_int()));
        });
        append_setting(
            &mut translations,
            &items,
            Msg::History,
            &scrollback,
            Some(Msg::PerTab),
        );

        Self {
            translations,
            updating,
            language,
            tags,
            diagnostic,
            widget,
            scroll,
            save_error,
        }
    }

    pub(crate) fn translate(&self, c: &Catalog, choice: &str) {
        self.updating.set(true);
        self.widget
            .update_property(&[gtk::accessible::Property::Label(&c.text(Msg::Settings))]);
        let mut tags = vec!["auto".to_string()];
        let names = gtk::StringList::new(&[&c.text(Msg::System)]);
        for (tag, name) in &c.languages {
            tags.push(tag.clone());
            names.append(name);
        }
        let selected = tags
            .iter()
            .position(|tag| tag == choice)
            .unwrap_or_else(|| {
                tags.push(choice.to_owned());
                names.append(choice);
                tags.len() - 1
            });
        self.tags.replace(tags);
        self.language.set_model(Some(&names));
        self.language.set_selected(selected as u32);
        for translate in &self.translations {
            translate(c);
        }
        let diagnostic = c.diagnostic();
        self.diagnostic.set_text(&diagnostic);
        self.diagnostic.set_visible(!diagnostic.is_empty());
        self.updating.set(false);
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

fn wrapped_label() -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .max_width_chars(32)
        .build()
}

fn check_button(translations: &mut Vec<Translation>, key: Msg) -> gtk::CheckButton {
    let button = gtk::CheckButton::new();
    let label = wrapped_label();
    button.set_child(Some(&label));
    let check = button.clone();
    translations.push(Box::new(move |c| {
        let text = c.text(key);
        label.set_text(&text);
        check.update_property(&[gtk::accessible::Property::Label(&text)]);
    }));
    button
}

fn translated_list(translations: &mut Vec<Translation>, keys: Vec<Msg>) -> gtk::DropDown {
    let dropdown = gtk::DropDown::from_strings(&vec![""; keys.len()]);
    translations.push(Box::new({
        let dropdown = dropdown.clone();
        move |c| {
            let selected = dropdown.selected();
            let model: gtk::StringList = keys.iter().map(|key| c.text(*key)).collect();
            dropdown.set_model(Some(&model));
            dropdown.set_selected(selected);
        }
    }));
    dropdown
}

fn append_setting(
    translations: &mut Vec<Translation>,
    panel: &gtk::Box,
    title: Msg,
    control: &impl IsA<gtk::Widget>,
    unit: Option<Msg>,
) {
    let control: &gtk::Widget = control.as_ref();
    let group = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let label = wrapped_label();
    translations.push(Box::new({
        let label = label.clone();
        let control = control.clone();
        move |c| {
            let text = c.text(title);
            label.set_text(&text);
            control.update_property(&[gtk::accessible::Property::Label(&text)]);
        }
    }));
    group.append(&label);
    if let Some(unit) = unit {
        let value = gtk::Box::new(gtk::Orientation::Horizontal, 6);

        value.append(control);
        let suffix = wrapped_label();
        value.append(&suffix);
        translations.push(Box::new({
            let control = control.clone();
            move |c| {
                let text = c.text(unit);
                suffix.set_text(&text);
                control.update_property(&[gtk::accessible::Property::Description(&text)]);
            }
        }));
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
