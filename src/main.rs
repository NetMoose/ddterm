mod x11;

use std::env;
use std::ffi::OsStr;

use gtk::prelude::*;
use gtk::{gio, glib};
use vte4::prelude::*;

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
    app.connect_command_line(|app, _| {
        toggle(app);
        glib::ExitCode::SUCCESS
    });
    app.run_with_args(&["ddterm", "toggle"])
}

fn toggle(app: &gtk::Application) {
    let window = app.active_window().unwrap_or_else(|| create_window(app));
    if window.is_visible() {
        window.set_visible(false);
        return;
    }

    // Present during command-line dispatch so GTK can use the startup context
    // forwarded by the launcher (including a Wayland activation token).
    window.present();
    if let Some(terminal) = window.child() {
        terminal.grab_focus();
    }
    x11::place_at_top(&window);
}

fn create_window(app: &gtk::Application) -> gtk::Window {
    let terminal = vte4::Terminal::new();
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("ddterm")
        .default_width(900)
        .default_height(420)
        .hide_on_close(true)
        .child(&terminal)
        .build();
    if gtk::prelude::WidgetExt::display(&window).is::<gdk_x11::X11Display>() {
        window.set_decorated(false);
    }

    let weak_window = window.downgrade();
    terminal.connect_child_exited(move |_, _| {
        if let Some(window) = weak_window.upgrade() {
            window.destroy();
        }
    });
    let shell = env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into());
    let spawn = terminal.spawn_future(
        vte4::PtyFlags::DEFAULT,
        None,
        &[&shell, "-i"],
        &[],
        glib::SpawnFlags::SEARCH_PATH,
        || {},
        -1,
    );
    let weak_window = window.downgrade();
    glib::spawn_future_local(async move {
        if let Err(error) = spawn.await {
            terminal.feed(format!("Could not start shell: {error}\r\n").as_bytes());
            if let Some(window) = weak_window.upgrade() {
                window.set_hide_on_close(false);
            }
        }
    });

    window.upcast()
}
