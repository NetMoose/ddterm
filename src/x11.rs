use gtk::prelude::*;
use x11rb::connection::Connection;
use x11rb::protocol::randr;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Gravity};

pub(crate) fn place_at_top(window: &gtk::Window, height_percent: u8) {
    let Some(surface) = window.surface().and_downcast::<gdk_x11::X11Surface>() else {
        return;
    };
    let display = surface.display();
    // Submit GTK's map request before using the XID on our separate connection.
    display.sync();
    if let Err(error) = move_to_work_area(
        display.name().as_str(),
        surface.xid() as u32,
        height_percent,
    ) {
        eprintln!("ddterm: could not place X11 window: {error}");
    }
}

fn move_to_work_area(
    display: &str,
    window: u32,
    height_percent: u8,
) -> Result<(), Box<dyn std::error::Error>> {
    let (connection, screen_number) = x11rb::connect(Some(display))?;
    let screen = &connection.setup().roots[screen_number];
    let root = screen.root;
    let desktop_atom = connection.intern_atom(false, b"_NET_CURRENT_DESKTOP")?;
    let work_area_atom = connection.intern_atom(false, b"_NET_WORKAREA")?;
    let move_atom = connection.intern_atom(false, b"_NET_MOVERESIZE_WINDOW")?;
    let work_area_atom = work_area_atom.reply()?.atom;
    let move_atom = move_atom.reply()?.atom;
    let desktop = connection
        .get_property(
            false,
            root,
            desktop_atom.reply()?.atom,
            AtomEnum::CARDINAL,
            0,
            1,
        )?
        .reply()?
        .value32()
        .and_then(|mut values| values.next())
        .unwrap_or(0);
    let area = connection
        .get_property(
            false,
            root,
            work_area_atom,
            AtomEnum::CARDINAL,
            desktop.saturating_mul(4),
            4,
        )?
        .reply()?;
    let monitors = randr::get_monitors(&connection, root, true)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.monitors)
        .unwrap_or_default();
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.primary)
        .or_else(|| monitors.first());
    let (monitor_x, monitor_y, monitor_width, monitor_height): (i32, i32, i32, i32) = match monitor
    {
        Some(monitor) => (
            monitor.x.into(),
            monitor.y.into(),
            monitor.width.into(),
            monitor.height.into(),
        ),
        None => (
            0,
            0,
            screen.width_in_pixels.into(),
            screen.height_in_pixels.into(),
        ),
    };
    let (x, y, width, height) = match area.value32().map(Iterator::collect::<Vec<_>>).as_deref() {
        Some(&[x, y, width, height]) => {
            let left = monitor_x.max(x as i32);
            let top = monitor_y.max(y as i32);
            let right = (monitor_x + monitor_width).min(x as i32 + width as i32);
            let bottom = (monitor_y + monitor_height).min(y as i32 + height as i32);
            if right > left && bottom > top {
                (left, top, right - left, bottom - top)
            } else {
                (monitor_x, monitor_y, monitor_width, monitor_height)
            }
        }
        _ => (monitor_x, monitor_y, monitor_width, monitor_height),
    };
    // EWMH expects gravity, X/Y/width/height flags and the application source.
    let flags = u32::from(Gravity::NORTH_WEST) | (0b1111 << 8) | (1 << 12);
    let message = ClientMessageEvent::new(
        32,
        window,
        move_atom,
        [
            flags,
            x as u32,
            y as u32,
            width as u32,
            (height * i32::from(height_percent) / 100).max(1) as u32,
        ],
    );
    connection
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
            message,
        )?
        .check()?;
    Ok(())
}
