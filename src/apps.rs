//! Installed apps, open windows and icons, all read through documented Windows calls.
use crate::{own, win::wide};
use std::{collections::{HashMap, HashSet}, ffi::c_void};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        Storage::{EnhancedStorage::*, Packaging::Appx::GetApplicationUserModelId},
        System::{Com::*, Threading::*},
        UI::{
            Shell::{PropertiesSystem::*, *},
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub id: String,     // what Windows calls the app (AppUserModelID)
    pub target: String, // program path in lower case, empty for Store apps
}

#[derive(Default)]
pub struct Catalog {
    pub list: Vec<Entry>,
    by_id: HashMap<String, usize>,
    by_exe: HashMap<String, usize>,
    with_words: HashSet<String>, // ids of shortcuts that start a program with arguments, such as one that opens a folder
}

const EXPLORER: &str = "Microsoft.Windows.Explorer";

unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

impl Catalog {
    /// Reads the same list the Start menu shows. Slow (disk), so call it from a worker thread.
    pub fn read() -> Result<Self> {
        let mut c = Self::default();
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut one = [None];
                let mut n = 0;
                if items.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(it) = one[0].take() else { break };
                let (Ok(name), Ok(id)) = (it.GetDisplayName(SIGDN_NORMALDISPLAY), it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)) else {
                    continue;
                };
                let (name, id) = (take(name), take(id));
                let target = it
                    .cast::<IShellItem2>()
                    .and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath))
                    .map(|p| take(p).to_lowercase())
                    .unwrap_or_default();
                let words = it.cast::<IShellItem2>().and_then(|i| i.GetString(&PKEY_Link_Arguments)).map(|p| take(p)).unwrap_or_default();
                if !words.trim().is_empty() {
                    c.with_words.insert(id.clone());
                }
                c.add(Entry { name, id, target });
            }
        }
        let me = me().unwrap_or_default();
        for o in own::ALL {
            c.add(Entry { name: o.name.into(), id: o.id.into(), target: me.clone() });
        }
        c.list.sort_by_key(|e| e.name.to_lowercase());
        c.index();
        Ok(c)
    }

    fn add(&mut self, e: Entry) {
        self.list.push(e);
    }

    fn index(&mut self) {
        for (i, e) in self.list.iter().enumerate() {
            self.by_id.entry(e.id.to_lowercase()).or_insert(i);
        }
        // A program is named after the shortcut that only starts it. One with arguments may be about something else.
        for words in [false, true] {
            for (i, e) in self.list.iter().enumerate() {
                if e.target.ends_with(".exe") && own::by_id(&e.id).is_none() && self.with_words.contains(&e.id) == words {
                    self.by_exe.entry(e.target.clone()).or_insert(i);
                }
            }
        }
    }

    /// The app of a program file. File Explorer's own entry does not name its file, but shortcuts to folders do.
    fn of_exe(&self, exe: &str) -> Option<&Entry> {
        let exe = exe.to_lowercase();
        let explorer = exe.ends_with("\\windows\\explorer.exe").then(|| self.by_id(EXPLORER)).flatten();
        explorer.or_else(|| self.by_exe.get(&exe).map(|&i| &self.list[i])).or_else(|| {
            let i = self.by_exe.iter().filter(|(app, _)| helps(&exe, app)).max_by_key(|(app, _)| app.len())?.1;
            Some(&self.list[*i])
        })
    }

    pub fn by_id(&self, id: &str) -> Option<&Entry> {
        self.by_id.get(&id.to_lowercase()).map(|&i| &self.list[i])
    }

    /// Finds the app a window belongs to. Apps that are not in the Start menu are named after their file.
    pub fn of_window(&self, h: HWND) -> Option<Entry> {
        let (id, exe) = identity(h);
        if let Some(e) = id.as_deref().and_then(|i| self.by_id(i)) {
            return Some(e.clone());
        }
        let exe = exe?;
        if me().is_some_and(|m| m == exe.to_lowercase()) {
            return self.by_id(own::of(h)?.id).cloned(); // only these windows of ours count as apps
        }
        if let Some(e) = self.of_exe(&exe) {
            return Some(e.clone());
        }
        let stem = std::path::Path::new(&exe).file_stem()?.to_string_lossy().to_string();
        Some(Entry { name: stem, id: exe.clone(), target: exe.to_lowercase() })
    }
}

/// Whether this program shows the windows of that app, as steamwebhelper.exe does for Steam: it lies in the folder of the app
/// or below, and is called after it and a helper. The folder alone says too little, since games lie in the one of Steam.
/// Both paths are in lower case.
fn helps(exe: &str, app: &str) -> bool {
    let (Some((dir, app)), Some((_, file))) = (app.rsplit_once('\\'), exe.rsplit_once('\\')) else { return false };
    let inside = exe.strip_prefix(dir).is_some_and(|r| r.starts_with('\\'));
    inside && file.strip_prefix(app.trim_end_matches(".exe")).is_some_and(|r| r.contains("helper"))
}

/// The path of this program, in lower case.
fn me() -> Option<String> {
    std::env::current_exe().ok().map(|p| p.to_string_lossy().to_lowercase())
}

/// The id a window gives itself, when it has one.
pub fn id_of(h: HWND) -> Option<String> {
    identity(h).0
}

fn identity(h: HWND) -> (Option<String>, Option<String>) {
    unsafe {
        let mut id = SHGetPropertyStoreForWindow::<IPropertyStore>(h)
            .and_then(|s| s.GetValue(&PKEY_AppUserModel_ID))
            .ok()
            .map(|v| v.to_string())
            .filter(|s| !s.is_empty());
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (id, None);
        };
        if id.is_none() {
            let mut b = [0u16; 256];
            let mut n = b.len() as u32;
            if GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr()))).is_ok() && n > 1 {
                id = Some(String::from_utf16_lossy(&b[..n as usize - 1]));
            }
        }
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n)
            .is_ok()
            .then(|| String::from_utf16_lossy(&b[..n as usize]));
        let _ = CloseHandle(p);
        (id, exe)
    }
}

/// True for windows that Alt+Tab would show.
pub fn is_app_window(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) {
            return false;
        }
        if !ex.contains(WS_EX_APPWINDOW) && GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        cloaked == 0 && pid != GetCurrentProcessId()
    }
}

pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        if is_app_window(h) {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)) };
    v
}

/// Whether files can be handed to this app: only to a program with a file of its own, which gets them as Windows' taskbar
/// would do it. What stands in for another program, such as an updater, could not pass them on.
pub fn takes(e: &Entry) -> bool {
    let file = e.target.rsplit('\\').next().unwrap_or_default();
    let not = ["explorer.exe", "update.exe", "rundll32.exe", "msiexec.exe", "mmc.exe", "control.exe", "cmd.exe"];
    match own::by_id(&e.id) {
        Some(o) => o.id == own::PREVIEW.id,
        None => file.ends_with(".exe") && !file.ends_with("_proxy.exe") && !not.contains(&file),
    }
}

/// Opens files with this app.
pub fn open_with(e: &Entry, files: &[std::path::PathBuf]) {
    if crate::deeds::only_told(&format!("Open {files:?} with {}", e.name)) {
        return;
    }
    if own::by_id(&e.id).is_some() {
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        if let Ok(me) = std::env::current_exe() {
            for f in files.iter().take(10) {
                let _ = std::process::Command::new(&me).arg(own::PREVIEW.word).arg(f).spawn();
            }
        }
        return;
    }
    // A name can hold no quotation mark, and one of a file does not end with a backslash.
    let args: Vec<String> = files.iter().take(100).map(|f| format!("\"{}\"", f.display())).collect();
    run(&e.target, &args.join(" "));
}

pub fn activate(h: HWND) {
    // The settings window and its short-lived helpers have no dock, and no shared state yet.
    if crate::app::ready() && crate::app::app().genie.get().is_some_and(|g| g.come(h)) {
        return;
    }
    activate_now(h)
}

/// The same without the way out of the dock, for Alt+Tab.
pub fn activate_now(h: HWND) {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

pub fn minimise(h: HWND) {
    if own::of(h).is_some() {
        let _ = unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) };
    } else {
        minimise_now(h)
    }
}

pub fn minimise_now(h: HWND) {
    if !crate::app::app().genie.get().is_some_and(|g| g.send(h)) {
        let _ = unsafe { ShowWindowAsync(h, SW_MINIMIZE) };
    }
}

/// Opens an app by its id, or a file, folder, settings page or web address.
pub fn open(what: &str) {
    if let Some(o) = own::by_id(what) {
        return o.open(0);
    }
    if crate::stack::standard() && what.contains('\\') && std::path::Path::new(what).is_dir() {
        return crate::stack::browse(what.as_ref());
    }
    let path = if what.contains('!') || (!what.contains(':') && !what.contains('\\')) || what.starts_with('{') {
        format!("shell:AppsFolder\\{what}")
    } else {
        what.to_string()
    };
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wide(&path).as_ptr()), None, None, SW_SHOWNORMAL);
    }
    if let Some(d) = crate::app::ready().then(|| crate::app::app().dock.get()).flatten() {
        d.launching(what);
    }
}

/// Square icon pixels, premultiplied BGRA.
#[derive(Clone)]
pub struct Pixels {
    pub size: u32,
    pub data: Vec<u8>,
}

pub fn icon(id: &str, px: i32) -> Option<Pixels> {
    unsafe {
        let direct = id.contains(":\\") || id.starts_with("shell:") || id.starts_with("::");
        let path = if direct { id.to_string() } else { format!("shell:AppsFolder\\{id}") };
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide(&path).as_ptr()), None).ok()?;
        let bmp = f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let r = pixels(bmp);
        let _ = DeleteObject(bmp.into());
        r
    }
}

unsafe fn pixels(bmp: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as *mut _)) == 0 || b.bmWidth != b.bmHeight {
            return None;
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: b.bmWidth,
                biHeight: -b.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; (b.bmWidth * b.bmHeight * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let ok = GetDIBits(dc, bmp, 0, b.bmHeight as u32, Some(data.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if ok == 0 {
            return None;
        }
        if data.chunks_exact(4).all(|p| p[3] == 0) {
            data.chunks_exact_mut(4).for_each(|p| p[3] = 255); // icon without transparency
        } else {
            for p in data.chunks_exact_mut(4) {
                let a = p[3];
                p[..3].iter_mut().for_each(|c| *c = (*c).min(a)); // keep it valid for blending
            }
        }
        Some(Pixels { size: b.bmWidth as u32, data })
    }
}

/// Starts a program by file name, with optional arguments.
pub fn run(exe: &str, args: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wide(exe).as_ptr()), PCWSTR(wide(args).as_ptr()), None, SW_SHOWNORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_to_a_folder_is_not_the_program() {
        let mut c = Catalog::default();
        for (name, id, target, words) in [
            ("Developer Prompt", "dev", "c:\\windows\\system32\\cmd.exe", true),
            ("Command Prompt", "cmd", "c:\\windows\\system32\\cmd.exe", false),
            ("Only Arguments", "only", "c:\\a\\update.exe", true),
            ("Windows Software Development Kit", "sdk", "c:\\windows\\explorer.exe", true),
            ("File Explorer", EXPLORER, "::{52205fd8-5dfb-447d-801a-d0b52f2e83e1}", false),
        ] {
            c.add(Entry { name: name.into(), id: id.into(), target: target.into() });
            if words {
                c.with_words.insert(id.into());
            }
        }
        c.index();
        let of = |exe: &str| c.of_exe(exe).map(|e| e.id.as_str());
        assert_eq!(of("C:\\WINDOWS\\explorer.exe"), Some(EXPLORER));
        assert_eq!(of("C:\\Windows\\System32\\cmd.exe"), Some("cmd"));
        assert_eq!(of("C:\\a\\Update.exe"), Some("only"), "better than the name of the file");
        assert_eq!(of("C:\\b.exe"), None);
    }

    #[test]
    fn a_helper_belongs_to_its_app_and_a_game_does_not() {
        let mut c = Catalog::default();
        c.add(Entry { name: "Steam".into(), id: "steam".into(), target: "c:\\program files (x86)\\steam\\steam.exe".into() });
        c.index();
        let of = |exe: &str| c.of_exe(&format!("C:\\Program Files (x86)\\{exe}")).map(|e| e.id.as_str());
        assert_eq!(of("Steam\\Steam.exe"), Some("steam"));
        assert_eq!(of("Steam\\bin\\cef\\cef.win64\\steamwebhelper.exe"), Some("steam"));
        assert_eq!(of("Steam\\steamapps\\common\\Overcooked\\Overcooked.exe"), None);
        assert_eq!(of("Steam\\steamapps\\common\\Game\\helper.exe"), None);
        assert_eq!(of("Steam Tools\\steamhelper.exe"), None, "another folder that begins the same");
    }

    #[test]
    fn who_takes_files() {
        let e = |id: &str, target: &str| Entry { name: String::new(), id: id.into(), target: target.into() };
        assert!(takes(&e("Microsoft.VisualStudioCode", "c:\\x\\code.exe")) && takes(&e(own::PREVIEW.id, "c:\\x\\lumra.exe")));
        for (id, target) in [("store!app", ""), ("web", "c:\\x\\chrome_proxy.exe"), ("chat", "c:\\x\\update.exe"), ("manual", "c:\\x\\a.pdf"), ("e", "c:\\windows\\explorer.exe"), (own::SETTINGS.id, "c:\\x\\lumra.exe")] {
            assert!(!takes(&e(id, target)), "{id}");
        }
    }
}
