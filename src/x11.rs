use crate::preferences::WindowEdge;
use gtk::prelude::*;
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::randr;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Gravity};

pub(crate) enum MonitorTarget {
    Primary,
    Pointer,
    Current,
}

pub(crate) fn place_window(
    window: &gtk::Window,
    height_percent: u8,
    width_percent: u8,
    edge: WindowEdge,
    target: MonitorTarget,
) {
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
        width_percent,
        edge,
        target,
    ) {
        eprintln!("ddterm: could not place X11 window: {error}");
    }
}

fn move_to_work_area(
    display: &str,
    window: u32,
    height_percent: u8,
    width_percent: u8,
    edge: WindowEdge,
    target: MonitorTarget,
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
    let position = match target {
        MonitorTarget::Primary => None,
        MonitorTarget::Pointer => connection
            .query_pointer(root)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .filter(|reply| reply.same_screen)
            .map(|reply| (reply.root_x, reply.root_y)),
        MonitorTarget::Current => connection
            .get_geometry(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|geometry| {
                connection
                    .translate_coordinates(
                        window,
                        root,
                        (geometry.width / 2) as i16,
                        (geometry.height / 2) as i16,
                    )
                    .ok()
            })
            .and_then(|cookie| cookie.reply().ok())
            .filter(|reply| reply.same_screen)
            .map(|reply| (reply.dst_x, reply.dst_y)),
    };
    let monitor = choose_monitor(&monitors, position);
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
    let work_area = match area.value32().map(Iterator::collect::<Vec<_>>).as_deref() {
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
    // Center and align using the size the window manager can actually grant.
    let minimum_size = WmSizeHints::get_normal_hints(&connection, window)
        .ok()
        .and_then(|cookie| cookie.reply().ok().flatten())
        .and_then(|hints| hints.min_size)
        .unwrap_or((1, 1));
    let (x, y, width, height) =
        window_geometry(work_area, height_percent, width_percent, edge, minimum_size);
    // EWMH expects gravity, X/Y/width/height flags and the application source.
    let flags = u32::from(Gravity::NORTH_WEST) | (0b1111 << 8) | (1 << 12);
    let message = ClientMessageEvent::new(
        32,
        window,
        move_atom,
        [flags, x as u32, y as u32, width as u32, height as u32],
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

fn window_geometry(
    (x, y, work_width, work_height): (i32, i32, i32, i32),
    height_percent: u8,
    width_percent: u8,
    edge: WindowEdge,
    (minimum_width, minimum_height): (i32, i32),
) -> (i32, i32, i32, i32) {
    let width = (work_width * i32::from(width_percent) / 100).max(minimum_width.max(1));
    let height = (work_height * i32::from(height_percent) / 100).max(minimum_height.max(1));
    let left = x + (work_width - width) / 2;
    let top = match edge {
        WindowEdge::Top => y,
        WindowEdge::Bottom => y + work_height - height,
    };
    (left, top, width, height)
}

fn choose_monitor(
    monitors: &[randr::MonitorInfo],
    position: Option<(i16, i16)>,
) -> Option<&randr::MonitorInfo> {
    let primary = monitors.iter().find(|monitor| monitor.primary);
    if let Some((x, y)) = position {
        let contains = |monitor: &&randr::MonitorInfo| {
            let (left, top) = (i32::from(monitor.x), i32::from(monitor.y));
            let (x, y) = (i32::from(x), i32::from(y));
            (left..left + i32::from(monitor.width)).contains(&x)
                && (top..top + i32::from(monitor.height)).contains(&y)
        };
        if let Some(monitor) = primary
            .filter(contains)
            .or_else(|| monitors.iter().find(contains))
        {
            return Some(monitor);
        }
    }
    primary.or_else(|| monitors.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_full_width_with_top_and_centers_partial_width_at_bottom() {
        let work_area = (-800, 140, 800, 550);
        assert_eq!(
            window_geometry(work_area, 40, 100, WindowEdge::Top, (1, 1)),
            (-800, 140, 800, 220)
        );
        assert_eq!(
            window_geometry(work_area, 40, 75, WindowEdge::Bottom, (1, 1)),
            (-700, 470, 600, 220)
        );
    }

    #[test]
    fn aligns_using_the_window_minimum_size_when_it_exceeds_the_requested_size() {
        assert_eq!(
            window_geometry((16, 24, 800, 600), 15, 50, WindowEdge::Bottom, (440, 120)),
            (196, 504, 440, 120)
        );
    }

    #[test]
    fn selects_monitor_by_position_with_primary_and_first_fallbacks() {
        let monitors = [
            randr::MonitorInfo {
                name: 1,
                x: -800,
                y: 120,
                width: 800,
                height: 600,
                ..Default::default()
            },
            randr::MonitorInfo {
                name: 2,
                primary: true,
                width: 1920,
                height: 1080,
                ..Default::default()
            },
        ];
        let selected = |position| choose_monitor(&monitors, position).map(|monitor| monitor.name);
        assert_eq!(selected(Some((-1, 120))), Some(1));
        assert_eq!(selected(Some((0, 120))), Some(2));
        assert_eq!(selected(Some((-1, 119))), Some(2));
        assert_eq!(selected(None), Some(2));
        assert_eq!(choose_monitor(&monitors[..1], None).unwrap().name, 1);
        assert!(choose_monitor(&[], Some((0, 0))).is_none());
    }

    #[test]
    fn prefers_primary_when_monitor_rectangles_overlap() {
        let monitors = [
            randr::MonitorInfo {
                name: 1,
                width: 800,
                height: 600,
                ..Default::default()
            },
            randr::MonitorInfo {
                name: 2,
                primary: true,
                width: 800,
                height: 600,
                ..Default::default()
            },
        ];
        assert_eq!(choose_monitor(&monitors, Some((4, 5))).unwrap().name, 2);
    }
}
