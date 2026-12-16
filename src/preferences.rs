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
pub(crate) const WAYLAND_MIN_HEIGHT: i32 = 120;
pub(crate) const WAYLAND_MAX_HEIGHT: i32 = 4096;

#[derive(Clone, Debug)]
pub(crate) struct Preferences {
    pub(crate) font: Option<pango::FontDescription>,
    pub(crate) foreground: Option<gdk::RGBA>,
    pub(crate) background: Option<gdk::RGBA>,
    pub(crate) transparency: u8,
    pub(crate) x11_height: u8,
    pub(crate) show_on_pointer_monitor: bool,
    pub(crate) wayland_height: i32,
    pub(crate) use_vte_titles: bool,
    pub(crate) tab_title_format: TabTitleFormat,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            font: None,
            foreground: None,
            background: None,
            transparency: 0,
            x11_height: 50,
            show_on_pointer_monitor: false,
            wayland_height: 420,
            use_vte_titles: false,
            tab_title_format: TabTitleFormat::Full,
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
            font,
            foreground: color("foreground"),
            background: color("background"),
            transparency: integer("transparency", 0, 100)
                .map_or(defaults.transparency, |value| value as u8),
            x11_height: integer("x11-height", X11_MIN_HEIGHT, X11_MAX_HEIGHT)
                .map_or(defaults.x11_height, |value| value as u8),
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
        }
    }

    fn save_to(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = glib::KeyFile::new();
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
        data.set_boolean(
            GROUP,
            "show-on-pointer-monitor",
            self.show_on_pointer_monitor,
        );
        data.set_integer(GROUP, "wayland-height", self.wayland_height);
        data.set_boolean(GROUP, "use-vte-titles", self.use_vte_titles);
        data.set_string(GROUP, "tab-title-format", self.tab_title_format.key());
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
    fn missing_file_uses_defaults() {
        let dir = TempDir::new();
        let preferences = Preferences::load_from(&dir.0.join("settings.ini"));
        assert_eq!(preferences.font, None);
        assert_eq!(preferences.foreground, None);
        assert_eq!(preferences.background, None);
        assert_eq!(preferences.transparency, 0);
        assert_eq!(preferences.x11_height, 50);
        assert!(!preferences.show_on_pointer_monitor);
        assert_eq!(preferences.wayland_height, 420);
        assert!(!preferences.use_vte_titles);
        assert_eq!(preferences.tab_title_format, TabTitleFormat::Full);
    }

    #[test]
    fn invalid_fields_leave_other_settings_intact() {
        let dir = TempDir::new();
        let path = dir.0.join("settings.ini");
        fs::write(
            &path,
            "[Terminal]\nfont=Monospace 0\nforeground=bogus\nbackground=#112233\ntransparency=101\nx11-height=65\nwayland-height=-30\nuse-vte-titles=bogus\ntab-title-format=last-segment\nshow-on-pointer-monitor=bogus\n",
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
        assert!(!preferences.show_on_pointer_monitor);
        assert_eq!(preferences.wayland_height, 420);
        assert!(!preferences.use_vte_titles);
        assert_eq!(preferences.tab_title_format, TabTitleFormat::LastSegment);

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
    }

    #[test]
    fn saves_and_replaces_preferences_for_both_backends() {
        let dir = TempDir::new();
        let path = dir.0.join("ddterm/settings.ini");
        Preferences::default().save_to(&path).unwrap();
        let expected = Preferences {
            font: Some(pango::FontDescription::from_string("Monospace Bold 15")),
            foreground: Some(gdk::RGBA::parse("#acbdce").unwrap()),
            background: Some(gdk::RGBA::parse("#123456").unwrap()),
            transparency: 29,
            x11_height: 75,
            show_on_pointer_monitor: true,
            wayland_height: 500,
            use_vte_titles: true,
            tab_title_format: TabTitleFormat::Abbreviated,
        };
        expected.save_to(&path).unwrap();
        let restored = Preferences::load_from(&path);
        assert_eq!(restored.font, expected.font);
        assert_eq!(restored.foreground, expected.foreground);
        assert_eq!(restored.background, expected.background);
        assert_eq!(restored.transparency, expected.transparency);
        assert_eq!(restored.x11_height, expected.x11_height);
        assert!(restored.show_on_pointer_monitor);
        assert_eq!(restored.wayland_height, expected.wayland_height);
        assert!(restored.use_vte_titles);
        assert_eq!(restored.tab_title_format, expected.tab_title_format);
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
