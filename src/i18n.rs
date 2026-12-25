use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use unic_langid::LanguageIdentifier;

mod validation;
pub(crate) use validation::check;

const ENGLISH: &str = include_str!("../locales/en.ftl");

macro_rules! messages {
    ($($name:ident => $key:literal),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(crate) enum Msg { $($name),+ }

        impl Msg {
            const ALL: &[Self] = &[$(Self::$name),+];
            fn key(self) -> &'static str {
                match self { $(Self::$name => $key),+ }
            }
        }
    };
}

messages! {
    Percent => "percent",
    LanguageName => "language-name",
    Language => "language",
    System => "system",
    Reload => "reload",
    Unavailable => "unavailable",
    Invalid => "invalid",
    Settings => "settings",
    Font => "font",
    Foreground => "foreground",
    Background => "background",
    Transparency => "transparency",
    Height => "height",
    Width => "width",
    Pixels => "pixels",
    Edge => "edge",
    Top => "top",
    Bottom => "bottom",
    Pointer => "pointer",
    VteTitles => "vte-titles",
    TitleFormat => "title-format",
    Full => "full",
    Abbreviated => "abbreviated",
    LastSegment => "last-segment",
    Inherit => "inherit",
    Highlight => "highlight",
    Hide => "hide",
    Confirm => "confirm",
    Scroll => "scroll",
    History => "history",
    HistoryHint => "history-hint",
    PerTab => "per-tab",
    Find => "find",
    NoMatches => "no-matches",
    Previous => "previous",
    Next => "next",
    CloseSearch => "close-search",
    NewTab => "new-tab",
    CloseTab => "close-tab",
    NewOutput => "new-output",
    TerminalTitle => "terminal-title",
    ClosePrompt => "close-prompt",
    Busy => "busy",
    Cancel => "cancel",
    TabName => "tab-name",
    ResetName => "reset-name",
    ShellError => "shell-error",
    SaveError => "save-error",
    Usage => "usage",
}

type Bundle = FluentBundle<FluentResource>;

pub(crate) fn tag(raw: &str) -> Option<String> {
    let id = raw.parse::<LanguageIdentifier>().ok()?;
    (id.language.as_str().len() <= 3 && !raw.eq_ignore_ascii_case("auto")).then(|| id.to_string())
}

fn bundle(id: &str, data: String) -> Result<Bundle, String> {
    let resource = FluentResource::try_new(data).map_err(|(_, errors)| format!("{errors:?}"))?;
    let mut bundle = FluentBundle::new(vec![id.parse().map_err(|_| id.to_string())?]);
    bundle.set_use_isolating(false);
    bundle
        .add_resource(resource)
        .map_err(|errors| format!("{errors:?}"))?;
    Ok(bundle)
}

fn render(bundle: &Bundle, key: &str, args: Option<&FluentArgs>) -> Option<String> {
    let pattern = bundle.get_message(key)?.value()?;
    let mut errors = Vec::new();
    let value = bundle.format_pattern(pattern, args, &mut errors);
    (errors.is_empty() && !value.trim().is_empty()).then(|| value.into_owned())
}

#[derive(Default)]
pub(crate) struct Catalog {
    bundles: BTreeMap<String, Vec<Bundle>>,
    pub(crate) languages: BTreeMap<String, String>,
    chain: Vec<String>,
    problems: Vec<String>,
    missing: Option<String>,
}

impl Catalog {
    pub(crate) fn load(language: &str) -> Self {
        let mut paths = vec![gtk::glib::user_config_dir().join("ddterm/locales")];
        if let Ok(exe) = std::env::current_exe()
            && let Some(parent) = exe.parent()
        {
            paths.push(parent.join("locales"));
        }
        // GLib puts LANGUAGE ahead of LC_ALL, even for an explicit C locale.
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()));
        if matches!(locale.as_deref(), Some("C" | "POSIX")) {
            return Self::from_paths(language, &paths, std::iter::empty());
        }
        let system = gtk::glib::language_names();
        Self::from_paths(language, &paths, system.iter().map(|s| s.as_str()))
    }

    fn from_paths<'a>(
        language: &str,
        paths: &[PathBuf],
        system: impl Iterator<Item = &'a str>,
    ) -> Self {
        let mut catalog = Self::default();
        for path in paths {
            catalog.scan(path);
        }
        catalog
            .add(
                "en".into(),
                bundle("en", ENGLISH.into()).expect("validated English catalog"),
            )
            .unwrap();
        if language == "auto" {
            for locale in system {
                let name = locale.split(['.', '@']).next().unwrap_or_default();
                if matches!(name, "C" | "POSIX") {
                    break;
                }
                if let Some(id) = tag(name)
                    && catalog.select(&id)
                {
                    break;
                }
            }
        } else if !catalog.select(language) {
            catalog.missing = Some(language.into());
        }
        if !catalog.chain.iter().any(|id| id == "en") {
            catalog.chain.push("en".into());
        }
        catalog
    }

    fn select(&mut self, id: &str) -> bool {
        let mut candidate = id;
        loop {
            if self.languages.contains_key(candidate) {
                self.chain.push(candidate.to_string());
            }
            let Some((parent, _)) = candidate.rsplit_once('-') else {
                break;
            };
            candidate = parent;
        }
        !self.chain.is_empty()
    }

    fn scan(&mut self, dir: &Path) {
        let files = match files(dir) {
            Ok(files) => files,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                self.problems.push(format!("{}: {e}", dir.display()));
                return;
            }
        };
        let mut seen = BTreeSet::new();
        for path in files {
            let result = read(&path).and_then(|(id, data)| {
                let resource = bundle(&id, data)?;
                if seen.contains(&id) {
                    return Err(format!("duplicate: {id}"));
                }
                let mut sample = FluentArgs::new();
                sample.set("number", 2);
                for name in ["file", "tag", "title", "command", "error"] {
                    sample.set(name, "…");
                }
                for &msg in Msg::ALL {
                    if resource.has_message(msg.key())
                        && render(&resource, msg.key(), Some(&sample)).is_none()
                    {
                        self.problems
                            .push(format!("{}: {}", path.display(), msg.key()));
                    }
                }
                self.add(id.clone(), resource)?;
                seen.insert(id);
                Ok(())
            });
            if let Err(error) = result {
                self.problems.push(format!("{}: {error}", path.display()));
            }
        }
    }

    fn add(&mut self, id: String, bundle: Bundle) -> Result<(), String> {
        let name = render(&bundle, Msg::LanguageName.key(), None).ok_or("language-name")?;
        self.languages.entry(id.clone()).or_insert(name);
        self.bundles.entry(id).or_default().push(bundle);
        Ok(())
    }

    pub(crate) fn diagnostic(&self) -> String {
        let mut messages = Vec::new();
        if let Some(tag) = &self.missing {
            messages.push(self.with(Msg::Unavailable, "tag", tag));
        }
        for detail in &self.problems {
            messages.push(self.with(Msg::Invalid, "file", detail));
        }
        messages.join("\n")
    }

    pub(crate) fn text(&self, msg: Msg) -> String {
        self.format(msg, None)
    }

    pub(crate) fn with(&self, msg: Msg, key: &str, value: &str) -> String {
        let mut args = FluentArgs::new();
        args.set(key, value);
        self.format(msg, Some(&args))
    }

    pub(crate) fn title(&self, number: u64) -> String {
        let mut args = FluentArgs::new();
        args.set("number", number);
        self.format(Msg::TerminalTitle, Some(&args))
    }

    fn format(&self, msg: Msg, args: Option<&FluentArgs>) -> String {
        for id in &self.chain {
            for bundle in &self.bundles[id] {
                if bundle.has_message(msg.key()) {
                    if let Some(value) = render(bundle, msg.key(), args) {
                        return value;
                    }
                    eprintln!("ddterm: {id}.ftl: {}", msg.key());
                }
            }
        }
        msg.key().into()
    }
}

fn files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.retain(|p| p.extension().is_some_and(|s| s == "ftl"));
    paths.sort();
    Ok(paths)
}

fn read(path: &Path) -> Result<(String, String), String> {
    let id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(tag)
        .ok_or("invalid language tag")?;
    let data = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    Ok((id, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn embedded_fallback_and_system_preferences() {
        let shipped = [PathBuf::from("locales")];
        check(&shipped[0]).unwrap();
        let auto =
            |locales: &[&str]| Catalog::from_paths("auto", &shipped, locales.iter().copied());
        for locale in ["C", "POSIX", "zz_ZZ.UTF-8"] {
            assert_eq!(auto(&[locale]).title(7), "Terminal 7");
        }
        assert_eq!(auto(&["zz", "ru_RU.UTF-8@variant"]).title(7), "Терминал 7");
        let bare = Catalog::from_paths("ru", &[], ["ru"].into_iter());
        assert_eq!(bare.title(7), "Terminal 7");
        assert!(bare.diagnostic().contains("ru"));
        let explicit = Catalog::from_paths("en", &shipped, ["ru"].into_iter());
        assert_eq!(
            explicit.with(Msg::ClosePrompt, "title", "<b>&{ $x }"),
            "Close “<b>&{ $x }”?"
        );
    }

    #[test]
    fn overrides_plural_forms_and_reload() {
        let dir = gtk::glib::mkdtemp(std::env::temp_dir().join("ddterm-lang-XXXXXX")).unwrap();
        let paths = [dir.clone(), PathBuf::from("locales")];
        let load = || Catalog::from_paths("auto", &paths, ["ru_RU.UTF-8"].into_iter());
        fs::write(
            dir.join("ru.ftl"),
            "language-name = RU\nsettings = Mine\nfont = { $wrong }",
        )
        .unwrap();
        let region = dir.join("ru-RU.ftl");
        fs::write(&region, "language-name = Регион\nterminal-title = { $number ->\n [one] Один\n [few] Несколько\n *[other] Много\n}").unwrap();
        let c = load();
        assert_eq!(c.languages["ru"], "RU");
        assert_eq!(c.title(1), "Один");
        assert_eq!(c.title(2), "Несколько");
        assert_eq!(c.title(5), "Много");
        assert_eq!(c.text(Msg::Settings), "Mine");
        assert_eq!(c.text(Msg::Font), "Шрифт и размер");
        assert!(c.diagnostic().contains("font"));
        fs::write(&region, "broken = {").unwrap();
        assert!(load().diagnostic().contains("ru-RU.ftl"));
        assert_eq!(load().title(2), "Терминал 2");
        fs::remove_file(region).unwrap();
        fs::write(
            dir.join("ru.ftl"),
            "language-name = RU\nsettings = { unknown }",
        )
        .unwrap();
        fs::write(dir.join("ru_ru.ftl"), "language-name = Regional").unwrap();
        fs::write(dir.join("ru-RU.ftl"), "language-name = Region").unwrap();
        assert!(load().diagnostic().contains("duplicate"));
        assert_eq!(load().text(Msg::Settings), "Настройки");
        fs::write(
            dir.join("de.ftl"),
            "language-name = Deutsch\nsettings = { unknown }",
        )
        .unwrap();
        assert_eq!(
            Catalog::from_paths("de", &paths, std::iter::empty()).text(Msg::Settings),
            "Settings"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
