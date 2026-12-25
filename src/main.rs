mod i18n;
mod preferences;
mod settings_panel;
mod tab_titles;
mod terminal_search;
mod window;
mod x11;

use std::cell::OnceCell;
use std::env;
use std::path::Path;

use gtk::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "com.github.NetMoose.ddterm";
const VERSION: &str = concat!("ddterm ", env!("CARGO_PKG_VERSION"));
const COMMANDS: &str = "ddterm toggle | --version | -V | --help | -h | --check-translations PATH";

fn main() -> glib::ExitCode {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    match (command.as_deref().and_then(|s| s.to_str()), args.next()) {
        (Some("--version" | "-V"), None) => {
            println!("{VERSION}");
            return glib::ExitCode::SUCCESS;
        }
        (Some("--check-translations"), Some(path)) if args.next().is_none() => {
            return match i18n::check(Path::new(&path)) {
                Ok(()) => glib::ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    glib::ExitCode::FAILURE
                }
            };
        }
        (Some("toggle"), None) => (),
        (option, extra) => {
            let catalog = i18n::Catalog::load(&preferences::saved_language());
            let usage = catalog.with(i18n::Msg::Usage, "command", COMMANDS);
            if matches!(option, Some("--help" | "-h")) && extra.is_none() {
                println!("{usage}");
                return glib::ExitCode::SUCCESS;
            }
            eprintln!("{usage}");
            return glib::ExitCode::FAILURE;
        }
    }

    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let window = OnceCell::new();
    app.connect_command_line(move |app, _| {
        window
            .get_or_init(|| window::TerminalWindow::new(app))
            .toggle();
        glib::ExitCode::SUCCESS
    });
    app.run_with_args(&["ddterm", "toggle"])
}
