mod preferences;
mod settings_panel;
mod tab_titles;
mod terminal_search;
mod window;
mod x11;

use std::cell::OnceCell;
use std::env;
use std::ffi::OsStr;

use gtk::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "com.github.NetMoose.ddterm";
const USAGE: &str = "Usage: ddterm toggle";

fn main() -> glib::ExitCode {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    if args.next().is_some() {
        eprintln!("{USAGE}");
        return glib::ExitCode::FAILURE;
    }
    match command.as_deref().and_then(OsStr::to_str) {
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return glib::ExitCode::SUCCESS;
        }
        Some("toggle") => (),
        _ => {
            eprintln!("{USAGE}");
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
