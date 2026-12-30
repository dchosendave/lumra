//! What an app offers itself when its icon is right-clicked, such as "New private window" or the last folders.
//!
//! Apps give this list to Windows (ICustomDestinationList), and Windows keeps it in a file for each app. There is no
//! documented call that reads it back, so the file is read here. Its name is a checksum of the app's id, so only that one is
//! opened, and only when the menu opens. Nothing is ever written, and whatever looks unfamiliar ends the list.
use crate::{
    files::known,
    win::wide,
};
use std::path::PathBuf;
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Storage::EnhancedStorage::{PKEY_AppUserModel_IsDestListSeparator, PKEY_Link_Arguments, PKEY_Title},
        System::Com::{StructuredStorage::PropVariantToBoolean, *},
        UI::{
            Shell::{PropertiesSystem::IPropertyStore, *},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::*,
};

/// How many of a group are shown, and of all of them together.
const EACH: usize = 6;
const MOST: usize = 12;
const LARGE: u64 = 2 << 20; // no list of an app is that long

#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub name: String,
    exe: String,
    args: String,
    dir: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String, // empty for what the app can do
    pub all: Vec<Jump>,
}

impl Jump {
    pub fn run(&self) {
        let [exe, args, dir] = [&self.exe, &self.args, &self.dir].map(|s| wide(s));
        let dir = if self.dir.is_empty() { PCWSTR::null() } else { PCWSTR(dir.as_ptr()) };
        unsafe { ShellExecuteW(None, w!("open"), PCWSTR(exe.as_ptr()), PCWSTR(args.as_ptr()), dir, SW_SHOWNORMAL) };
    }
}

/// The checksum (CRC-64) of an app's id that Windows names the file after.
fn stamp(id: &str) -> u64 {
    id.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).fold(u64::MAX, |sum, b| {
        (0..8).fold(sum ^ b as u64, |c, _| if c & 1 != 0 { c >> 1 ^ 0x92C6_4265_D321_39A4 } else { c >> 1 })
    })
}

fn file(id: &str) -> Option<PathBuf> {
    Some(known(&FOLDERID_Recent)?.join("CustomDestinations").join(format!("{:x}.customDestinations-ms", stamp(id))))
}

/// The list of the first of these ids that has one. What the app can do comes first.
pub fn of<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<Group> {
    let read = |id: &str| {
        let f = file(id)?;
        if std::fs::metadata(&f).ok()?.len() > LARGE {
            return None;
        }
        Some(parse(&std::fs::read(f).ok()?)).filter(|g| !g.is_empty())
    };
    ids.into_iter().find_map(read).map(few).unwrap_or_default()
}

fn few(mut all: Vec<Group>) -> Vec<Group> {
    all.sort_by_key(|g| !g.name.is_empty());
    let mut room = MOST;
    for g in &mut all {
        g.all.truncate(EACH.min(room));
        room -= g.all.len();
    }
    all.retain(|g| !g.all.is_empty());
    all
}

struct Bytes(IStream);

impl Bytes {
    fn take(&self, b: &mut [u8]) -> Option<()> {
        let mut n = 0;
        unsafe { self.0.Read(b.as_mut_ptr().cast(), b.len() as u32, Some(&mut n)) }.ok().ok()?;
        (n as usize == b.len()).then_some(())
    }
    fn number(&self) -> Option<u32> {
        let mut b = [0; 4];
        self.take(&mut b)?;
        Some(u32::from_le_bytes(b))
    }
    fn text(&self) -> Option<String> {
        let mut n = [0; 2];
        self.take(&mut n)?;
        let mut b = vec![0; u16::from_le_bytes(n) as usize * 2];
        self.take(&mut b)?;
        Some(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()))
    }
    /// One entry. The outer None: it cannot be read, and neither can what follows. The inner one: nothing to show.
    fn link(&self) -> Option<Option<Jump>> {
        let mut id = [0; 16];
        self.take(&mut id)?;
        // Only links. The file must not decide which other program parts are loaded.
        if id != ShellLink.to_u128().to_le_bytes_mixed() {
            return None;
        }
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
        unsafe { link.cast::<IPersistStream>().ok()?.Load(&self.0) }.ok()?;
        Some(jump(&link))
    }
}

trait Mixed {
    fn to_le_bytes_mixed(self) -> [u8; 16];
}

impl Mixed for u128 {
    /// An id as it lies in a file: its first three numbers are turned round.
    fn to_le_bytes_mixed(self) -> [u8; 16] {
        let mut b = self.to_be_bytes();
        b[..4].reverse();
        b[4..6].reverse();
        b[6..8].reverse();
        b
    }
}

fn jump(link: &IShellLinkW) -> Option<Jump> {
    let mut b = [0u16; 2048];
    let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
    unsafe {
        let store: IPropertyStore = link.cast().ok()?;
        let value = |k: &PROPERTYKEY| store.GetValue(k).ok();
        if value(&PKEY_AppUserModel_IsDestListSeparator).is_some_and(|v| PropVariantToBoolean(&v).is_ok_and(|b| b.as_bool())) {
            return None;
        }
        link.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
        let exe = text(&b);
        b[0] = 0;
        let args = link.GetArguments(&mut b).map(|_| text(&b)).unwrap_or_default();
        // Spotify notes what to play only here.
        let args = if args.is_empty() { value(&PKEY_Link_Arguments).map(|v| v.to_string()).unwrap_or_default() } else { args };
        b[0] = 0;
        let dir = link.GetWorkingDirectory(&mut b).map(|_| text(&b)).unwrap_or_default();
        let mut name = value(&PKEY_Title).map(|v| v.to_string()).unwrap_or_default();
        if name.starts_with('@') {
            b[0] = 0;
            name = SHLoadIndirectString(PCWSTR(wide(&name).as_ptr()), &mut b, None).map(|_| text(&b)).unwrap_or_default();
        }
        let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if exe.is_empty() || name.is_empty() {
            return None;
        }
        let short = if name.chars().count() > 46 { name.chars().take(45).chain(['…']).collect() } else { name };
        Some(Jump { name: short, exe, args, dir })
    }
}

/// The file: a version, the number of groups and a zero, and then the groups. Each has its kind in front (0 with a name, 1 one
/// that Windows fills, 2 what the app can do) and the same number at its end.
fn parse(file: &[u8]) -> Vec<Group> {
    let mut all = vec![];
    let Some(b) = (unsafe { SHCreateMemStream(Some(file)) }).map(Bytes) else { return all };
    let (Some(2), Some(n), Some(_)) = (b.number(), b.number(), b.number()) else { return all };
    for _ in 0..n.min(50) {
        let mut g = Group::default();
        let ok = (|| {
            let kind = b.number()?;
            if kind == 1 {
                b.number()?;
            } else if kind == 0 || kind == 2 {
                if kind == 0 {
                    g.name = b.text()?;
                    if g.name.starts_with('@') {
                        g.name = "Recent".into();
                    }
                }
                for _ in 0..b.number()? {
                    g.all.extend(b.link()?);
                }
            } else {
                return None;
            }
            (b.number()? == 0xBABF_FBAB).then_some(())
        })();
        if !g.all.is_empty() {
            all.push(g);
        }
        if ok.is_none() {
            break;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_as_windows_does() {
        assert_eq!(stamp("Microsoft.Windows.Explorer"), 0xf01b4d95cf55d32a);
        assert_eq!(stamp("microsoft.visualstudiocode"), 0x1ced32d74a95c7bc, "large or small letters");
    }

    /// A link as an app hands it in.
    fn link(name: &str, exe: &str, args: &str) -> Vec<u8> {
        unsafe {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            l.SetPath(PCWSTR(wide(exe).as_ptr())).unwrap();
            l.SetArguments(PCWSTR(wide(args).as_ptr())).unwrap();
            let s: IPropertyStore = l.cast().unwrap();
            s.SetValue(&PKEY_Title, &StructuredStorage::PROPVARIANT::from(name)).unwrap();
            if args.is_empty() {
                s.SetValue(&PKEY_Link_Arguments, &StructuredStorage::PROPVARIANT::from("--there")).unwrap();
            }
            s.Commit().unwrap();
            let to = SHCreateMemStream(None).unwrap();
            l.cast::<IPersistStream>().unwrap().Save(&to, true).unwrap();
            let (mut n, mut b) = (0, vec![0; 1 << 16]);
            to.Seek(0, STREAM_SEEK_SET, None).unwrap();
            to.Read(b.as_mut_ptr().cast(), b.len() as u32, Some(&mut n)).unwrap();
            b.truncate(n as usize);
            [ShellLink.to_u128().to_le_bytes_mixed().to_vec(), b].concat()
        }
    }

    #[test]
    fn reads_what_apps_offer_and_stops_at_nonsense() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let n = |n: u32| n.to_le_bytes().to_vec();
        let end = n(0xBABF_FBAB);
        let exe = std::env::current_exe().unwrap().to_string_lossy().to_string();
        let title: Vec<u8> = [6u16].into_iter().chain("Folder".encode_utf16()).flat_map(u16::to_le_bytes).collect();
        let named = [n(0), title, n(2), link("one", &exe, "--a \"b c\""), link("two", &exe, ""), end.clone()].concat();
        let tasks = [n(2), n(1), link("New private window", &exe, "--private"), end.clone()].concat();
        let file = [n(2), n(3), n(0), named, n(1), n(2), end, tasks].concat();
        let all = parse(&file);
        assert_eq!(all.iter().map(|g| (g.name.as_str(), g.all.len())).collect::<Vec<_>>(), [("Folder", 2), ("", 1)]);
        assert_eq!((all[0].all[0].name.as_str(), all[0].all[0].args.as_str()), ("one", "--a \"b c\""));
        assert_eq!(all[0].all[1].args, "--there");
        assert!(all[0].all[0].exe.eq_ignore_ascii_case(&exe));
        let sorted = few(all);
        assert_eq!(sorted[0].all[0].name, "New private window", "what it can do comes first");
        // Cut off anywhere, it neither hangs nor crashes.
        (0..file.len()).step_by(7).for_each(|i| drop(parse(&file[..i])));
        assert!(parse(&[n(2), n(1), n(0), n(2), n(1), vec![9; 400]].concat()).is_empty(), "not a link");
        assert!(parse(&[n(7), n(1), n(0)].concat()).is_empty(), "another version");
    }

    #[test]
    fn a_long_list_is_cut() {
        let j = |i: usize| Jump { name: i.to_string(), exe: "a".into(), args: String::new(), dir: String::new() };
        let g = |name: &str, n: usize| Group { name: name.into(), all: (0..n).map(j).collect() };
        let all = few(vec![g("a", 9), g("b", 9), g("", 3)]);
        assert_eq!(all.iter().map(|g| (g.name.as_str(), g.all.len())).collect::<Vec<_>>(), [("", 3), ("a", 6), ("b", 3)]);
    }

    /// Shows how many entries the apps in the dock of this PC have, without their names.
    #[test]
    #[ignore = "looks at the lists of this PC"]
    fn look() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for id in std::env::var("LOOK").unwrap().split('|') {
            let t = std::time::Instant::now();
            let all = of([id]);
            println!("without arguments: {} {id}: {:?} in {:?}", all.iter().flat_map(|g| &g.all).filter(|j| j.args.is_empty()).count(), all.iter().map(|g| (if g.name.is_empty() { g.all.iter().map(|j| j.name.clone()).collect() } else { vec![g.name.clone()] }, g.all.len())).collect::<Vec<_>>(), t.elapsed());
        }
    }
}
