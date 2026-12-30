//! Folders that other programs open, in our Files. Windows looks up what opens a folder in the registry, and there the part
//! of the user goes first: "open" and "explore" for folders and drives become Files, and the usual one of them is "open",
//! which is also what "Show in folder" of a browser asks for. Everything else that Windows knows about folders stays, and so
//! do places that are no folders, such as the Control Panel. A program that starts explorer.exe itself still gets File
//! Explorer. What another program has written there is never touched: then folders stay as they are.
//!
//! "Show in folder" waits for a window that shows the folder and tells it which files to choose. So a new window of Files
//! puts itself on Windows' list of such windows for a few seconds, and listens (`Shown`).
use crate::{lock::read, win::wide};
use std::{cell::RefCell, ffi::OsString, path::Path};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::*,
            Ole::*,
            Registry::*,
            Variant::*,
        },
        UI::{
            Controls::LPFNSVADDPROPSHEETPAGE,
            Shell::{Common::ITEMIDLIST, *},
            WindowsAndMessaging::*,
        },
    },
    core::*,
};

const KINDS: [&str; 2] = ["Directory", "Drive"];
const VERBS: [&str; 2] = ["open", "explore"];
/// The end of our command. The folder arrives in place of %1.
const END: &str = "\\lumra.exe\" folder \"%1\"";

fn shell(kind: &str) -> String {
    format!("Software\\Classes\\{kind}\\shell")
}
fn ours(command: &str) -> bool {
    command.to_lowercase().ends_with(END)
}

/// Whether we may write here: nothing is there, or it is ours. `usual` is the verb for a double click.
fn free(usual: Option<&str>, commands: [Option<&str>; 2]) -> bool {
    commands.iter().flatten().all(|c| ours(c)) && usual.is_none_or(|u| u.is_empty() || u == VERBS[0] && commands[0].is_some())
}

fn put(key: &str, name: &str, value: &str) -> bool {
    let v = wide(value);
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(wide(key).as_ptr()), PCWSTR(wide(name).as_ptr()), REG_SZ.0, Some(v.as_ptr().cast()), v.len() as u32 * 2) }.is_ok()
}

/// Removes a key that has nothing in it.
fn tidy(key: &str) {
    unsafe {
        let (mut k, mut keys, mut values) = (HKEY::default(), 1, 1);
        let name = wide(key);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(name.as_ptr()), None, KEY_READ, &mut k).is_ok() {
            let r = RegQueryInfoKeyW(k, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None);
            let _ = RegCloseKey(k);
            if r.is_ok() && keys == 0 && values == 0 {
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(name.as_ptr()));
            }
        }
    }
}

/// Makes the registry follow the setting. Only what differs is written.
pub fn apply(on: bool) {
    if std::env::var_os("LUMRA_CONFIG").is_some() {
        return; // a copy with its own settings folder is a test
    }
    let Ok(me) = std::env::current_exe() else { return };
    let mine = format!("\"{}\" folder \"%1\"", me.display());
    if on && !ours(&mine) {
        return; // it could not be found again to take it back
    }
    let mut changed = false;
    for kind in KINDS {
        let at = shell(kind);
        let command = |v: &str| format!("{at}\\{v}\\command");
        let now = VERBS.map(|v| read(HKEY_CURRENT_USER, &command(v), ""));
        let usual = read(HKEY_CURRENT_USER, &at, "");
        if on {
            if !free(usual.as_deref(), [now[0].as_deref(), now[1].as_deref()]) || now.iter().all(|c| c.as_deref() == Some(&mine)) && usual.as_deref() == Some(VERBS[0]) {
                continue;
            }
            // Windows' own entry names a part of File Explorer that would go first. An empty one takes its place.
            let ok = VERBS.iter().all(|v| put(&command(v), "DelegateExecute", "") && put(&command(v), "", &mine));
            if ok {
                put(&at, "", VERBS[0]);
            }
            changed = true;
        } else {
            for (v, c) in VERBS.iter().zip(&now) {
                if c.as_deref().is_some_and(ours) {
                    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(&format!("{at}\\{v}")).as_ptr())) };
                    changed = true;
                }
            }
            if now[0].as_deref().is_some_and(ours) && usual.as_deref() == Some(VERBS[0]) {
                let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(wide(&at).as_ptr()), w!("")) };
            }
            if changed {
                tidy(&at);
                tidy(&format!("Software\\Classes\\{kind}"));
            }
        }
    }
    if changed {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// The folder as Windows wrote it into our command. A drive ends with \, which then looks as if it belonged to the quote.
pub fn folder(arg: &str) -> String {
    let p = arg.trim_end_matches('"');
    if p.ends_with(':') { format!("{p}\\") } else { p.into() }
}

/// Whether the folder was opened inside a window of File Explorer. That one asks Windows like everybody else, so it is told
/// to go there itself, and stays as useful as it was.
pub fn stays(dir: &Path) -> bool {
    unsafe {
        let h = GetForegroundWindow();
        let mut b = [0u16; 32];
        let n = GetClassNameW(h, &mut b) as usize;
        dir.is_dir() && String::from_utf16_lossy(&b[..n]) == "CabinetWClass" && go(h, dir).is_ok()
    }
}

unsafe fn go(h: HWND, dir: &Path) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let tab = FindWindowExW(Some(h), None, w!("ShellTabWindowClass"), None).unwrap_or(h); // the first one is in front
        for i in 0..all.Count()? {
            let Ok(w) = all.Item(&VARIANT::from(i)) else { continue };
            let Ok(s) = w.cast::<IServiceProvider>() else { continue };
            let Ok(b) = s.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) else { continue };
            if b.GetWindow().is_ok_and(|w| w == tab || w == h) {
                let none = VARIANT::default();
                return w.cast::<IWebBrowser2>()?.Navigate2(&VARIANT::from(BSTR::from(dir.to_string_lossy().as_ref())), Some(&none), Some(&none), Some(&none), Some(&none));
            }
        }
        Err(E_FAIL.into())
    }
}

/// Our window on Windows' list of windows with folders, until this is dropped.
pub struct Listed {
    all: IShellWindows,
    cookie: i32,
}
impl Drop for Listed {
    fn drop(&mut self) {
        let _ = unsafe { self.all.Revoke(self.cookie) };
    }
}

/// Puts a window that shows this folder on the list. The names of files to choose arrive as `m`, a Box<Vec<OsString>>.
pub fn list(h: HWND, m: u32, dir: &Path) -> Result<Listed> {
    unsafe {
        let mut id = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(dir), None, &mut id, 0, None)?;
        let place = InitVariantFromBuffer(id.cast(), ILGetSize(Some(id)));
        CoTaskMemFree(Some(id.cast()));
        let place = place?;
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let me: IWebBrowserApp = Shown { hwnd: h, message: m, dir: dir.into(), names: Default::default() }.into();
        // It waits for a window with this very folder on its way, and only looks among those that call themselves browsers.
        let thread = windows::Win32::System::Threading::GetCurrentThreadId() as i32;
        let coming = all.RegisterPending(thread, &place, &VARIANT::default(), SWC_BROWSER)?;
        let l = Listed { all, cookie: coming };
        l.all.Register(&me, h.0 as i32, SWC_BROWSER)?; // takes the place of the one on its way, with the same number
        l.all.OnNavigate(l.cookie, &place)?;
        Ok(l)
    }
}

/// What Windows talks to: as much of a window of File Explorer as "Show in folder" needs. It asks for the window, then for its
/// contents, then there for the view, and tells that one what to choose. Everything else is not there.
#[implement(IWebBrowserApp, IServiceProvider, IShellView, Agile = false)]
struct Shown {
    hwnd: HWND,
    message: u32,
    dir: std::path::PathBuf,
    names: RefCell<Vec<OsString>>,
}

fn no<T>() -> Result<T> {
    Err(E_NOTIMPL.into())
}

impl Shown {
    fn choose(&self, item: *const ITEMIDLIST, alone: bool) -> Result<()> {
        let mut b = [0u16; 1024];
        unsafe {
            let mut dir = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(self.dir.as_path()), None, &mut dir, 0, None)?;
            let whole = ILCombine(Some(dir), Some(item));
            let ok = SHGetPathFromIDListEx(whole, &mut b, GPFIDL_DEFAULT);
            CoTaskMemFree(Some(dir.cast()));
            CoTaskMemFree(Some(whole.cast()));
            ok.ok()?;
        }
        let path = String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let mut names = self.names.borrow_mut();
        if alone {
            names.clear();
        }
        names.extend(Path::new(&path).file_name().map(Into::into));
        let l = Box::into_raw(Box::new(names.clone()));
        unsafe {
            if PostMessageW(Some(self.hwnd), self.message, WPARAM(0), LPARAM(l as isize)).is_err() {
                drop(Box::from_raw(l));
            }
        }
        Ok(())
    }
}

impl IDispatch_Impl for Shown_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        no()
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        no()
    }
    fn Invoke(&self, _: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, _: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> Result<()> {
        no()
    }
}

impl IWebBrowser_Impl for Shown_Impl {
    fn GoBack(&self) -> Result<()> {
        no()
    }
    fn GoForward(&self) -> Result<()> {
        no()
    }
    fn GoHome(&self) -> Result<()> {
        no()
    }
    fn GoSearch(&self) -> Result<()> {
        no()
    }
    fn Navigate(&self, _: &BSTR, _: *const VARIANT, _: *const VARIANT, _: *const VARIANT, _: *const VARIANT) -> Result<()> {
        no()
    }
    fn Refresh(&self) -> Result<()> {
        no()
    }
    fn Refresh2(&self, _: *const VARIANT) -> Result<()> {
        no()
    }
    fn Stop(&self) -> Result<()> {
        no()
    }
    fn Application(&self) -> Result<IDispatch> {
        no()
    }
    fn Parent(&self) -> Result<IDispatch> {
        no()
    }
    fn Container(&self) -> Result<IDispatch> {
        no()
    }
    fn Document(&self) -> Result<IDispatch> {
        Ok(self.to_interface::<IWebBrowserApp>().into())
    }
    fn TopLevelContainer(&self) -> Result<VARIANT_BOOL> {
        no()
    }
    fn Type(&self) -> Result<BSTR> {
        no()
    }
    fn Left(&self) -> Result<i32> {
        no()
    }
    fn SetLeft(&self, _: i32) -> Result<()> {
        no()
    }
    fn Top(&self) -> Result<i32> {
        no()
    }
    fn SetTop(&self, _: i32) -> Result<()> {
        no()
    }
    fn Width(&self) -> Result<i32> {
        no()
    }
    fn SetWidth(&self, _: i32) -> Result<()> {
        no()
    }
    fn Height(&self) -> Result<i32> {
        no()
    }
    fn SetHeight(&self, _: i32) -> Result<()> {
        no()
    }
    fn LocationName(&self) -> Result<BSTR> {
        no()
    }
    fn LocationURL(&self) -> Result<BSTR> {
        no()
    }
    fn Busy(&self) -> Result<VARIANT_BOOL> {
        no()
    }
}

impl IWebBrowserApp_Impl for Shown_Impl {
    fn Quit(&self) -> Result<()> {
        no()
    }
    fn ClientToWindow(&self, _: *mut i32, _: *mut i32) -> Result<()> {
        no()
    }
    fn PutProperty(&self, _: &BSTR, _: &VARIANT) -> Result<()> {
        no()
    }
    fn GetProperty(&self, _: &BSTR) -> Result<VARIANT> {
        no()
    }
    fn Name(&self) -> Result<BSTR> {
        no()
    }
    fn HWND(&self) -> Result<SHANDLE_PTR> {
        Ok(SHANDLE_PTR(self.hwnd.0 as isize))
    }
    fn FullName(&self) -> Result<BSTR> {
        no()
    }
    fn Path(&self) -> Result<BSTR> {
        no()
    }
    fn Visible(&self) -> Result<VARIANT_BOOL> {
        no()
    }
    fn SetVisible(&self, _: VARIANT_BOOL) -> Result<()> {
        no()
    }
    fn StatusBar(&self) -> Result<VARIANT_BOOL> {
        no()
    }
    fn SetStatusBar(&self, _: VARIANT_BOOL) -> Result<()> {
        no()
    }
    fn StatusText(&self) -> Result<BSTR> {
        no()
    }
    fn SetStatusText(&self, _: &BSTR) -> Result<()> {
        no()
    }
    fn ToolBar(&self) -> Result<i32> {
        no()
    }
    fn SetToolBar(&self, _: i32) -> Result<()> {
        no()
    }
    fn MenuBar(&self) -> Result<VARIANT_BOOL> {
        no()
    }
    fn SetMenuBar(&self, _: VARIANT_BOOL) -> Result<()> {
        no()
    }
    fn FullScreen(&self) -> Result<VARIANT_BOOL> {
        no()
    }
    fn SetFullScreen(&self, _: VARIANT_BOOL) -> Result<()> {
        no()
    }
}

impl IServiceProvider_Impl for Shown_Impl {
    fn QueryService(&self, _: *const GUID, riid: *const GUID, out: *mut *mut core::ffi::c_void) -> Result<()> {
        unsafe { self.to_interface::<IShellView>().query(riid, out).ok() }
    }
}

impl IOleWindow_Impl for Shown_Impl {
    fn GetWindow(&self) -> Result<HWND> {
        Ok(self.hwnd)
    }
    fn ContextSensitiveHelp(&self, _: BOOL) -> Result<()> {
        no()
    }
}

impl IShellView_Impl for Shown_Impl {
    fn TranslateAccelerator(&self, _: *const MSG) -> HRESULT {
        E_NOTIMPL
    }
    fn EnableModeless(&self, _: BOOL) -> Result<()> {
        no()
    }
    fn UIActivate(&self, _: u32) -> Result<()> {
        no()
    }
    fn Refresh(&self) -> Result<()> {
        no()
    }
    fn CreateViewWindow(&self, _: Ref<IShellView>, _: *const FOLDERSETTINGS, _: Ref<IShellBrowser>, _: *const RECT) -> Result<HWND> {
        no()
    }
    fn DestroyViewWindow(&self) -> Result<()> {
        no()
    }
    fn GetCurrentInfo(&self) -> Result<FOLDERSETTINGS> {
        no()
    }
    fn AddPropertySheetPages(&self, _: u32, _: LPFNSVADDPROPSHEETPAGE, _: LPARAM) -> Result<()> {
        no()
    }
    fn SaveViewState(&self) -> Result<()> {
        no()
    }
    fn SelectItem(&self, item: *const ITEMIDLIST, how: u32) -> Result<()> {
        if item.is_null() || how & SVSI_SELECT.0 as u32 == 0 {
            return Ok(());
        }
        self.choose(item, how & SVSI_DESELECTOTHERS.0 as u32 != 0)
    }
    fn GetItemObject(&self, _: &_SVGIO, _: *const GUID, _: *mut *mut core::ffi::c_void) -> Result<()> {
        no()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_arrive_as_they_are() {
        assert_eq!(["C:\"", "C:\\", "D:", "C:\\a b", "\\\\pc\\share"].map(folder), ["C:\\", "C:\\", "D:\\", "C:\\a b", "\\\\pc\\share"]);
    }

    #[test]
    fn what_others_wrote_stays() {
        let mine = "\"C:\\Users\\Me\\.config\\Lumra\\Lumra.exe\" folder \"%1\"";
        assert!(ours(mine) && !ours("\"C:\\Other\\files.exe\" \"%1\"") && !ours("\"C:\\lumra.exe\" files \"%1\""));
        assert!(free(None, [None, None]) && free(Some(""), [None, None]) && free(Some("open"), [Some(mine), Some(mine)]) && free(None, [Some(mine), None]));
        assert!(!free(Some("openinfiles"), [None, None]) && !free(None, [Some("other.exe"), None]) && !free(None, [Some(mine), Some("other.exe")]));
        assert!(!free(Some("open"), [None, None]), "somebody chose Windows' own way");
    }
}
