use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use gtk::{gdk, gio, glib, pango, prelude::*};

use crate::tab_titles::TabTitleFormat;

const GROUP: &str = "Terminal";
pub(crate) const X11_MIN_HEIGHT: i32 = 10;
pub(crate) const X11_MAX_HEIGHT: i32 = 100;
pub(crate) const X11_MIN_WIDTH: i32 = 10;
pub(crate) const X11_MAX_WIDTH: i32 = 100;
pub(crate) const WAYLAND_MIN_HEIGHT: i32 = 120;
pub(crate) const WAYLAND_MAX_HEIGHT: i32 = 4096;
pub(crate) const MIN_SCROLLBACK_LINES: i32 = -1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WindowEdge {
    #[default]
    Top,
    Bottom,
}

impl WindowEdge {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Preferences {
    pub(crate) language: String,
    pub(crate) font: Option<pango::FontDescription>,
    pub(crate) foreground: Option<gdk::RGBA>,
    pub(crate) background: Option<gdk::RGBA>,
    pub(crate) transparency: u8,
    pub(crate) x11_height: u8,
    pub(crate) x11_width: u8,
    pub(crate) x11_edge: WindowEdge,
    pub(crate) show_on_pointer_monitor: bool,
    pub(crate) wayland_height: i32,
    pub(crate) use_vte_titles: bool,
    pub(crate) tab_title_format: TabTitleFormat,
    pub(crate) inherit_working_directory: bool,
    pub(crate) highlight_tab_activity: bool,
    pub(crate) hide_on_focus_loss: bool,
    pub(crate) confirm_close_busy_tab: bool,
    // Absent values keep the defaults supplied by the running VTE version.
    pub(crate) scrollback_lines: Option<i32>,
    pub(crate) scroll_on_output: Option<bool>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            font: None,
            foreground: None,
            background: None,
            transparency: 0,
            x11_height: 50,
            x11_width: X11_MAX_WIDTH as u8,
            x11_edge: WindowEdge::default(),
            show_on_pointer_monitor: false,
            wayland_height: 420,
            use_vte_titles: false,
            tab_title_format: TabTitleFormat::Full,
            inherit_working_directory: false,
            highlight_tab_activity: false,
            hide_on_focus_loss: false,
            confirm_close_busy_tab: false,
            scrollback_lines: None,
            scroll_on_output: None,
        }
    }
}

impl Preferences {
    pub(crate) fn load() -> Self {
        Self::load_from(&settings_path())
    }

    pub(crate) fn save(&self) -> Result<(), Box<dyn Error>> {
        self.save_to(&settings_path())
    }

    fn load_from(path: &Path) -> Self {
        let defaults = Self::default();
        let data = glib::KeyFile::new();
        if data.load_from_file(path, glib::KeyFileFlags::NONE).is_err() {
            return defaults;
        }

        let integer = |key, min, max| {
            data.integer(GROUP, key)
                .ok()
                .filter(|value| (min..=max).contains(value))
        };
        let color = |key| {
            data.string(GROUP, key)
                .ok()
                .and_then(|value| gdk::RGBA::parse(value.as_str()).ok())
                // Opacity is configured separately from both colors.
                .filter(|value| value.is_opaque())
        };
        let font = data
            .string(GROUP, "font")
            .ok()
            .map(|value| pango::FontDescription::from_string(&value))
            .filter(|font| {
                font.size() > 0
                    && font
                        .family()
                        .is_some_and(|family| !family.trim().is_empty())
            });

        Self {
            language: language(&data),
            font,
            foreground: color("foreground"),
            background: color("background"),
            transparency: integer("transparency", 0, 100)
                .map_or(defaults.transparency, |value| value as u8),
            x11_height: integer("x11-height", X11_MIN_HEIGHT, X11_MAX_HEIGHT)
                .map_or(defaults.x11_height, |value| value as u8),
            x11_width: integer("x11-width", X11_MIN_WIDTH, X11_MAX_WIDTH)
                .map_or(defaults.x11_width, |value| value as u8),
            x11_edge: data
                .string(GROUP, "x11-edge")
                .ok()
                .and_then(|value| WindowEdge::from_key(&value))
                .unwrap_or_default(),
            show_on_pointer_monitor: data
                .boolean(GROUP, "show-on-pointer-monitor")
                .unwrap_or(defaults.show_on_pointer_monitor),
            wayland_height: integer("wayland-height", WAYLAND_MIN_HEIGHT, WAYLAND_MAX_HEIGHT)
                .unwrap_or(defaults.wayland_height),
            use_vte_titles: data
                .boolean(GROUP, "use-vte-titles")
                .unwrap_or(defaults.use_vte_titles),
            tab_title_format: data
                .string(GROUP, "tab-title-format")
                .ok()
                .and_then(|value| TabTitleFormat::from_key(&value))
                .unwrap_or(defaults.tab_title_format),
            inherit_working_directory: data
                .boolean(GROUP, "inherit-working-directory")
                .unwrap_or(defaults.inherit_working_directory),
            highlight_tab_activity: data
                .boolean(GROUP, "highlight-tab-activity")
                .unwrap_or(defaults.highlight_tab_activity),
            hide_on_focus_loss: data
                .boolean(GROUP, "hide-on-focus-loss")
                .unwrap_or(defaults.hide_on_focus_loss),
            confirm_close_busy_tab: data
                .boolean(GROUP, "confirm-close-busy-tab")
                .unwrap_or(defaults.confirm_close_busy_tab),
            scrollback_lines: integer("scrollback-lines", MIN_SCROLLBACK_LINES, i32::MAX),
            scroll_on_output: data.boolean(GROUP, "scroll-on-output").ok(),
        }
    }

    fn save_to(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = glib::KeyFile::new();
        data.set_string(GROUP, "language", &self.language);
        if let Some(font) = &self.font {
            data.set_string(GROUP, "font", &font.to_string());
        }
        for (key, color) in [
            ("foreground", self.foreground),
            ("background", self.background),
        ] {
            if let Some(color) = color {
                data.set_string(GROUP, key, &color.to_str());
            }
        }
        data.set_integer(GROUP, "transparency", i32::from(self.transparency));
        data.set_integer(GROUP, "x11-height", i32::from(self.x11_height));
        data.set_integer(GROUP, "x11-width", i32::from(self.x11_width));
        data.set_string(GROUP, "x11-edge", self.x11_edge.key());
        data.set_boolean(
            GROUP,
            "show-on-pointer-monitor",
            self.show_on_pointer_monitor,
        );
        data.set_integer(GROUP, "wayland-height", self.wayland_height);
        data.set_boolean(GROUP, "use-vte-titles", self.use_vte_titles);
        data.set_string(GROUP, "tab-title-format", self.tab_title_format.key());
        data.set_boolean(
            GROUP,
            "inherit-working-directory",
            self.inherit_working_directory,
        );
        data.set_boolean(GROUP, "highlight-tab-activity", self.highlight_tab_activity);
        data.set_boolean(GROUP, "hide-on-focus-loss", self.hide_on_focus_loss);
        data.set_boolean(GROUP, "confirm-close-busy-tab", self.confirm_close_busy_tab);
        if let Some(lines) = self.scrollback_lines {
            data.set_integer(GROUP, "scrollback-lines", lines);
        }
        if let Some(scroll) = self.scroll_on_output {
            data.set_boolean(GROUP, "scroll-on-output", scroll);
        }
        gio::File::for_path(path).replace_contents(
            data.to_data().as_bytes(),
            None,
            false,
            gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
            None::<&gio::Cancellable>,
        )?;
        Ok(())
    }
}

fn language(data: &glib::KeyFile) -> String {
    data.string(GROUP, "language")
        .ok()
        .and_then(|s| crate::i18n::tag(&s))
        .unwrap_or_else(|| "auto".into())
}

pub(crate) fn saved_language() -> String {
    let data = glib::KeyFile::new();
    let _ = data.load_from_file(settings_path(), glib::KeyFileFlags::NONE);
    language(&data)
}

fn settings_path() -> PathBuf {
    glib::user_config_dir().join("ddterm/settings.ini")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            Self(glib::mkdtemp(std::env::temp_dir().join("ddterm-settings-XXXXXX")).unwrap())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn language_is_optional_and_normalized() {
        let data = glib::KeyFile::new();
        assert_eq!(language(&data), "auto");
        for (input, expected) in [
            ("auto", "auto"),
            ("not a tag", "auto"),
            ("pt_br", "pt-BR"),
            ("fr", "fr"),
        ] {
            data.set_string(GROUP, "language", input);
            assert_eq!(language(&data), expected);
        }
    }

    #[test]
    fn missing_file_uses_defaults() {
        let dir = TempDir::new();
        let preferences = Preferences::load_from(&dir.0.join("settings.ini"));
        assert_eq!(preferences.font, None);
        assert_eq!(preferences.foreground, None);
        assert_eq!(preferences.background, None);
        assert_eq!(preferences.transparency, 0);
        assert_eq!(preferences.x11_height, 50);
        assert_eq!(preferences.x11_width, 100);
        assert_eq!(preferences.x11_edge, WindowEdge::Top);
        assert!(!preferences.show_on_pointer_monitor);
        assert_eq!(preferences.wayland_height, 420);
        assert!(!preferences.use_vte_titles);
        assert_eq!(preferences.tab_title_format, TabTitleFormat::Full);
        assert!(!preferences.inherit_working_directory);
        assert!(!preferences.highlight_tab_activity);
        assert!(!preferences.hide_on_focus_loss);
        assert!(!preferences.confirm_close_busy_tab);
        assert_eq!(preferences.scrollback_lines, None);
        assert_eq!(preferences.scroll_on_output, None);
    }

    #[test]
    fn invalid_fields_leave_other_settings_intact() {
        let dir = TempDir::new();
        let path = dir.0.join("settings.ini");
        fs::write(
            &path,
            concat!(
                "[Terminal]\nfont=Monospace 0\nforeground=bogus\nbackground=#112233\n",
                "transparency=101\nx11-height=65\nwayland-height=-30\n",
                "use-vte-titles=bogus\ntab-title-format=last-segment\nshow-on-pointer-monitor=bogus\n",
                "x11-width=9\nx11-edge=middle\ninherit-working-directory=bogus\n",
                "highlight-tab-activity=bogus\nhide-on-focus-loss=bogus\n",
                "confirm-close-busy-tab=bogus\nscrollback-lines=-2\nscroll-on-output=bogus\n",
            ),
        )
        .unwrap();
        let preferences = Preferences::load_from(&path);
        assert_eq!(preferences.font, None);
        assert_eq!(preferences.foreground, None);
        assert_eq!(
            preferences.background,
            Some(gdk::RGBA::parse("#112233").unwrap())
        );
        assert_eq!(preferences.transparency, 0);
        assert_eq!(preferences.x11_height, 65);
        assert_eq!(preferences.x11_width, 100);
        assert_eq!(preferences.x11_edge, WindowEdge::Top);
        assert!(!preferences.show_on_pointer_monitor);
        assert_eq!(preferences.wayland_height, 420);
        assert!(!preferences.use_vte_titles);
        assert_eq!(preferences.tab_title_format, TabTitleFormat::LastSegment);
        assert!(!preferences.inherit_working_directory);
        assert!(!preferences.highlight_tab_activity);
        assert!(!preferences.hide_on_focus_loss);
        assert!(!preferences.confirm_close_busy_tab);
        assert_eq!(preferences.scrollback_lines, None);
        assert_eq!(preferences.scroll_on_output, None);

        fs::write(
            &path,
            "[Terminal]\nfont=Monospace 13\nbackground=broken\ntransparency=40\nx11-height=300\nwayland-height=600\nuse-vte-titles=true\ntab-title-format=bogus\n",
        )
        .unwrap();
        let preferences = Preferences::load_from(&path);
        assert_eq!(
            preferences.font,
            Some(pango::FontDescription::from_string("Monospace 13"))
        );
        assert_eq!(preferences.foreground, None);
        assert_eq!(preferences.background, None);
        assert_eq!(preferences.transparency, 40);
        assert_eq!(preferences.x11_height, 50);
        assert_eq!(preferences.wayland_height, 600);
        assert!(preferences.use_vte_titles);
        assert_eq!(preferences.tab_title_format, TabTitleFormat::Full);
        assert_eq!(preferences.scrollback_lines, None);
        assert_eq!(preferences.scroll_on_output, None);
    }

    #[test]
    fn saves_and_replaces_preferences_for_both_backends() {
        let dir = TempDir::new();
        let path = dir.0.join("ddterm/settings.ini");
        Preferences::default().save_to(&path).unwrap();
        let defaults = fs::read_to_string(&path).unwrap();
        assert!(!defaults.contains("scrollback-lines"));
        assert!(!defaults.contains("scroll-on-output"));
        let expected = Preferences {
            language: "ru".into(),
            font: Some(pango::FontDescription::from_string("Monospace Bold 15")),
            foreground: Some(gdk::RGBA::parse("#acbdce").unwrap()),
            background: Some(gdk::RGBA::parse("#123456").unwrap()),
            transparency: 29,
            x11_height: 75,
            x11_width: 68,
            x11_edge: WindowEdge::Bottom,
            show_on_pointer_monitor: true,
            wayland_height: 500,
            use_vte_titles: true,
            tab_title_format: TabTitleFormat::Abbreviated,
            inherit_working_directory: true,
            highlight_tab_activity: true,
            hide_on_focus_loss: true,
            confirm_close_busy_tab: true,
            scrollback_lines: Some(2000),
            scroll_on_output: Some(false),
        };
        expected.save_to(&path).unwrap();
        let restored = Preferences::load_from(&path);
        assert_eq!(restored.language, expected.language);
        assert_eq!(restored.font, expected.font);
        assert_eq!(restored.foreground, expected.foreground);
        assert_eq!(restored.background, expected.background);
        assert_eq!(restored.transparency, expected.transparency);
        assert_eq!(restored.x11_height, expected.x11_height);
        assert_eq!(restored.x11_width, expected.x11_width);
        assert_eq!(restored.x11_edge, expected.x11_edge);
        assert!(restored.show_on_pointer_monitor);
        assert_eq!(restored.wayland_height, expected.wayland_height);
        assert!(restored.use_vte_titles);
        assert_eq!(restored.tab_title_format, expected.tab_title_format);
        assert!(restored.inherit_working_directory);
        assert!(restored.highlight_tab_activity);
        assert!(restored.hide_on_focus_loss);
        assert!(restored.confirm_close_busy_tab);
        assert_eq!(restored.scrollback_lines, expected.scrollback_lines);
        assert_eq!(restored.scroll_on_output, expected.scroll_on_output);
        Preferences {
            use_vte_titles: false,
            ..restored
        }
        .save_to(&path)
        .unwrap();
        let disabled = Preferences::load_from(&path);
        assert!(!disabled.use_vte_titles);
        assert!(disabled.show_on_pointer_monitor);
        assert_eq!(disabled.tab_title_format, expected.tab_title_format);
        assert_eq!(disabled.x11_width, expected.x11_width);
        assert_eq!(disabled.x11_edge, expected.x11_edge);
    }

    #[test]
    fn failed_replacement_preserves_the_destination() {
        let dir = TempDir::new();
        let path = dir.0.join("settings.ini");
        fs::create_dir(&path).unwrap();
        let existing = path.join("existing");
        fs::write(&existing, "existing settings").unwrap();

        assert!(Preferences::default().save_to(&path).is_err());
        assert_eq!(fs::read_to_string(existing).unwrap(), "existing settings");
    }
}
