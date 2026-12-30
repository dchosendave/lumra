//! The screens of this PC. The main one begins at 0, 0. The Island is there, and every other one has a menu bar of its own.
use crate::app::app;
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::IsWindow},
    core::BOOL,
};

pub fn all() -> Vec<RECT> {
    unsafe extern "system" fn one(_: HMONITOR, _: HDC, r: *mut RECT, v: LPARAM) -> BOOL {
        unsafe { (*(v.0 as *mut Vec<RECT>)).push(*r) };
        true.into()
    }
    let mut v: Vec<RECT> = vec![];
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(one), LPARAM(&mut v as *mut _ as isize)) };
    v
}

pub fn main() -> RECT {
    RECT { left: 0, top: 0, right: app().sw, bottom: app().sh }
}

fn is_main(s: &RECT) -> bool {
    (s.left, s.top) == (0, 0)
}

/// All but the main one.
pub fn others() -> Vec<RECT> {
    all().into_iter().filter(|s| !is_main(s)).collect()
}

fn info(m: HMONITOR) -> MONITORINFO {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(m, &mut i) };
    i
}

/// The screen with this place, or the nearest one.
pub fn at(x: i32, y: i32) -> RECT {
    info(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) }).rcMonitor
}

/// The screen that shows most of this window.
pub fn of(h: HWND) -> RECT {
    info(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }).rcMonitor
}

/// The screen in use: the one with the window that was used last. Its menu bar is not dimmed.
pub fn active() -> RECT {
    let h = app().active.get();
    if !h.is_invalid() && unsafe { IsWindow(Some(h)) }.as_bool() { of(h) } else { main() }
}

/// The smallest place with all of these screens in it.
pub fn around(all: &[RECT]) -> RECT {
    let both = |a: RECT, b: &RECT| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) };
    all.iter().skip(1).fold(all.first().copied().unwrap_or_default(), both)
}

/// The part of that screen which the bar and the dock leave free.
pub fn room(h: HWND) -> RECT {
    info(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }).rcWork
}

/// Where panels at the right of this screen end: at its edge, or beside a dock that stands there.
pub fn right(s: &RECT) -> i32 {
    if is_main(s) { app().right() } else { s.right }
}

/// Another screen begins at the right edge of this one, so what slides out there would be seen on it.
pub fn goes_on(s: &RECT, all: &[RECT]) -> bool {
    all.iter().any(|o| o.left == s.right && o.top < s.bottom && o.bottom > s.top)
}

/// The same at the bottom.
pub fn goes_down(s: &RECT, all: &[RECT]) -> bool {
    all.iter().any(|o| o.top == s.bottom && o.left < s.right && o.right > s.left)
}

/// The part of this screen which the bar and the dock leave free.
pub fn free(s: &RECT) -> RECT {
    info(unsafe { MonitorFromRect(s, MONITOR_DEFAULTTONEAREST) }).rcWork
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_screen_at_the_right() {
        let at = |x, y| RECT { left: x, top: y, right: x + 1920, bottom: y + 1080 };
        let all = [at(0, 0), at(-1920, 100), at(0, -1080)];
        assert!(goes_on(&all[1], &all));
        assert!(!goes_on(&all[0], &all) && !goes_on(&all[2], &all));
        assert_eq!(around(&all), RECT { left: -1920, top: -1080, right: 1920, bottom: 1180 });
        assert_eq!(around(&all[1..2]), all[1]);
        assert!(goes_down(&all[2], &all) && !goes_down(&all[0], &all) && !goes_down(&all[1], &all));
    }
}
