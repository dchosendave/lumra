//! What a Mac's lock screen looks like: the wallpaper, the date, a large glass clock, and your picture and name at the bottom.
//! Only the drawing. curtain.rs shows it as a screen saver, and the sign-in page (a program of its own) uses this file too.
use crate::{
    gfx::*,
    signs::{Sign, draw_battery, sign},
    sys,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        System::Com::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::*,
};

/// Reads a picture and cuts it so that it fills this size, as Windows does with the wallpaper.
pub fn picture(file: &[u8], w: u32, h: u32) -> Result<Vec<u32>> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bytes = f.CreateStream()?;
        bytes.InitializeFromMemory(file)?;
        let d = f.CreateDecoderFromStream(&bytes, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&d.GetFrame(0)?, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut iw, mut ih) = (0, 0);
        c.GetSize(&mut iw, &mut ih)?;
        let (sw, sh) = fill(iw, ih, w, h);
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&c, sw, sh, WICBitmapInterpolationModeFant)?;
        let mut px = vec![0u32; (w * h) as usize];
        let part = WICRect { X: ((sw - w) / 2) as i32, Y: ((sh - h) / 2) as i32, Width: w as i32, Height: h as i32 };
        s.CopyPixels(&part, w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
        Ok(px)
    }
}

/// The smallest size with the same shape that covers `w` x `h`.
fn fill(iw: u32, ih: u32, w: u32, h: u32) -> (u32, u32) {
    let k = (w as f64 / iw.max(1) as f64).max(h as f64 / ih.max(1) as f64);
    (((iw as f64 * k).round() as u32).max(w), ((ih as f64 * k).round() as u32).max(h))
}

pub fn rgb(p: u32) -> [f32; 3] {
    [(p >> 16 & 255) as f32, (p >> 8 & 255) as f32, (p & 255) as f32]
}

/// How much of each pixel a shape covers.
pub struct Mask {
    pub w: i32,
    pub h: i32,
    a: Vec<u8>,
}

impl Mask {
    /// One line of text with room for its shadow.
    pub fn text(g: &Gfx, s: &str, size: f32, weight: i32, room: f32) -> Result<Self> {
        let f = g.font(size, weight)?;
        let (w, h) = ((text_width(g, &f, s)? + 2.0 * room).ceil(), (size * 1.4 + 2.0 * room).ceil());
        let p = g.sprite(w as i32, h as i32, |rt| Ok(text(rt, &f, s, rect(0.0, 0.0, w, h), &brush(rt, rgba(1.0, 1.0, 1.0, 1.0))?, Align::Center)))?;
        let (w, h, a) = p.cover();
        Ok(Self { w, h, a })
    }

    pub fn disc(r: f32) -> Self {
        let n = (2.0 * r).ceil() as i32;
        let away = |x: i32, y: i32| (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r);
        Self { w: n, h: n, a: (0..n * n).map(|i| ((r - away(i % n, i / n) + 0.5).clamp(0.0, 1.0) * 255.0) as u8).collect() }
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h { 0.0 } else { self.a[(y * self.w + x) as usize] as f32 / 255.0 }
    }

    /// Three box blurs in each direction look like a real soft shadow.
    pub fn soft(&self, r: i32) -> Self {
        let mut a = self.a.clone();
        for _ in 0..3 {
            line_blur(&mut a, self.w, self.h, 1, self.w, r);
            line_blur(&mut a, self.h, self.w, self.w, 1, r);
        }
        Self { w: self.w, h: self.h, a }
    }
}

/// Averages each pixel with `r` neighbours on both sides, along `rows` lines of `n` pixels.
fn line_blur(a: &mut [u8], n: i32, rows: i32, step: i32, next: i32, r: i32) {
    let mut line = vec![0i32; n as usize];
    for row in 0..rows {
        let i = |x: i32| (row * next + x * step) as usize;
        for x in 0..n {
            line[x as usize] = a[i(x)] as i32;
        }
        let v = |x: i32| if x < 0 || x >= n { 0 } else { line[x as usize] };
        let mut sum: i32 = (-r..=r).map(v).sum();
        for x in 0..n {
            a[i(x)] = (sum / (2 * r + 1)) as u8;
            sum += v(x + r + 1) - v(x - r);
        }
    }
}

/// The wallpaper, very small and soft: the light that comes through the glass of the clock.
pub struct Light {
    w: i32,
    h: i32,
    px: Vec<[f32; 3]>,
}

impl Light {
    fn new(px: &[u32], w: i32, h: i32) -> Self {
        const N: i32 = 32;
        let (lw, lh) = ((w / N).max(1), (h / N).max(1));
        let small = |x: i32, y: i32| {
            // Every fourth pixel is enough for an average.
            let (mut sum, mut n) = ([0.0; 3], 0.0);
            for j in (y * h / lh..(y + 1) * h / lh).step_by(4) {
                for i in (x * w / lw..(x + 1) * w / lw).step_by(4) {
                    let c = rgb(px[(j * w + i) as usize]);
                    (0..3).for_each(|k| sum[k] += c[k]);
                    n += 1.0;
                }
            }
            // Brighter, more colourful, and then half way to white.
            let c = sum.map(|v| v / f32::max(n, 1.0));
            let grey = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
            c.map(|v| ((grey + (v - grey) * 1.25) * 1.25).clamp(0.0, 255.0) * 0.54 + 255.0 * 0.46)
        };
        Self { w: lw, h: lh, px: (0..lw * lh).map(|i| small(i % lw, i / lw)).collect() }
    }

    /// The colour at a place given as a part of the whole, 0 to 1.
    pub fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = ((x * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0), (y * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0));
        let (i, j) = (x as i32, y as i32);
        let p = |i: i32, j: i32| self.px[(j.min(self.h - 1) * self.w + i.min(self.w - 1)) as usize];
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t);
        mix(mix(p(i, j), p(i + 1, j), x.fract()), mix(p(i, j + 1), p(i + 1, j + 1), x.fract()), y.fract())
    }
}

pub struct Page {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Page {
    /// Colours a shape whose middle is at `cx`, `cy`. `ink` gets the pixel of the shape and of the page.
    pub fn put(&mut self, m: &Mask, cx: f32, cy: f32, part: f32, ink: impl Fn(i32, i32, i32, i32) -> [f32; 3]) {
        let (l, t) = ((cx - m.w as f32 / 2.0).round() as i32, (cy - m.h as f32 / 2.0).round() as i32);
        for y in 0..m.h {
            for x in 0..m.w {
                let (px, py, a) = (l + x, t + y, m.at(x, y) * part);
                if a <= 0.0 || px < 0 || py < 0 || px >= self.w || py >= self.h {
                    continue;
                }
                let o = &mut self.px[(py * self.w + px) as usize];
                let (old, new) = (rgb(*o), ink(x, y, px, py));
                let c = [0, 1, 2].map(|k| (old[k] + (new[k] - old[k]) * a).round().clamp(0.0, 255.0) as u32);
                *o = 0xff000000 | c[0] << 16 | c[1] << 8 | c[2];
            }
        }
    }

    /// White text with a faint shadow, so it can be read on any picture.
    pub fn white(&mut self, m: &Mask, cx: f32, cy: f32, part: f32, blur: f32, shade: f32) {
        self.put(&m.soft(blur.round() as i32), cx, cy, shade, |_, _, _, _| [0.0; 3]);
        self.put(m, cx, cy, part, |_, _, _, _| [255.0; 3]);
    }

    /// Somebody's round picture, or the first letter of the name without one. `r` is half its size.
    pub fn face(&mut self, g: &Gfx, me: &Me, cx: f32, cy: f32, r: f32, part: f32) -> Result<()> {
        let disc = Mask::disc(r);
        if let Some(px) = me.face.as_ref().and_then(|p| picture(p, disc.w as u32, disc.h as u32).ok()) {
            self.put(&disc, cx, cy, part, |x, y, _, _| rgb(px[(y * disc.w + x) as usize]));
            return Ok(());
        }
        self.put(&disc, cx, cy, part, |_, y, _, _| {
            let k = y as f32 / disc.h as f32;
            [150.0 - 43.0 * k, 160.0 - 37.0 * k, 178.0 - 31.0 * k]
        });
        let first: String = me.name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
        self.put(&Mask::text(g, &first, r, 600, 0.0)?, cx, cy, part, |_, _, _, _| [255.0; 3]);
        Ok(())
    }
}

/// How far the middle of your picture is above the bottom of the screen.
pub const FACE_Y: f32 = 141.0;

/// Who is signed in.
pub struct Me {
    pub name: String,
    /// The picture, as it is in its file.
    pub face: Option<Vec<u8>>,
}

/// All screens in one go. The first one gets the clock and your name, the others only the wallpaper.
pub struct View {
    pub surf: Surface,
    x: i32,
    y: i32,
    pub main: (i32, i32), // where the first screen starts in our window
    pub page: Page,       // the first screen without anything that changes
    pub light: Light,
    pub s: f32,
}

pub fn whole() -> (i32, i32, i32, i32) {
    let m = |i| unsafe { GetSystemMetrics(i) };
    (m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN))
}

impl View {
    /// `wall` is the wallpaper as it is in its file, or a plain colour. `hint` stands below the name.
    pub fn new(g: &Gfx, hwnd: HWND, me: &Me, wall: std::result::Result<&[u8], u32>, hint: &str) -> Result<Self> {
        let (x, y, w, h) = whole();
        let s = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let surf = Surface::new(g, hwnd, w, h)?;
        let load = |w: i32, h: i32| {
            let p = wall.ok().and_then(|p| picture(p, w as u32, h as u32).ok());
            p.unwrap_or_else(|| vec![wall.err().unwrap_or(0xff20242c); (w * h) as usize])
        };
        let mut first = None;
        for r in crate::screens::all() {
            let (sw, sh) = (r.right - r.left, r.bottom - r.top);
            let px = load(sw, sh);
            surf.canvas().paste(&px, sw, r.left - x, r.top - y);
            if (r.left, r.top) == (0, 0) {
                first = Some(Page { w: sw, h: sh, px }); // the main screen always starts at 0, 0
            }
        }
        let mut page = first.ok_or(E_FAIL)?;
        let light = Light::new(&page.px, page.w, page.h);
        let (cx, bottom) = (page.w as f32 / 2.0, page.h as f32);
        page.face(g, me, cx, bottom - FACE_Y * s, 25.0 * s, 1.0)?;
        page.white(&Mask::text(g, &me.name, 16.0 * s, 650, 12.0 * s)?, cx, bottom - 93.0 * s, 1.0, 5.0 * s, 0.35);
        if !hint.is_empty() {
            page.white(&Mask::text(g, hint, 12.0 * s, 500, 12.0 * s)?, cx, bottom - 64.0 * s, 0.75, 4.0 * s, 0.3);
        }
        Ok(Self { surf, x, y, main: (-x, -y), page, light, s })
    }

    /// Draws what changes: the date, the clock, and the battery and network at the top right.
    pub fn draw(&self, g: &Gfx, date: &str, time: &str, bat: sys::Battery, net: sys::Net) -> Result<()> {
        let s = self.s;
        let mut p = Page { w: self.page.w, h: self.page.h, px: self.page.px.clone() };
        let (cx, w, h) = (p.w as f32 / 2.0, p.w as f32, p.h as f32);
        p.white(&Mask::text(g, date, 28.0 * s, 600, 20.0 * s)?, cx, 0.108 * h, 0.88, 6.0 * s, 0.25);
        let m = Mask::text(g, time, 138.0 * s, 700, 36.0 * s)?;
        let cy = 0.108 * h + 79.0 * s;
        p.put(&m.soft((13.0 * s) as i32), cx, cy, 0.22, |_, _, _, _| [0.0; 3]);
        // The light behind the glass, and a bright rim at the top left and a weaker one at the bottom right.
        let d = s.round().max(1.0) as i32;
        p.put(&m, cx, cy, 1.0, |x, y, px, py| {
            let c = self.light.at(px as f32 / w, py as f32 / h);
            let rim = (m.at(x, y) - m.at(x - d, y - 2 * d)).max(0.0) * 0.75 + (m.at(x, y) - m.at(x + d, y + 2 * d)).max(0.0) * 0.35;
            c.map(|v| v + (255.0 - v) * rim.min(0.9))
        });
        let c = self.surf.canvas();
        c.paste(&p.px, p.w, self.main.0, self.main.1);
        let (sw, sh) = ((170.0 * s).ceil(), (30.0 * s).ceil());
        let status = g.sprite(sw as i32, sh as i32, |rt| {
            let (ink, faint) = (brush(rt, rgba(1.0, 1.0, 1.0, 0.95))?, brush(rt, rgba(1.0, 1.0, 1.0, 0.5))?);
            let of = match net { sys::Net::Wifi => Sign::Wifi, sys::Net::Wired => Sign::Wired, sys::Net::Off => Sign::WifiOff };
            sign(rt, of, rect(sw - 24.0 * s, 0.0, sw, sh), 15.0 * s, if net == sys::Net::Off { &faint } else { &ink })?;
            if bat.present {
                draw_battery(rt, sw - 62.0 * s, sh / 2.0, s, bat, &ink, true)?;
                text(rt, &g.font(13.0 * s, 600)?, &format!("{}%", bat.pct), rect(0.0, 0.0, sw - 69.0 * s, sh), &ink, Align::Right);
            }
            Ok(())
        })?;
        c.put(&status, self.main.0 as f32 + w - sw - 16.0 * s, self.main.1 as f32 + 4.0 * s, sw, sh);
        self.surf.present(self.x, self.y, 255)
    }
}

/// The time without AM or PM, as on a Mac, and in 24 hours when the menu bar shows it like that.
pub fn time_format(bar: &str) -> String {
    let f = bar.replace(['t', 's'], "").trim().trim_end_matches([':', '.']).to_string();
    if f.is_empty() { "h:mm".into() } else { f }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wallpaper_always_fills_the_screen() {
        assert_eq!(fill(1920, 1200, 1920, 1200), (1920, 1200));
        assert_eq!(fill(3840, 2160, 1920, 1200), (2133, 1200)); // wider, so the sides are cut
        assert_eq!(fill(1000, 2000, 1920, 1200), (1920, 3840));
        for (w, h) in [(1, 1), (7, 5000), (5000, 7), (0, 0)] {
            let f = fill(w, h, 1920, 1200);
            assert!(f.0 >= 1920 && f.1 >= 1200, "{w} x {h} gives {f:?}");
        }
    }

    #[test]
    fn pictures_are_read() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let px = picture(include_bytes!("../assets/folds-dark.png"), 96, 60).unwrap();
        assert_eq!(px.len(), 96 * 60);
        assert!(px.iter().all(|p| p >> 24 == 255) && px[0] != px[50 * 96]);
        assert!(picture(b"not a picture", 96, 60).is_err());
    }

    #[test]
    fn the_clock_has_no_am_or_pm() {
        for (bar, want) in [("h:mm tt", "h:mm"), ("HH:mm", "HH:mm"), ("h:mm:ss tt", "h:mm"), ("tt h.mm", "h.mm"), ("", "h:mm")] {
            assert_eq!(time_format(bar), want, "{bar}");
        }
    }

    #[test]
    fn shadows_are_soft_and_shapes_round() {
        let d = Mask::disc(20.0);
        assert_eq!((d.at(20, 20), d.at(0, 0), d.at(-1, 5)), (1.0, 0.0, 0.0));
        let mut m = Mask { w: 41, h: 41, a: vec![0; 41 * 41] };
        (15..26).for_each(|y| (15..26).for_each(|x| m.a[y * 41 + x] = 255));
        let s = m.soft(3);
        assert!(s.at(20, 20) > s.at(26, 20) && s.at(26, 20) > s.at(30, 20) && s.at(40, 40) == 0.0);
        assert!((s.at(20, 12) - s.at(12, 20)).abs() < 0.01); // the same in both directions
    }

    #[test]
    fn the_glass_is_brighter_than_what_is_behind_it() {
        let l = Light::new(&vec![0xff204060; 128 * 64], 128, 64);
        let c = l.at(0.5, 0.5);
        assert!(c[0] > 32.0 && c[1] > 64.0 && c[2] > 96.0 && c[2] > c[0], "{c:?}");
        l.at(0.0, 0.0);
        l.at(1.0, 1.0);
    }
}
