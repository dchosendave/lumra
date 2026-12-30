//! The dock moves to another screen when the mouse is pushed against the bottom edge there, as on a Mac. One invisible row of
//! pixels at that edge notices the mouse. Only while it is there, Windows tells us how far the mouse itself moves: the pointer
//! has stopped by then. The rest of the time this costs nothing.
use crate::{app::app, gfx::*, win::*};
use std::{cell::Cell, rc::Rc, time::Instant};
use windows::{
    Win32::{
        Foundation::*,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::{KeyboardAndMouse::*, *},
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

const BACK: usize = 1;

/// A mouse that is thrown to the edge goes on for a moment. Only what comes after that counts.
const THROW: u32 = 150;
/// So long without a move, in milliseconds, and it starts again.
const PAUSE: u32 = 300;
/// How far to push after that, in steps of the mouse. That is well below a centimetre.
const FAR: i32 = 200;

#[derive(Clone, Copy, Default)]
struct Push {
    from: u32,
    last: u32,
    sum: i32,
}

impl Push {
    /// The mouse moved so far down at this time, in milliseconds. True when that was a push.
    fn more(&mut self, now: u32, down: i32) -> bool {
        if now - self.last > PAUSE || self.last == 0 {
            *self = Self { from: now, last: now, sum: 0 };
        }
        self.last = now;
        if now - self.from >= THROW {
            self.sum = (self.sum + down).max(0);
        }
        self.sum >= FAR
    }
}

pub struct Door {
    pub hwnd: HWND,
    pub screen: RECT,
    on: Cell<bool>,    // wanted now
    aside: Cell<bool>, // out of the way for a click
    hears: Cell<bool>, // the mouse is there
    push: Cell<Push>,
    start: Instant,
}

impl Door {
    pub fn new(screen: RECT) -> Result<Rc<Self>> {
        let hwnd = create(w!("lumra door"), false)?;
        let d = Rc::new(Self { hwnd, screen, on: Default::default(), aside: Default::default(), hears: Default::default(), push: Default::default(), start: Instant::now() });
        attach(hwnd, d.clone());
        let s = Surface::new(&app().gfx, hwnd, screen.right - screen.left, 1)?;
        s.canvas().fill(0, 0, s.w, s.h, 0x0100_0000); // Windows only sends the mouse to pixels that are not fully clear
        s.present(screen.left, screen.bottom - 1, 255)?; // and keeps them
        Ok(d)
    }

    pub fn show(&self, on: bool) {
        if self.on.replace(on) != on {
            self.appear();
        }
    }

    fn appear(&self) {
        let on = self.on.get() && !self.aside.get();
        if !on {
            self.hear(false);
        }
        let _ = unsafe { ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }

    /// Asks Windows for the moves of the mouse itself, or no longer.
    pub fn hear(&self, on: bool) {
        if self.hears.replace(on) == on {
            return;
        }
        self.push.set(Default::default());
        let (flags, to) = if on { (RIDEV_INPUTSINK, self.hwnd) } else { (RIDEV_REMOVE, HWND::default()) };
        let _ = unsafe { RegisterRawInputDevices(&[RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: flags, hwndTarget: to }], size_of::<RAWINPUTDEVICE>() as u32) };
    }

    fn moved(&self, l: LPARAM) {
        let (mut r, mut n) = (RAWINPUT::default(), size_of::<RAWINPUT>() as u32);
        let got = unsafe { GetRawInputData(HRAWINPUT(l.0 as *mut _), RID_INPUT, Some(&mut r as *mut _ as *mut _), &mut n, size_of::<RAWINPUTHEADER>() as u32) };
        if got == u32::MAX || r.header.dwType != RIM_TYPEMOUSE.0 || !self.hears.get() {
            return;
        }
        let m = unsafe { r.data.mouse };
        if m.usFlags.0 & 1 != 0 || pressed() {
            return; // a pen or a remote screen tells places and not moves, and a button means that something is dragged
        }
        let mut p = self.push.get();
        let enough = p.more(self.start.elapsed().as_millis() as u32 + 1, m.lLastY);
        self.push.set(p);
        if enough {
            self.hear(false);
            if let Some(d) = app().dock.get() {
                d.go(self.screen);
            }
        }
    }

    /// A click on the last row of pixels belongs to the window there.
    fn pass(&self, flags: MOUSE_EVENT_FLAGS, data: i32) {
        self.aside.set(true);
        self.appear();
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() } } };
        unsafe {
            SendInput(&[i], size_of::<INPUT>() as i32);
            SetTimer(Some(self.hwnd), BACK, 200, None);
        }
    }
}

fn pressed() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}

impl Win for Door {
    fn msg(&self, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        // Windows tells which button it means, and wants to hear which one was pressed.
        let turned = || unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        match m {
            WM_MOUSEMOVE => {
                if !self.hears.get() {
                    self.hear(true);
                    let _ = unsafe { TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }) };
                }
            }
            WM_MOUSELEAVE => self.hear(false),
            WM_INPUT => {
                self.moved(l);
                return None; // Windows wants to clean up after it
            }
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.pass(if turned() { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN }, 0),
            WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => self.pass(if turned() { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_RIGHTDOWN }, 0),
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => self.pass(MOUSEEVENTF_MIDDLEDOWN, 0),
            WM_MOUSEWHEEL => self.pass(MOUSEEVENTF_WHEEL, (w.0 >> 16) as i16 as i32),
            WM_TIMER if w.0 == BACK => {
                let mut p = POINT::default();
                let there = unsafe { GetCursorPos(&mut p) }.is_ok() && p.y == self.screen.bottom - 1 && p.x >= self.screen.left && p.x < self.screen.right;
                if !there && !pressed() {
                    let _ = unsafe { KillTimer(Some(h), BACK) };
                    self.aside.set(false);
                    self.appear();
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves of a mouse that reports 125 times a second. Returns when they count as a push.
    fn run(all: &[(u32, i32)]) -> Option<u32> {
        let mut p = Push::default();
        let mut t = 1000;
        for &(ms, down) in all {
            for _ in 0..ms / 8 {
                t += 8;
                if p.more(t, down) {
                    return Some(t - 1000);
                }
            }
        }
        None
    }

    #[test]
    fn only_a_push_on_purpose_counts() {
        assert_eq!(run(&[(140, 60)]), None, "thrown to the edge");
        assert_eq!(run(&[(140, 60), (2000, 0)]), None, "and left there");
        assert_eq!(run(&[(3000, 0)]), None, "along the edge");
        assert_eq!(run(&[(400, 6), (400, -6), (150, 6), (400, -6)]), None, "up and down");
        assert!(run(&[(1500, 8)]).is_some_and(|t| (200..600).contains(&t)), "a calm push");
        assert!(run(&[(100, 60), (500, 15)]).is_some_and(|t| t < 400), "thrown and then pushed");
    }

    #[test]
    fn a_pause_starts_again() {
        let mut p = Push::default();
        for i in 0..40 {
            assert!(!p.more(1000 + i * 400, 150), "single bumps, one after the other");
        }
    }
}
