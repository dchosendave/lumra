//! Reserves a strip at the edge of the screen, using the documented "app bar" interface.
use windows::Win32::{Foundation::*, UI::Shell::*};

pub const NOTIFY: u32 = 0x8000 + 40;

fn data(h: HWND) -> APPBARDATA {
    // Windows does not look at lParam in these requests. The mark is for tray.rs, through which they may go.
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: h, uCallbackMessage: NOTIFY, lParam: LPARAM(crate::tray::mark()), ..Default::default() }
}

/// Reserves `size` pixels at this edge (`ABE_TOP` and so on) of a screen and returns the granted rectangle.
pub fn reserve(h: HWND, edge: u32, size: i32, screen: RECT) -> RECT {
    let mut d = data(h);
    d.uEdge = edge;
    d.rc = strip(screen, edge, size);
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut d); // harmless if already registered
        SHAppBarMessage(ABM_QUERYPOS, &mut d);
        d.rc = strip(d.rc, edge, size); // Windows only moves the outer side
        SHAppBarMessage(ABM_SETPOS, &mut d);
    }
    d.rc
}

/// The part of this rectangle that lies along one of its edges and is this wide.
fn strip(r: RECT, edge: u32, size: i32) -> RECT {
    match edge {
        ABE_TOP => RECT { bottom: r.top + size, ..r },
        ABE_LEFT => RECT { right: r.left + size, ..r },
        ABE_RIGHT => RECT { left: r.right - size, ..r },
        _ => RECT { top: r.bottom - size, ..r },
    }
}

pub fn release(h: HWND) {
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut data(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_lie_along_their_edge() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1200 };
        assert_eq!(strip(screen, ABE_TOP, 35), RECT { left: 0, top: 0, right: 1920, bottom: 35 });
        assert_eq!(strip(screen, ABE_BOTTOM, 90), RECT { left: 0, top: 1110, right: 1920, bottom: 1200 });
        assert_eq!(strip(screen, ABE_LEFT, 90), RECT { left: 0, top: 0, right: 90, bottom: 1200 });
        assert_eq!(strip(screen, ABE_RIGHT, 90), RECT { left: 1830, top: 0, right: 1920, bottom: 1200 });
        // Another bar already stands there, and Windows moved ours beside it.
        assert_eq!(strip(RECT { left: 60, top: 35, right: 150, bottom: 1200 }, ABE_LEFT, 90), RECT { left: 60, top: 35, right: 150, bottom: 1200 });
    }
}
