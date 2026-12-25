use crate::i18n::Msg;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TabTitleFormat {
    #[default]
    Full,
    Abbreviated,
    LastSegment,
}

impl TabTitleFormat {
    pub(crate) const OPTIONS: [(Self, Msg, &str); 3] = [
        (Self::Full, Msg::Full, "full"),
        (Self::Abbreviated, Msg::Abbreviated, "abbreviated"),
        (Self::LastSegment, Msg::LastSegment, "last-segment"),
    ];

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::OPTIONS
            .iter()
            .find_map(|&(format, _, value)| (key == value).then_some(format))
    }

    pub(crate) fn key(self) -> &'static str {
        Self::OPTIONS[self.position() as usize].2
    }

    pub(crate) fn position(self) -> u32 {
        match self {
            Self::Full => 0,
            Self::Abbreviated => 1,
            Self::LastSegment => 2,
        }
    }
}

pub(crate) fn format_title(
    format: TabTitleFormat,
    title: Option<&str>,
    directory: Option<&Path>,
    home: &Path,
    default: &str,
) -> String {
    let title = title.map(str::trim).filter(|title| !title.is_empty());
    let path = directory.map(Path::to_string_lossy);
    let name = match format {
        TabTitleFormat::Full => title.or(path.as_deref()).unwrap_or(default).to_owned(),
        TabTitleFormat::Abbreviated => match (title, path.as_deref(), directory) {
            (Some(title), Some(path), Some(directory)) => {
                let home_path = directory.strip_prefix(home).ok().map(|suffix| {
                    if suffix.as_os_str().is_empty() {
                        "~".to_owned()
                    } else {
                        format!("~/{}", suffix.display())
                    }
                });
                [Some(path), home_path.as_deref()]
                    .into_iter()
                    .flatten()
                    .find_map(|suffix| {
                        let prefix = title.strip_suffix(suffix)?;
                        if prefix.is_empty() || prefix.ends_with([':', ' ']) {
                            Some(format!("{prefix}{}", abbreviate_path(suffix)))
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| title.to_owned())
            }
            (Some(title), _, _) => title.to_owned(),
            (None, Some(path), _) => abbreviate_path(path),
            (None, None, _) => default.to_owned(),
        },
        TabTitleFormat::LastSegment => match directory {
            Some(directory) => directory
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/".to_owned()),
            None => title.unwrap_or(default).to_owned(),
        },
    };
    name.replace(char::is_control, " ")
}

fn abbreviate_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    let Some((parent, last)) = trimmed.rsplit_once('/') else {
        return path.to_owned();
    };
    let mut abbreviated = String::new();
    for component in parent.split('/') {
        if let Some(initial) = component.chars().next() {
            abbreviated.push(initial);
        }
        abbreviated.push('/');
    }
    abbreviated.push_str(last);
    abbreviated
}

#[cfg(test)]
mod tests {
    use super::{TabTitleFormat::*, *};

    #[test]
    fn formats_title_and_directory() {
        let directory = Path::new("/home/andrey/work/ddterm");
        let home = Path::new("/home/andrey");
        let title = "andrey@mint:/home/andrey/work/ddterm";
        for (format, expected) in [
            (Full, title),
            (Abbreviated, "andrey@mint:/h/a/w/ddterm"),
            (LastSegment, "ddterm"),
        ] {
            assert_eq!(
                format_title(format, Some(title), Some(directory), home, "Terminal 1"),
                expected
            );
        }
        assert_eq!(
            format_title(
                Abbreviated,
                Some("andrey@mint:~/work/ddterm"),
                Some(directory),
                home,
                "Terminal 1"
            ),
            "andrey@mint:~/w/ddterm"
        );
    }

    #[test]
    fn preserves_non_path_titles_and_uses_fallbacks() {
        let home = Path::new("/home/andrey");
        let directory = Some(Path::new("/tmp/проекты/hello world"));
        let arbitrary = "Editor /someone/tmp/проекты/hello world";
        assert_eq!(
            format_title(Abbreviated, Some(arbitrary), directory, home, "Terminal 2"),
            arbitrary
        );
        assert_eq!(
            format_title(Abbreviated, None, directory, home, "Terminal 2"),
            "/t/п/hello world"
        );
        assert_eq!(
            format_title(LastSegment, Some(arbitrary), directory, home, "Terminal 2"),
            "hello world"
        );
        assert_eq!(
            format_title(LastSegment, None, Some(Path::new("/")), home, "Terminal 2"),
            "/"
        );
        for format in [Full, Abbreviated, LastSegment] {
            assert_eq!(
                format_title(format, Some(" \n "), None, home, "Терминал 2"),
                "Терминал 2"
            );
            assert_eq!(
                format_title(format, Some("npm\nwatch"), None, home, "Терминал 2"),
                "npm watch"
            );
        }
    }
}
