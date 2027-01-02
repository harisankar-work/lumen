//! What Windows knows: processes, windows, apps, icons, startup entries, and a few readings.
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn from_wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub session: u32,
    pub name: String,
    pub born: i64,
    /// Private working set: the figure Task Manager shows.
    pub mem: u64,
    pub cpu: i64,
    pub io: u64,
}

pub fn processes() -> Vec<Proc> {
    let mut buf: Vec<u64> = vec![0; 128 * 1024];
    loop {
        let mut need = 0;
        let r = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut need) };
        if r == 0 {
            break;
        }
        if r as u32 != 0xC000_0004 || buf.len() > 16 << 20 {
            return vec![];
        }
        buf.resize(need as usize / 8 + 16 * 1024, 0);
    }
    let mut out = vec![];
    let mut p = buf.as_ptr() as *const u8;
    unsafe {
        loop {
            let g = |o: usize| (p.add(o) as *const u64).read_unaligned();
            let d = |o: usize| (p.add(o) as *const u32).read_unaligned();
            let len = (p.add(56) as *const u16).read_unaligned() as usize / 2;
            let text = g(64) as *const u16;
            let name = if text.is_null() || len == 0 { "System Idle".into() } else { String::from_utf16_lossy(std::slice::from_raw_parts(text, len)) };
            out.push(Proc { pid: g(80) as u32, parent: g(88) as u32, session: d(100), name, born: g(32) as i64, mem: g(8), cpu: g(40) as i64 + g(48) as i64, io: g(232).wrapping_add(g(240)) });
            let next = d(0) as usize;
            if next == 0 {
                break;
            }
            p = p.add(next);
        }
    }
    out
}

/// A program as the user knows it. `id` is the lower-case path of its file, or its `shell:AppsFolder` name.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct App {
    pub id: String,
    pub launch: String,
    pub name: String,
}

struct Proc1(HANDLE);
impl Drop for Proc1 {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let h = Proc1(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// What the program behind a process is called.
pub fn called(pid: u32) -> Option<String> {
    package_app(pid).map(|id| app_from_package(&id)).or_else(|| exe_path(pid).map(|p| app_from_file(&p))).map(|a| a.name)
}
fn package_app(pid: u32) -> Option<String> {
    unsafe {
        let h = Proc1(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let (mut b, mut n) = ([0u16; 512], 512u32);
        (GetApplicationUserModelId(h.0, &mut n, Some(PWSTR(b.as_mut_ptr()))).0 == 0).then(|| from_wide(&b))
    }
}
/// What a program's file says it is called.
pub fn describe(path: &str) -> String {
    let stem = || std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    unsafe {
        let p = HSTRING::from(path);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return stem();
        }
        let mut b = vec![0u8; n as usize];
        if GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).is_err() {
            return stem();
        }
        let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as _, w!("\\VarFileInfo\\Translation"), &mut at, &mut len).as_bool() || len < 4 {
            return stem();
        }
        let (lang, page) = (*(at as *const u16), *(at as *const u16).add(1));
        let q = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{page:04x}\\FileDescription"));
        if !VerQueryValueW(b.as_ptr() as _, &q, &mut at, &mut len).as_bool() || len < 2 {
            return stem();
        }
        let s = from_wide(std::slice::from_raw_parts(at as *const u16, len as usize)).trim().to_string();
        if s.is_empty() || s.len() > 48 {
            stem()
        } else {
            s
        }
    }
}
fn item_name(launch: &str) -> Option<String> {
    unsafe {
        let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(launch), None).ok()?;
        take(i.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)
    }
}
unsafe fn take(p: PWSTR) -> Option<String> {
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    s
}
pub fn app_from_file(path: &str) -> App {
    App { id: path.to_lowercase(), launch: path.into(), name: describe(path) }
}
pub fn app_from_package(aumid: &str) -> App {
    let launch = format!("shell:AppsFolder\\{aumid}");
    let name = item_name(&launch).unwrap_or_else(|| aumid.split(['_', '!']).next().unwrap_or(aumid).into());
    App { id: launch.to_lowercase(), launch, name }
}

/// The program behind the name a player gives itself: that of an app, or only of its file.
pub fn app_called(id: &str) -> App {
    // Browsers put the profile behind their name.
    for id in [id, id.split('.').next().unwrap_or(id)] {
        let launch = format!("shell:AppsFolder\\{id}");
        if let Some(name) = item_name(&launch) {
            return App { id: launch.to_lowercase(), launch, name };
        }
    }
    let file = id.rsplit('\\').next().unwrap_or(id);
    match processes().iter().filter(|p| p.name.eq_ignore_ascii_case(file)).find_map(|p| exe_path(p.pid)) {
        Some(p) => app_from_file(&p),
        None => App { id: id.to_lowercase(), launch: String::new(), name: if file.to_lowercase().ends_with(".exe") { file[..file.len() - 4].into() } else { "Music".into() } },
    }
}

/// Remembers who is who, so that asking again costs nothing.
#[derive(Default)]
pub struct Who {
    apps: HashMap<(u32, i64), Option<App>>,
    named: HashMap<String, App>,
}
impl Who {
    pub fn app(&mut self, pid: u32, born: i64) -> Option<App> {
        if let Some(a) = self.apps.get(&(pid, born)) {
            return a.clone();
        }
        let a = match package_app(pid) {
            Some(id) => Some(self.named.entry(id.clone()).or_insert_with(|| app_from_package(&id)).clone()),
            None => exe_path(pid).map(|p| self.named.entry(p.to_lowercase()).or_insert_with(|| app_from_file(&p)).clone()),
        };
        if self.apps.len() > 4000 {
            self.apps.clear();
        }
        self.apps.insert((pid, born), a.clone());
        a
    }
    fn package(&mut self, id: &str) -> App {
        self.named.entry(id.into()).or_insert_with(|| app_from_package(id)).clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub app: App,
    pub rect: (i32, i32, i32, i32),
    pub minimized: bool,
}

pub fn hw(h: isize) -> HWND {
    HWND(h as _)
}
pub fn title(h: HWND) -> String {
    let mut b = [0u16; 400];
    // Unlike the usual call, never waits for the window's own thread.
    let n = unsafe { InternalGetWindowText(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
pub fn class(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn window_aumid(h: HWND) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let key = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };
        let s = s.GetValue(&key).ok()?.to_string();
        (!s.is_empty()).then_some(s)
    }
}
/// The windows a person would call open, front to back.
pub fn windows(who: &mut Who) -> Vec<Win> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    let me = std::process::id();
    let mut out = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize));
        for h in all {
            if !IsWindowVisible(h).as_bool() {
                continue;
            }
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let app_win = ex & WS_EX_APPWINDOW.0 != 0;
            if !app_win && (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
                continue;
            }
            let mut cloak = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as _, 4);
            if cloak != 0 {
                continue;
            }
            let t = title(h);
            let c = class(h);
            if t.is_empty() || matches!(c.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
                continue;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == me && c != "LumenTasks" {
                continue;
            }
            let app = if c == "ApplicationFrameWindow" { window_aumid(h).map(|a| who.package(&a)) } else { who.app(pid, 0) };
            let Some(app) = app else { continue };
            let mut r = RECT::default();
            let _ = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16);
            out.push(Win { hwnd: h.0 as isize, pid, title: t, app, rect: (r.left, r.top, r.right, r.bottom), minimized: IsIconic(h).as_bool() });
        }
    }
    out
}

pub fn activate(h: isize) {
    unsafe {
        let h = hw(h);
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}
pub fn minimize(h: isize) {
    unsafe {
        let _ = ShowWindowAsync(hw(h), SW_MINIMIZE);
    }
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hw(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Everything that belongs to one program.
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub app: App,
    pub procs: Vec<(u32, i64)>,
    pub mem: u64,
    /// Share of the whole processor, 0–100.
    pub cpu: f32,
    pub io: f32,
    pub windows: Vec<isize>,
    /// Part of Windows, or us: never to be ended from here.
    pub guarded: bool,
    /// Memory of browser components it uses.
    pub web: u64,
}

#[derive(Default)]
pub struct Sampler {
    pub who: Who,
    last: HashMap<(u32, i64), (i64, u64)>,
    at: Option<std::time::Instant>,
    pub wins: Vec<Win>,
    /// The programs this person has running, with or without a window.
    pub alive: Vec<String>,
}
impl Sampler {
    /// All programs, the biggest first.
    pub fn groups(&mut self) -> Vec<Group> {
        let now = std::time::Instant::now();
        let secs = self.at.replace(now).map(|t| (now - t).as_secs_f64()).unwrap_or(0.0);
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
        let procs = processes();
        let wins = windows(&mut self.who);
        let by: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
        let mut session = 0;
        unsafe {
            let _ = windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut session);
        }
        let windir = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()).to_lowercase() + "\\";
        let me = std::process::id();
        let mut next = HashMap::new();
        let mut map: HashMap<String, Group> = HashMap::new();
        let alive: std::collections::HashSet<String> = procs.iter().filter(|p| p.session != 0).filter_map(|p| self.who.app(p.pid, p.born)).map(|a| a.id).filter(|id| !id.ends_with("\\explorer.exe")).collect();
        self.alive = alive.into_iter().collect();
        for p in &procs {
            if p.pid == 0 {
                continue;
            }
            // A browser component counts for whoever started it.
            let mut owner = p;
            let web = p.name.eq_ignore_ascii_case("msedgewebview2.exe");
            let mut hops = 0;
            while owner.name.eq_ignore_ascii_case("msedgewebview2.exe") && hops < 8 {
                match by.get(&owner.parent) {
                    Some(o) if o.born <= owner.born => owner = o,
                    _ => break,
                }
                hops += 1;
            }
            let app = if owner.session == session { self.who.app(owner.pid, owner.born) } else { None };
            let seen = |a: &App| wins.iter().any(|w| w.app.id == a.id);
            let (app, guarded) = match app {
                Some(a) if owner.pid == me => (App { name: "Lumen".into(), ..a }, true),
                Some(a) if a.id.starts_with(&windir) && (a.id.ends_with("\\explorer.exe") || !seen(&a)) => (App { id: "windows".into(), name: "Windows".into(), launch: String::new() }, true),
                // Start, Search and the like: apps signed by Windows itself, which it would only start again.
                Some(a) if a.id.contains("_cw5n1h2txyewy!") && !seen(&a) => (App { id: "windows".into(), name: "Windows".into(), launch: String::new() }, true),
                Some(a) => (a, false),
                None => (App { id: "windows".into(), name: "Windows".into(), launch: String::new() }, true),
            };
            let key = (p.pid, p.born);
            let was = self.last.get(&key).copied().unwrap_or((p.cpu, p.io));
            next.insert(key, (p.cpu, p.io));
            let g = map.entry(app.id.clone()).or_insert_with(|| Group { app, guarded, ..Default::default() });
            g.procs.push(key);
            g.mem += p.mem;
            if web && owner.pid != p.pid {
                g.web += p.mem;
            }
            if secs > 0.05 {
                g.cpu += ((p.cpu - was.0).max(0) as f64 / 1e7 / secs / cores * 100.0) as f32;
                g.io += (p.io.saturating_sub(was.1) as f64 / secs) as f32;
            }
        }
        self.last = next;
        for w in &wins {
            if let Some(g) = map.get_mut(&w.app.id) {
                g.windows.push(w.hwnd);
            }
        }
        let mut out: Vec<Group> = map.into_values().collect();
        out.sort_by(|a, b| b.mem.cmp(&a.mem));
        self.wins = wins;
        out
    }
}

/// End a program: ask its windows first. What still shows a window after that is most likely
/// asking about unsaved work, so it is left alone unless `force`.
pub fn quit(g: &Group, force: bool) {
    if g.guarded {
        return;
    }
    let g = g.clone();
    std::thread::spawn(move || {
        if !force && !g.windows.is_empty() {
            g.windows.iter().for_each(|w| close(*w));
            let open = || g.windows.iter().any(|w| unsafe { IsWindow(Some(hw(*w))).as_bool() && IsWindowVisible(hw(*w)).as_bool() });
            for _ in 0..40 {
                if !open() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if open() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(600));
        }
        // The number of a process that has ended may belong to another one by now.
        let now: HashMap<u32, i64> = processes().into_iter().map(|p| (p.pid, p.born)).collect();
        for (pid, born) in &g.procs {
            if now.get(pid) == Some(born) {
                unsafe {
                    if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, *pid) {
                        let h = Proc1(h);
                        let _ = TerminateProcess(h.0, 1);
                    }
                }
            }
        }
    });
}

/// Start something the way Explorer would, without making anybody wait.
pub fn launch(what: &str, args: &str) {
    let (what, args) = (what.to_string(), args.to_string());
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, None, &HSTRING::from(what), &HSTRING::from(args), None, SW_SHOWNORMAL);
    });
}

pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
/// The picture of a file, program or app.
pub fn icon(what: &str, size: i32) -> Option<Pixels> {
    picture(what, size, SIIGBF_ICONONLY)
}
pub fn picture(what: &str, size: i32, how: SIIGBF) -> Option<Pixels> {
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(what), None).ok()?;
        let b = f.GetImage(SIZE { cx: size, cy: size }, how | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut info = BITMAP::default();
        GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as _));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4).max(0) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(b.into());
        if n == 0 || w <= 0 {
            return None;
        }
        let solid = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            if solid {
                p[3] = 255;
            }
            for i in 0..3 {
                p[i] = p[i].min(p[3]);
            }
        }
        Some(Pixels { w: w as u32, h: h as u32, bgra: px })
    }
}

/// Part of the screen, `small` times smaller.
pub fn screen(x: i32, y: i32, w: i32, h: i32, small: i32) -> Option<Pixels> {
    unsafe {
        let (tw, th) = (w / small, h / small);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: tw, biHeight: -th, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let dc = GetDC(None);
        let to = CreateCompatibleDC(Some(dc));
        let out = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|b| {
            let old = SelectObject(to, b.into());
            SetStretchBltMode(to, COLORONCOLOR);
            let ok = StretchBlt(to, 0, 0, tw, th, Some(dc), x, y, w, h, SRCCOPY).as_bool();
            let _ = GdiFlush();
            let px = ok.then(|| Pixels { w: tw as u32, h: th as u32, bgra: std::slice::from_raw_parts(bits as *const u8, (tw * th * 4) as usize).to_vec() });
            SelectObject(to, old);
            let _ = DeleteObject(b.into());
            px
        });
        let _ = DeleteDC(to);
        ReleaseDC(None, dc);
        out
    }
}

/// Every app in the Start menu.
pub fn installed() -> Vec<App> {
    let mut out = vec![];
    unsafe {
        let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(w!("shell:AppsFolder"), None) else { return out };
        let Ok(list) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut one = [None];
            if list.Next(&mut one, None).is_err() {
                break;
            }
            let Some(i) = one[0].take() else { break };
            let name = i.GetDisplayName(SIGDN_NORMALDISPLAY).ok().and_then(|p| take(p));
            let id = i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().and_then(|p| take(p));
            if let (Some(name), Some(id)) = (name, id) {
                let l = name.to_lowercase();
                if l.contains("uninstall") || id.starts_with("http") {
                    continue;
                }
                let launch = format!("shell:AppsFolder\\{id}");
                out.push(App { id: launch.to_lowercase(), launch, name });
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// The same program under the name that its windows have: the path of its file. Otherwise it would
/// be in the Dock twice while it runs. One that is started with more than its file stays as it is.
pub fn for_dock(a: &App) -> App {
    use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
    if !a.id.starts_with("shell:") || a.id.contains('!') {
        return a.clone();
    }
    let to = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(&a.launch), None).ok().and_then(|i| {
            let get = |k| i.GetString(k).ok().and_then(|p| take(p)).unwrap_or_default();
            Some(get(&PKEY_Link_TargetParsingPath)).filter(|_| {
                // Browsers note where they were started from; that changes nothing.
                matches!(get(&PKEY_Link_Arguments).trim(), "" | "--source-shortcut-location=start-menu")
            })
        })
    };
    let to = to.unwrap_or_default();
    let to = if a.id.ends_with("\\microsoft.windows.explorer") { std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()) + "\\explorer.exe" } else { to };
    if to.to_lowercase().ends_with(".exe") && std::path::Path::new(&to).exists() {
        App { id: to.to_lowercase(), launch: to, name: a.name.clone() }
    } else {
        a.clone()
    }
}

/// What is pinned to the Windows taskbar, for a first set of icons.
/// The program a file dropped on the dock stands for.
pub fn dropped(path: &str) -> Option<App> {
    let p = std::path::Path::new(path);
    if path.to_lowercase().ends_with(".exe") {
        return Some(app_from_file(path));
    }
    path.to_lowercase().ends_with(".lnk").then(|| from_link(p)).flatten()
}
fn from_link(p: &std::path::Path) -> Option<App> {
    let to = unsafe {
        (|| -> Result<String> {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.cast::<IPersistFile>()?.Load(&HSTRING::from(p.as_os_str()), STGM_READ)?;
            let mut b = [0u16; 1024];
            l.GetPath(&mut b, std::ptr::null_mut(), 0)?;
            Ok(from_wide(&b))
        })()
        .ok()?
    };
    (to.to_lowercase().ends_with(".exe") && std::path::Path::new(&to).exists()).then(|| {
        let mut a = app_from_file(&to);
        a.name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(a.name);
        a
    })
}
pub fn taskbar_pins() -> Vec<App> {
    let dir = std::env::var("APPDATA").unwrap_or_default() + r"\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";
    let mut out: Vec<App> = vec![];
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = f.path();
        if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("lnk")) {
            continue;
        }
        out.extend(from_link(&p));
    }
    out
}

// Programs that start with Windows.

#[derive(Clone, Debug)]
pub struct Startup {
    pub name: String,
    pub command: String,
    pub on: bool,
    /// For everybody on this computer, so changing it takes an administrator.
    pub shared: bool,
    key: &'static str,
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";

fn reg_bytes(root: HKEY, path: &str, name: &str) -> Option<Vec<u8>> {
    let (mut n, mut b) = (4096u32, vec![0u8; 4096]);
    let r = unsafe { RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_ANY, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
    b.truncate(n as usize);
    r.is_ok().then_some(b)
}
pub fn reg_u32(path: &str, name: &str) -> Option<u32> {
    reg_bytes(HKEY_CURRENT_USER, path, name).and_then(|b| b.get(..4)?.try_into().ok()).map(u32::from_le_bytes)
}
fn reg_values(root: HKEY, path: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        for i in 0.. {
            let (mut n, mut nl) = ([0u16; 512], 512u32);
            let (mut d, mut dl) = (vec![0u8; 8192], 8192u32);
            if RegEnumValueW(k, i, Some(PWSTR(n.as_mut_ptr())), &mut nl, None, None, Some(d.as_mut_ptr()), Some(&mut dl)).is_err() {
                break;
            }
            let v: Vec<u16> = d[..dl as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            out.push((from_wide(&n), from_wide(&v)));
        }
        let _ = RegCloseKey(k);
    }
    out
}
pub fn startups() -> Vec<Startup> {
    let mut out = vec![];
    let mut add = |root: HKEY, name: String, command: String, shared: bool, key: &'static str| {
        let on = reg_bytes(root, &format!("{APPROVED}{key}"), &name).is_none_or(|b| b.first().is_none_or(|b| b & 1 == 0));
        out.push(Startup { name, command, on, shared, key });
    };
    for (root, path, shared, key) in [(HKEY_CURRENT_USER, RUN, false, "Run"), (HKEY_LOCAL_MACHINE, RUN, true, "Run"), (HKEY_LOCAL_MACHINE, RUN32, true, "Run32")] {
        for (n, c) in reg_values(root, path) {
            if !n.is_empty() {
                add(root, n, c, shared, key);
            }
        }
    }
    for (var, root, shared) in [("APPDATA", HKEY_CURRENT_USER, false), ("ProgramData", HKEY_LOCAL_MACHINE, true)] {
        let dir = std::env::var(var).unwrap_or_default() + r"\Microsoft\Windows\Start Menu\Programs\Startup";
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            if !n.eq_ignore_ascii_case("desktop.ini") {
                add(root, n, f.path().to_string_lossy().into_owned(), shared, "StartupFolder");
            }
        }
    }
    out.sort_by_key(|s| (!s.on, s.name.to_lowercase()));
    out
}
/// Writes bytes to the user's part of the registry. What the Store version writes itself ends up
/// in a copy that Windows never looks at, so there a tool of Windows does it.
pub fn put(key: &str, name: &str, b: &[u8]) -> bool {
    if crate::win::packaged() {
        use std::os::windows::process::CommandExt;
        let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
        let reg = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\reg.exe");
        return std::process::Command::new(reg).args(["add", &format!(r"HKCU\{key}"), "/v", name, "/t", "REG_BINARY", "/d", &hex, "/f"]).creation_flags(0x0800_0000).status().is_ok_and(|s| s.success());
    }
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_BINARY.0, Some(b.as_ptr() as _), b.len() as u32).is_ok() }
}
/// The same switch as in Task Manager; the entry itself is never touched.
pub fn set_startup(s: &Startup, on: bool) -> bool {
    if s.shared {
        return false;
    }
    let mut b = [0u8; 12];
    b[0] = if on { 2 } else { 3 };
    put(&format!("{APPROVED}{}", s.key), &s.name, &b)
}
/// Lumen starts from a task of its own at sign-in. What is in Windows' startup list is started one
/// after the other, some of it half a minute after the desktop is there.
fn tasks() -> Result<windows::Win32::System::TaskScheduler::ITaskFolder> {
    use windows::Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT};
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let no = VARIANT::default();
        s.Connect(&no, &no, &no, &no)?;
        s.GetFolder(&BSTR::from("\\"))
    }
}
fn task_name() -> BSTR {
    BSTR::from(unsafe { crate::win::APP.to_string() }.unwrap_or_default())
}
fn add_task() -> Result<()> {
    use windows::Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT};
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let no = VARIANT::default();
        s.Connect(&no, &no, &no, &no)?;
        let d = s.NewTask(0)?;
        d.RegistrationInfo()?.SetDescription(&BSTR::from("Opens Lumen at sign-in. To turn it off, use Lumen's own menu."))?;
        let me = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
        let t: ILogonTrigger = d.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
        t.SetUserId(&BSTR::from(me))?;
        let a: IExecAction = d.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
        a.SetPath(&BSTR::from(format!("\"{}\"", std::env::current_exe().unwrap_or_default().display())))?;
        a.SetArguments(&BSTR::from("--signin"))?;
        // Otherwise it would not start on battery, end after three days, and run behind the others.
        let o = d.Settings()?;
        o.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
        o.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
        o.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
        o.SetPriority(4)?;
        tasks()?.RegisterTaskDefinition(&task_name(), &d, TASK_CREATE_OR_UPDATE.0, &no, &no, TASK_LOGON_INTERACTIVE_TOKEN, &no)?;
    }
    Ok(())
}
fn listed() -> bool {
    reg_bytes(HKEY_CURRENT_USER, RUN, "Lumen").is_some()
}
/// The Store version has an entry in Windows' own list of startup apps instead. `None` only asks.
/// On a thread of its own, because waiting is not allowed on the one with the windows.
fn store_start(set: Option<bool>) -> bool {
    use windows::ApplicationModel::{StartupTask, StartupTaskState as S};
    let go = move || -> Result<bool> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let t = StartupTask::GetAsync(&HSTRING::from("Lumen"))?.join()?;
        match set {
            Some(true) => {
                // Once it was switched off in Windows' settings, only the person can switch it on again.
                if t.RequestEnableAsync()?.join()? == S::DisabledByUser {
                    launch("ms-settings:startupapps", "");
                }
            }
            Some(false) => t.Disable()?,
            None => {}
        }
        Ok(matches!(t.State()?, S::Enabled | S::EnabledByPolicy))
    };
    std::thread::spawn(go).join().is_ok_and(|r| r.unwrap_or(false))
}
pub fn autostart() -> bool {
    if crate::win::packaged() {
        return store_start(None);
    }
    listed() || tasks().and_then(|f| unsafe { f.GetTask(&task_name()) }).is_ok()
}
pub fn set_autostart(on: bool) {
    if crate::win::packaged() {
        store_start(Some(on));
        return;
    }
    unsafe {
        if on && add_task().is_err() {
            let v = wide(&format!("\"{}\"", std::env::current_exe().unwrap_or_default().display()));
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), w!("Lumen"), REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2);
            return;
        }
        if !on {
            let _ = tasks().and_then(|f| f.DeleteTask(&task_name(), 0));
        }
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), w!("Lumen"));
    }
}
/// Up to 0.3.3 it was in the startup list. If it is, and has not been switched off there, move it.
pub fn renew_autostart() {
    if crate::win::packaged() {
        return;
    }
    let off = reg_bytes(HKEY_CURRENT_USER, &format!("{APPROVED}Run"), "Lumen").is_some_and(|b| b.first().is_some_and(|b| b & 1 == 1));
    if listed() && !off {
        set_autostart(true);
    }
}

// Readings.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    pub used: u64,
    pub total: u64,
}
pub fn memory() -> Memory {
    use windows::Win32::System::SystemInformation::*;
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
    }
    Memory { used: m.ullTotalPhys - m.ullAvailPhys, total: m.ullTotalPhys.max(1) }
}
/// Idle and total processor time so far.
pub fn cpu_times() -> (u64, u64) {
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe {
        let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
    }
    let q = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    (q(i), q(k) + q(u))
}
/// Bytes received and sent so far.
pub fn net_bytes() -> (u64, u64) {
    use windows::Win32::NetworkManagement::IpHelper::*;
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() || t.is_null() {
            return (0, 0);
        }
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        // Bit 0: a real adapter. The others would count the same bytes again.
        let s = rows.iter().filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0).fold((0, 0), |a, r| (a.0 + r.InOctets, a.1 + r.OutOctets));
        FreeMibTable(t as _);
        s
    }
}
/// Charge in percent and whether it is plugged in. `None`: no battery.
pub fn battery() -> Option<(u8, bool)> {
    use windows::Win32::System::Power::*;
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then_some((s.BatteryLifePercent, s.ACLineStatus == 1))
}
fn endpoint() -> Result<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
    use windows::Win32::Media::Audio::*;
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}
/// Loudness 0–1, and whether it is muted.
pub fn volume() -> Option<(f32, bool)> {
    let e = endpoint().ok()?;
    unsafe { Some((e.GetMasterVolumeLevelScalar().ok()?, e.GetMute().ok()?.as_bool())) }
}
pub fn set_volume(v: f32) {
    if let Ok(e) = endpoint() {
        unsafe {
            let _ = e.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
        }
    }
}
pub fn change_volume(by: f32) {
    if let Ok(e) = endpoint() {
        unsafe {
            let v = e.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            let _ = e.SetMasterVolumeLevelScalar((v + by).clamp(0.0, 1.0), std::ptr::null());
        }
    }
}
pub fn toggle_mute() {
    if let Ok(e) = endpoint() {
        unsafe {
            let m = e.GetMute().unwrap_or_default().as_bool();
            let _ = e.SetMute(!m, std::ptr::null());
        }
    }
}
/// Bars 0–4 on Wi-Fi, 5 on a cable; `None` without a connection.
pub fn network() -> Option<u8> {
    use windows::Networking::Connectivity::*;
    let p = NetworkInformation::GetInternetConnectionProfile().ok()?;
    if p.IsWlanConnectionProfile().unwrap_or(false) {
        Some(p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4))
    } else {
        Some(5)
    }
}

/// Who uses the microphone, or the camera, right now.
pub fn users(of: &str) -> Vec<String> {
    let root = format!(r"{ASKED}\{of}");
    let loose = format!(r"{root}\NonPackaged");
    let busy = |path: &str| {
        let at = |n: &str| reg_bytes(HKEY_CURRENT_USER, path, n).and_then(|b| Some(u64::from_le_bytes(b.get(..8)?.try_into().ok()?)));
        at("LastUsedTimeStart").is_some_and(|t| t > 0) && at("LastUsedTimeStop") == Some(0)
    };
    let apps: Vec<String> = subkeys(&root).into_iter().filter(|k| busy(&format!(r"{root}\{k}"))).map(|k| k.to_lowercase() + "!").collect();
    let files: Vec<String> = subkeys(&loose).into_iter().filter(|k| busy(&format!(r"{loose}\{k}"))).map(|k| k.replace('#', r"\")).collect();
    if apps.is_empty() && files.is_empty() {
        return vec![];
    }
    // One that crashed never said that it had finished.
    let mut out = vec![];
    for p in processes() {
        let name = if let Some(f) = files.iter().find(|f| f.rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case(&p.name))) {
            exe_path(p.pid).filter(|e| e.eq_ignore_ascii_case(f)).map(|e| app_from_file(&e).name)
        } else if apps.is_empty() {
            None
        } else {
            package_app(p.pid).filter(|id| apps.iter().any(|a| id.to_lowercase().starts_with(a))).map(|id| app_from_package(&id).name)
        };
        out.extend(name);
    }
    out.sort();
    out.dedup();
    out
}
/// Where Windows writes down who asked for the microphone and the like.
pub const ASKED: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
fn subkeys(path: &str) -> Vec<String> {
    let mut out = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), None, KEY_READ, &mut k).is_err() {
            return out;
        }
        for i in 0.. {
            let (mut b, mut n) = ([0u16; 512], 512u32);
            if RegEnumKeyExW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        let _ = RegCloseKey(k);
    }
    out
}

/// One way the keyboard can be set: what Windows calls it by number, a short name and a long one.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub id: isize,
    pub short: String,
    pub name: String,
}
/// All that are set up, and which one the window `front` uses. Empty when there is no choice.
pub fn keyboards(front: isize) -> (Vec<Keys>, isize) {
    use windows::Win32::Globalization::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let mut b = [HKL::default(); 32];
        let n = GetKeyboardLayoutList(Some(&mut b)).clamp(0, 32) as usize;
        if n < 2 {
            return (vec![], 0);
        }
        let now = GetKeyboardLayout(GetWindowThreadProcessId(hw(front), None)).0 as isize;
        let tags: Vec<String> = b[..n].iter().map(|h| {
            let mut t = [0u16; 85];
            LCIDToLocaleName(h.0 as usize as u32 & 0xffff, Some(&mut t), 0);
            from_wide(&t)
        }).collect();
        let all = b[..n].iter().zip(short(&tags)).zip(&tags).map(|((h, short), tag)| {
            let mut t = [0u16; 120];
            GetLocaleInfoEx(&HSTRING::from(tag.as_str()), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut t));
            Keys { id: h.0 as isize, short, name: from_wide(&t) }
        }).collect();
        (all, now)
    }
}
/// "en-IN" is EN, unless there is another kind of English as well.
fn short(tags: &[String]) -> Vec<String> {
    let lang = |t: &str| t.split('-').next().unwrap_or("").to_uppercase();
    tags.iter().map(|t| if tags.iter().any(|o| o != t && lang(o) == lang(t)) { t.to_uppercase().replace('-', " ") } else { lang(t) }).collect()
}

/// Files whose name matches, from the index Windows keeps anyway.
pub fn find_files(text: &str, max: u32) -> Vec<(String, String)> {
    use windows::Storage::Search::*;
    use windows::Storage::*;
    let go = || -> Result<Vec<(String, String)>> {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let o = QueryOptions::new()?;
        o.SetFolderDepth(FolderDepth::Deep)?;
        o.SetIndexerOption(IndexerOption::OnlyUseIndexer)?;
        let clean: String = text.chars().filter(|c| !"\"():<>*?".contains(*c)).collect();
        o.SetApplicationSearchFilter(&HSTRING::from(format!("System.FileName:~\"{}\"", clean.trim())))?;
        let f = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(home))?.join()?;
        let found = f.CreateItemQueryWithOptions(&o)?.GetItemsAsync(0, max)?.join()?;
        found.into_iter().map(|i| Ok((i.Name()?.to_string(), i.Path()?.to_string()))).collect()
    };
    go().unwrap_or_default()
}

/// The number a program puts at the start of its title for what is unread: "(3) WhatsApp".
pub fn unread(title: &str) -> u32 {
    title.trim_start().strip_prefix('(').and_then(|t| t.split_once(')')).and_then(|(n, _)| n.trim_end_matches('+').parse().ok()).unwrap_or(0)
}
/// Notifications waiting, by the name and the id of who sent them, in lower case. `None`: we may not look.
pub fn notes() -> Option<std::collections::BTreeMap<String, u32>> {
    use windows::UI::Notifications::{Management::*, NotificationKinds};
    let l = UserNotificationListener::Current().ok()?;
    if l.GetAccessStatus().ok()? != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let mut out = std::collections::BTreeMap::new();
    for n in l.GetNotificationsAsync(NotificationKinds::Toast).ok()?.join().ok()? {
        let Ok(a) = n.AppInfo() else { continue };
        let name = a.DisplayInfo().and_then(|d| d.DisplayName()).map(|n| n.to_string()).unwrap_or_default();
        let id = a.AppUserModelId().map(|n| n.to_string()).unwrap_or_default();
        for k in [name.to_lowercase(), id.to_lowercase()] {
            if !k.is_empty() {
                *out.entry(k).or_default() += 1;
            }
        }
    }
    Some(out)
}
#[cfg(test)]
mod tests {
    #[test]
    fn short_names_of_keyboards() {
        let s = |t: &[&str]| super::short(&t.iter().map(|t| t.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&["en-US", "ml-IN"]), ["EN", "ML"]);
        assert_eq!(s(&["en-US", "en-IN", "de-DE"]), ["EN US", "EN IN", "DE"]);
        assert_eq!(s(&["en-US", "en-US"]), ["EN", "EN"]);
    }
    #[test]
    #[ignore]
    fn who_listens() {
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).unwrap() };
        let t = std::time::Instant::now();
        println!("mic sessions {:?} in {:?}", crate::ctl::recorders(), t.elapsed());
        println!("mic {:?} camera {:?}", super::users("microphone"), super::users("webcam"));
        println!("{:?}", super::keyboards(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize));
    }
    #[test]
    #[ignore]
    fn names_for_the_dock() {
        unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).unwrap() };
        let all = super::installed();
        let t = std::time::Instant::now();
        let new: Vec<_> = all.iter().map(super::for_dock).collect();
        println!("{} apps, {:?} each", all.len(), t.elapsed() / all.len() as u32);
        for (a, b) in all.iter().zip(&new) {
            println!("{} | {} | {}", a.name, a.launch.trim_start_matches("shell:AppsFolder\\"), if a.id == b.id { "same" } else { &b.launch });
            assert_eq!(super::for_dock(b), *b);
        }
    }
    #[test]
    fn counts_in_titles() {
        assert_eq!(super::unread("(3) WhatsApp"), 3);
        assert_eq!(super::unread("(99+) Discord"), 99);
        assert_eq!(super::unread("Report (2)"), 0);
        assert_eq!(super::unread("(draft) x"), 0);
    }
}
