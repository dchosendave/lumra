//! The volume of each app, in the place of Control Center: a line with a slider for everything that Windows has a sound
//! session of. Windows keeps these volumes itself, so they are also there without Lumra, and after a restart.
use crate::{
    apps::Pixels,
    gfx::*,
    procs,
    signs::{Sign, sign},
};
use std::collections::HashMap;
use windows::{
    Win32::{
        Graphics::Direct2D::{Common::*, *},
        Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Media::Audio::*,
        System::Com::*,
    },
    core::*,
};
use windows_numerics::Vector2;

/// One app. A browser can have several sessions, on several loudspeakers: they all get the same volume.
#[derive(Clone, Default)]
pub struct App {
    pub path: String, // empty for the sounds of Windows
    pub name: String,
    pub level: u32, // 0 to 100, and 0 while it is muted
    sessions: Vec<ISimpleAudioVolume>,
}

/// The apps while the list is open.
#[derive(Default)]
pub struct Mixer {
    speakers: Vec<IAudioSessionManager2>,
    names: HashMap<String, String>, // by path. Reading one opens the file of the program
    pub apps: Vec<App>,
    pub first: usize, // the first line, after scrolling
}

impl Mixer {
    pub fn new() -> Self {
        let mut m = Self { speakers: speakers().unwrap_or_default(), ..Default::default() };
        m.look();
        m
    }

    /// Reads all of them again. Says whether anything is different.
    pub fn look(&mut self) -> bool {
        let mut all: Vec<(App, bool)> = vec![];
        for (path, level, playing, session) in self.speakers.iter().flat_map(|s| sessions(s).unwrap_or_default()) {
            match all.iter_mut().find(|a| a.0.path.eq_ignore_ascii_case(&path)) {
                Some((a, was)) => {
                    a.sessions.push(session);
                    if playing && !*was {
                        (a.level, *was) = (level, true); // what can be heard counts
                    }
                }
                None => {
                    let name = if path.is_empty() {
                        "System Sounds".into()
                    } else {
                        self.names.entry(path.clone()).or_insert_with(|| procs::name_of(&path)).clone()
                    };
                    all.push((App { path, name, level, sessions: vec![session] }, playing));
                }
            }
        }
        let new = sorted(all.into_iter().map(|a| a.0).collect());
        let form = |v: &[App]| v.iter().map(|a| (a.path.clone(), a.level)).collect::<Vec<_>>();
        let changed = form(&new) != form(&self.apps);
        self.apps = new;
        changed
    }

    /// Sets the volume of an app, and turns its sound back on if it was muted.
    pub fn set(&mut self, i: usize, level: u32) -> bool {
        let Some(a) = self.apps.get_mut(i).filter(|a| a.level != level) else { return false };
        a.level = level;
        for s in &a.sessions {
            unsafe {
                let _ = s.SetMasterVolume(level.min(100) as f32 / 100.0, std::ptr::null());
                if level > 0 && s.GetMute().is_ok_and(|m| m.as_bool()) {
                    let _ = s.SetMute(false, std::ptr::null());
                }
            }
        }
        true
    }

    pub fn view(&self) -> View<'_> {
        View { apps: &self.apps, first: self.first }
    }
}

/// By name, so that a line stays where it is while an app starts or stops playing. Windows comes last.
fn sorted(mut v: Vec<App>) -> Vec<App> {
    v.sort_by_key(|a| (a.path.is_empty(), a.name.to_lowercase(), a.path.to_lowercase()));
    v
}

/// Everything that can play sound now. An app can use another one than the usual.
fn speakers() -> Result<Vec<IAudioSessionManager2>> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let v = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        Ok((0..v.GetCount()?).filter_map(|i| v.Item(i).ok()?.Activate(CLSCTX_ALL, None).ok()).collect())
    }
}

/// The program, its volume, whether it plays now, and the way to change it.
fn sessions(s: &IAudioSessionManager2) -> Result<Vec<(String, u32, bool, ISimpleAudioVolume)>> {
    unsafe {
        let all = s.GetSessionEnumerator()?;
        let one = |i| -> Option<_> {
            let c: IAudioSessionControl2 = all.GetSession(i).ok()?.cast().ok()?;
            let state = c.GetState().ok()?;
            if state == AudioSessionStateExpired {
                return None;
            }
            let path = if c.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK { String::new() } else { procs::path_of_pid(c.GetProcessId().ok()?)? };
            let v: ISimpleAudioVolume = c.cast().ok()?;
            let level = if v.GetMute().ok()?.as_bool() { 0 } else { (v.GetMasterVolume().ok()? * 100.0).round() as u32 };
            Some((path, level, state == AudioSessionStateActive, v))
        };
        Ok((0..all.GetCount()?).filter_map(one).collect())
    }
}

/// The places in the list that can be clicked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Back,
    App(usize),
    Settings,
}

pub struct View<'a> {
    apps: &'a [App],
    first: usize,
}

const TOP: f32 = 46.0;
const ROW: f32 = 54.0;
const MOST: usize = 6;
const END: f32 = 46.0;
const ICON: f32 = 28.0;

/// The ends of the slider in a line.
pub fn track(r: &D2D_RECT_F) -> (f32, f32) {
    (r.left + 48.0, r.right - 12.0)
}

impl View<'_> {
    /// How far the list can be scrolled, in lines.
    pub fn end(&self) -> usize {
        self.apps.len().saturating_sub(MOST)
    }
    /// What can be clicked, and the height of the list.
    pub fn layout(&self, w: f32) -> (Vec<(Spot, D2D_RECT_F)>, f32) {
        let mut v = vec![(Spot::Back, rect(6.0, 6.0, w - 6.0, TOP - 4.0))];
        let mut y = TOP;
        for i in (0..self.apps.len()).skip(self.first.min(self.end())).take(MOST) {
            v.push((Spot::App(i), rect(6.0, y, w - 6.0, y + ROW)));
            y += ROW;
        }
        if self.apps.is_empty() {
            y += 36.0;
        }
        v.push((Spot::Settings, rect(6.0, y + 9.0, w - 6.0, y + END - 6.0)));
        (v, y + END)
    }

    /// Draws the list on its glass. `s` is the scale of the screen.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, rt: &ID2D1RenderTarget, g: &Gfx, w: f32, s: f32, light: bool, icons: &HashMap<String, Option<Pixels>>, hover: Option<Spot>, focus: Option<Spot>) -> Result<()> {
        let big = |r: D2D_RECT_F| rect(r.left * s, r.top * s, r.right * s, r.bottom * s);
        let round = |r: D2D_RECT_F, k: f32| D2D1_ROUNDED_RECT { rect: big(r), radiusX: k * s, radiusY: k * s };
        let of = |a| crate::app::App::ink_on(light, a);
        let (ink, soft, off, warm) = (brush(rt, of(1.0))?, brush(rt, of(0.70))?, brush(rt, of(0.15))?, brush(rt, of(0.09))?);
        let (white, accent) = (brush(rt, rgba(1.0, 1.0, 1.0, 1.0))?, brush(rt, rgba(0.0, 0.48, 1.0, 1.0))?);
        let (title, name, small) = (g.font_cut(14.0 * s, 600)?, g.font_cut(13.0 * s, 500)?, g.font_cut(11.5 * s, 500)?);
        let (spots, _) = self.layout(w);
        unsafe {
            for (p, r) in &spots {
                let y = (r.top + r.bottom) / 2.0;
                if hover == Some(*p) && !matches!(p, Spot::App(_)) {
                    rt.FillRoundedRectangle(&round(*r, 10.0), &warm);
                }
                match p {
                    Spot::Back => {
                        let line = |a: (f32, f32), b: (f32, f32)| rt.DrawLine(Vector2 { X: a.0 * s, Y: a.1 * s }, Vector2 { X: b.0 * s, Y: b.1 * s }, &ink, 1.8 * s, None);
                        line((22.0, y - 5.0), (17.0, y + 0.3));
                        line((22.0, y + 5.0), (17.0, y - 0.3));
                        text(rt, &title, "Sound", big(rect(33.0, y - 11.0, w - 20.0, y + 11.0)), &ink, Align::Left);
                    }
                    Spot::Settings => {
                        rt.FillRectangle(&big(rect(17.0, r.top - 5.0, w - 17.0, r.top - 4.0)), &off);
                        text(rt, &name, "Sound Settings...", big(rect(17.0, r.top, r.right - 10.0, r.bottom)), &ink, Align::Left);
                    }
                    Spot::App(i) => {
                        let a = &self.apps[*i];
                        let box_ = big(rect(r.left + 8.0, y - ICON / 2.0, r.left + 8.0 + ICON, y + ICON / 2.0));
                        match icons.get(&a.path) {
                            _ if a.path.is_empty() => {
                                rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: (box_.left + box_.right) / 2.0, Y: y * s }, radiusX: 13.0 * s, radiusY: 13.0 * s }, &off);
                                sign(rt, Sign::Sound(2), box_, 15.0 * s, &ink)?;
                            }
                            Some(Some(p)) => {
                                let format = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0 };
                                let b = rt.CreateBitmap(D2D_SIZE_U { width: p.size, height: p.size }, Some(p.data.as_ptr().cast()), p.size * 4, &format)?;
                                rt.DrawBitmap(&b, Some(&box_), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                            }
                            _ => {}
                        }
                        let (l, e) = track(r);
                        text(rt, &name, &a.name, big(rect(l, r.top + 6.0, e - 42.0, r.top + 26.0)), &ink, Align::Left);
                        text(rt, &small, &format!("{}%", a.level), big(rect(e - 42.0, r.top + 6.0, e, r.top + 26.0)), &soft, Align::Right);
                        let y = r.bottom - 17.0;
                        rt.FillRoundedRectangle(&round(rect(l, y - 2.4, e, y + 2.4), 2.4), &off);
                        if a.level > 0 {
                            rt.FillRoundedRectangle(&round(rect(l, y - 2.4, l + ((e - l) * a.level as f32 / 100.0).max(4.8), y + 2.4), 2.4), if light { &accent } else { &white });
                        }
                        if hover == Some(*p) {
                            knob(rt, l, e, y, a.level, s)?;
                        }
                    }
                }
                if focus == Some(*p) {
                    rt.DrawRoundedRectangle(&round(rect(r.left + 1.0, r.top + 1.0, r.right - 1.0, r.bottom - 1.0), 9.0), &accent, 2.0 * s, None);
                }
            }
            if self.apps.is_empty() {
                text(rt, &name, "No app has played sound yet", big(rect(12.0, TOP, w - 12.0, TOP + 36.0)), &soft, Align::Center);
            }
        }
        Ok(())
    }
}

pub const KNOB: f32 = 22.0;

/// The knob of a slider between `l` and `r`.
pub fn knob(rt: &ID2D1RenderTarget, l: f32, r: f32, y: f32, level: u32, s: f32) -> Result<()> {
    let x = l + KNOB / 2.0 + (r - l - KNOB) * level as f32 / 100.0;
    let at = |o: f32, d: f32| D2D1_ROUNDED_RECT { rect: rect((x - KNOB / 2.0 - o) * s, (y - 7.0 - o + d) * s, (x + KNOB / 2.0 + o) * s, (y + 7.0 + o + d) * s), radiusX: (7.0 + o) * s, radiusY: (7.0 + o) * s };
    unsafe {
        rt.FillRoundedRectangle(&at(1.0, 1.0), &brush(rt, rgba(0.0, 0.0, 0.0, 0.12))?);
        rt.FillRoundedRectangle(&at(0.4, 0.4), &brush(rt, rgba(0.0, 0.0, 0.0, 0.18))?);
        rt.FillRoundedRectangle(&at(0.0, 0.0), &brush(rt, rgba(1.0, 1.0, 1.0, 1.0))?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 292.0;
    fn some(n: usize) -> Vec<App> {
        let mut v = vec![App { name: "System Sounds".into(), level: 100, ..Default::default() }];
        v.extend((1..n).rev().map(|i| App { path: format!("C:\\{i}.exe"), name: format!("App {i} with quite a long name for its line"), level: (i * 17 % 101) as u32, ..Default::default() }));
        sorted(v)
    }

    #[test]
    fn by_name_and_windows_last() {
        assert_eq!(some(4).iter().map(|a| a.path.as_str()).collect::<Vec<_>>(), ["C:\\1.exe", "C:\\2.exe", "C:\\3.exe", ""]);
    }

    #[test]
    fn lines_stay_inside_and_every_app_can_be_reached() {
        for n in 1..12 {
            let apps = some(n);
            let mut seen = std::collections::HashSet::new();
            for first in 0..=(View { apps: &apps, first: 0 }).end() + 1 {
                let (v, h) = View { apps: &apps, first }.layout(W);
                for (i, (p, r)) in v.iter().enumerate() {
                    assert!(r.left >= 0.0 && r.right <= W && r.bottom <= h && track(r).0 < track(r).1);
                    assert!(v[i + 1..].iter().all(|(_, o)| r.bottom <= o.top || o.bottom <= r.top));
                    if let Spot::App(i) = p {
                        seen.insert(*i);
                    }
                }
            }
            assert_eq!(seen.len(), n);
        }
    }

    /// With LUMRA_MIXER set, a picture of the list is written there (PPM): light and dark, with lines and without.
    #[test]
    fn it_can_be_drawn() {
        let g = Gfx::new().unwrap();
        g.use_font("Inter");
        let (apps, s) = (some(4), 1.5);
        let (w, h) = ((W * s) as i32 + 20, 460);
        let icon = Pixels { size: 2, data: [200, 120, 40, 255].repeat(4) };
        let icons = HashMap::from([("C:\\1.exe".to_string(), Some(icon)), ("C:\\2.exe".to_string(), None)]);
        let pic = g
            .sprite(w * 3, h, |rt| unsafe {
                for (i, (light, apps, hover)) in [(true, &apps[..], Spot::App(1)), (false, &apps[..], Spot::Back), (false, &[], Spot::Settings)].into_iter().enumerate() {
                    let v = View { apps, first: 0 };
                    rt.SetTransform(&windows_numerics::Matrix3x2::translation((i as i32 * w) as f32, 0.0));
                    rt.FillRectangle(&rect(0.0, 0.0, w as f32, h as f32), &brush(rt, if light { rgba(0.90, 0.91, 0.94, 1.0) } else { rgba(0.12, 0.13, 0.17, 1.0) })?);
                    v.draw(rt, &g, W, s, light, &icons, Some(hover), None)?;
                }
                Ok(())
            })
            .unwrap();
        if let Some(f) = std::env::var_os("LUMRA_MIXER") {
            let mut b = format!("P6 {} {} 255\n", w * 3, h).into_bytes();
            b.extend(pic.pixels().iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(f, b).unwrap();
        }
    }

    /// What Windows says on this PC, and how long it takes: cargo test the_apps_of_this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn the_apps_of_this_pc() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let t = std::time::Instant::now();
        let mut m = Mixer::new();
        let first = t.elapsed();
        let t = std::time::Instant::now();
        let changed = m.look();
        println!("{} loudspeakers, opened in {first:?}, looked again in {:?}, changed {changed}", m.speakers.len(), t.elapsed());
        m.apps.iter().for_each(|a| println!("{} {}% {} sessions", a.name, a.level, a.sessions.len()));
    }
}
