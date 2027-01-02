//! Windows of our own, and what all of them share.
use crate::sys;
use smooth_compose::*;
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// Something the user has asked for, from wherever.
#[derive(Clone)]
pub enum Do {
    Launch(sys::App),
    Open(String),
    Activate(isize),
    Close(isize),
    Quit(sys::Group, bool),
    Pin(sys::App, bool),
    Copy(String),
    Startup(sys::Startup, bool),
    Tasks(u8),
    Search,
    Pad,
    Calendar,
    QuickLook(bool),
    Power(Power),
    HideTaskbar(bool),
    AutoHide(bool),
    HideBar(bool),
    Autostart(bool),
    GlassIcons(bool),
    Bend(bool),
    Glass(bool),
    Order(Vec<sys::App>),
    Theme(u8),
    Keys(&'static [u16]),
    Credits,
    Exit,
    Ctl(crate::ctl::Cmd),
    Controls(bool),
    /// Back, play or pause, next, or the card with what plays.
    Music(u8),
    /// Set the keyboard, by Windows' number for it.
    Keyboard(isize),
    /// The window of a player that plays this.
    Player(sys::App, String),
    Nothing,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Off,
}
pub struct Entry {
    pub text: String,
    pub does: Do,
    pub on: bool,
    pub ticked: bool,
}
pub fn entry(text: impl Into<String>, does: Do) -> Entry {
    Entry { text: text.into(), does, on: true, ticked: false }
}
pub fn line() -> Entry {
    entry("", Do::Nothing)
}

pub const APP: PCWSTR = w!("Lumen");
pub const LAYER: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0);
/// The pointer goes through to whatever is below.
pub const THROUGH: WINDOW_EX_STYLE = WINDOW_EX_STYLE(LAYER.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0);

pub fn register(proc: WNDPROC) {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let icon = LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default();
        for name in [APP, w!("LumenTasks")] {
            RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: proc, hInstance: inst, lpszClassName: name, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), hIcon: icon, hIconSm: icon, ..Default::default() });
        }
    }
}
/// `r` in physical pixels.
pub fn create(class: PCWSTR, title: &str, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, r: Rect) -> Result<HWND> {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        CreateWindowExW(ex, class, &HSTRING::from(title), style, r.x as i32, r.y as i32, r.w as i32, r.h as i32, None, None, Some(inst), None)
    }
}
pub fn place(h: HWND, r: Rect, show: bool) {
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.x.round() as i32, r.y.round() as i32, r.w.round() as i32, r.h.round() as i32, SWP_NOACTIVATE | if show { SWP_SHOWWINDOW } else { SWP_NOZORDER });
    }
}
pub fn hide(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
    }
}

pub struct Overlay {
    pub hwnd: HWND,
    pub root: ContainerVisual,
    _target: DesktopWindowTarget,
}
impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
impl Overlay {
    pub fn new(ui: &Ui, hwnd: HWND) -> Result<Overlay> {
        unsafe {
            let c = &ui.gfx.compositor;
            let _target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let root = c.CreateContainerVisual()?;
            _target.SetRoot(&root)?;
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
            Ok(Overlay { hwnd, root, _target })
        }
    }
}

/// A screen: where it is, in physical pixels, and how large things are on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub area: Rect,
    pub scale: f32,
}
fn about(m: HMONITOR) -> MONITORINFO {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(m, &mut i);
    }
    i
}
fn area(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
/// All screens, the main one first and the others from left to right.
pub fn screens() -> Vec<Screen> {
    // To see how several look with only one at hand.
    #[cfg(debug_assertions)]
    if let Ok(t) = std::env::var("LUMEN_SCREENS") {
        // From a file they can come and go.
        let t = t.strip_prefix('@').map_or(t.clone(), |f| std::fs::read_to_string(f).unwrap().trim().into());
        return t.split(';').map(|s| s.split(',').map(|n| n.parse().unwrap()).collect::<Vec<f32>>()).map(|n| Screen { area: rect(n[0], n[1], n[2], n[3]), scale: n[4] }).collect();
    }
    unsafe extern "system" fn one(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
        (*(to.0 as *mut Vec<HMONITOR>)).push(m);
        BOOL(1)
    }
    let mut all: Vec<HMONITOR> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(one), LPARAM(&mut all as *mut _ as isize));
    }
    let mut out: Vec<(bool, Screen)> = all.into_iter().map(|m| {
        let (i, mut x, mut y) = (about(m), 96, 96);
        unsafe {
            let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(m, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut x, &mut y);
        }
        (i.dwFlags & 1 == 0, Screen { area: area(i.rcMonitor), scale: x as f32 / 96.0 })
    }).filter(|s| s.1.area.w > 0.0).collect();
    out.sort_by(|a, b| (a.0, a.1.area.x, a.1.area.y).partial_cmp(&(b.0, b.1.area.x, b.1.area.y)).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<Screen> = out.into_iter().map(|s| s.1).collect();
    if out.is_empty() {
        // For a moment while a laptop is opened or closed.
        unsafe { out.push(Screen { area: rect(0.0, 0.0, GetSystemMetrics(SM_CXSCREEN) as f32, GetSystemMetrics(SM_CYSCREEN) as f32), scale: windows::Win32::UI::HiDpi::GetDpiForSystem() as f32 / 96.0 }) };
    }
    out
}
/// The lower edge of what the taskbar leaves of a screen.
pub fn floor(s: &Screen) -> f32 {
    let m = unsafe { MonitorFromPoint(POINT { x: s.area.cx() as i32, y: s.area.cy() as i32 }, MONITOR_DEFAULTTONEAREST) };
    (about(m).rcWork.bottom as f32).clamp(s.area.y, s.area.bottom())
}
/// The screen a point is on, or the first.
pub fn screen_at(all: &[Screen], x: f32, y: f32) -> usize {
    all.iter().position(|s| s.area.contains(x, y)).unwrap_or(0)
}

/// Pictures of programs, the same for every screen.
#[derive(Default)]
struct Pics {
    icons: HashMap<String, Option<Rc<Bitmap>>>,
    /// Who loads pictures without holding up the drawing.
    fetch: Option<std::sync::mpsc::Sender<String>>,
}
/// Devices, colours and pictures for everything on one screen.
pub struct Ui {
    pub gfx: Rc<Gfx>,
    pub scale: f32,
    pub pal: Palette,
    pub style: Rc<GlassStyle>,
    /// In physical pixels.
    pub screen: Rect,
    pub glass_icons: bool,
    pub bend: bool,
    /// Off: plain, solid panels, for whoever does not like to look through them.
    pub glass: bool,
    pics: Rc<std::cell::RefCell<Pics>>,
}
pub const BLUE: Color = rgb(0x0a84ff);

/// Clear glass: far less tint than a panel for reading needs.
pub fn palette(dark: bool) -> Palette {
    let mut p = Palette::new(dark, BLUE, 0.5);
    if dark {
        p.tint = (rgb(0x3a3a44).alpha(0.30), rgb(0x101016).alpha(0.42));
        p.rim = Color::WHITE.alpha(0.38);
    } else {
        p.tint = (Color::WHITE.alpha(0.76), rgb(0xf0f2f8).alpha(0.66));
        p.rim = Color::WHITE.alpha(0.95);
    }
    p
}
/// For small coloured words: on dark glass the usual blue is too dark for them.
pub fn link(p: Palette) -> Color {
    if p.dark { p.accent.mix(Color::WHITE, 0.38) } else { p.accent }
}
pub fn system_dark() -> bool {
    sys::reg_u32(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") != Some(1)
}
/// Whether Windows' "Transparency effects" are on.
fn clear() -> bool {
    sys::reg_u32(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency") != Some(0)
}
fn style(gfx: &Rc<Gfx>, scale: f32, dark: bool, glass: bool) -> Result<Rc<GlassStyle>> {
    GlassStyle::new(gfx, if glass && clear() { Backdrop::Live } else { Backdrop::Solid }, scale, if dark { 0.75 } else { 0.42 }).map(Rc::new)
}

impl Ui {
    pub fn new(dark: bool, glass: bool, s: Screen) -> Result<Ui> {
        let gfx = Gfx::new()?;
        Ok(Ui { style: style(&gfx, s.scale, dark, glass)?, pal: palette(dark), gfx, scale: s.scale, screen: s.area, glass_icons: true, bend: true, glass, pics: Default::default() })
    }
    /// The same on another screen.
    pub fn on(&self, s: Screen) -> Result<Ui> {
        let style = if s.scale == self.scale { self.style.clone() } else { style(&self.gfx, s.scale, self.pal.dark, self.glass)? };
        Ok(Ui { gfx: self.gfx.clone(), scale: s.scale, pal: self.pal, style, screen: s.area, glass_icons: self.glass_icons, bend: self.bend, glass: self.glass, pics: self.pics.clone() })
    }
    pub fn fetch_with(&self, f: std::sync::mpsc::Sender<String>) {
        self.pics.borrow_mut().fetch = Some(f);
    }
    /// The transparency was switched since the glass was made.
    pub fn stale(&self) -> bool {
        (self.glass && clear()) != matches!(self.style.backdrop, Backdrop::Live)
    }
    pub fn theme(&mut self, dark: bool) -> Result<()> {
        self.pal = palette(dark);
        self.style = style(&self.gfx, self.scale, dark, self.glass)?;
        Ok(())
    }
    pub fn icon(&mut self, what: &str) -> Option<Rc<Bitmap>> {
        let mut all = self.pics.borrow_mut();
        if let Some(i) = all.icons.get(what) {
            return i.clone();
        }
        if all.icons.len() > 300 {
            all.icons.clear();
        }
        if let Some(f) = &all.fetch {
            let _ = f.send(what.into());
            all.icons.insert(what.into(), None);
            return None;
        }
        let i = sys::icon(what, 128).map(|p| Bitmap::new(p.w, p.h, p.bgra));
        all.icons.insert(what.into(), i.clone());
        i
    }
    pub fn got_icon(&mut self, what: String, p: Option<sys::Pixels>) {
        self.pics.borrow_mut().icons.insert(what, p.map(|p| Bitmap::new(p.w, p.h, p.bgra)));
    }
    /// Forget the pictures nobody needs at hand.
    pub fn keep(&mut self, need: impl Fn(&str) -> bool) {
        self.pics.borrow_mut().icons.retain(|k, _| need(k));
    }
    /// Turn the edge of a piece of glass into a lens, `h` DIPs high, if that is wanted.
    pub fn edge(&self, g: &Glass, h: f32) -> Result<()> {
        let live = matches!(self.style.backdrop, Backdrop::Live);
        // Nice to have, no reason to fail.
        g.bevel(if self.bend && live { 5.0 * self.scale } else { 0.0 }, h * self.scale).or_else(|_| g.bevel(0.0, 0.0))
    }
    /// The thick edge and the shine for a panel of `w`×`h` DIPs.
    pub fn lens(&self, g: &Glass, w: f32, h: f32) -> Result<()> {
        let (u, live) = (self.scale, matches!(self.style.backdrop, Backdrop::Live));
        g.lens(if self.bend && live { 5.0 * u } else { 0.0 }, (w * u, h * u)).or_else(|_| g.bevel(0.0, 0.0))
    }
    /// Colours for a piece of glass, with its shine.
    pub fn dress(&self, g: &Glass) -> Result<()> {
        g.style(&self.style, &self.pal)?;
        g.gloss(if !self.glass { 0.0 } else if self.pal.dark { 1.0 } else { 1.9 }, self.scale)
    }
    /// What makes it look like a lens rather than a sheet: light caught along the edges.
    pub fn shine(&self, p: &Painter, a: Rect, radius: f32) {
        if !self.glass {
            return;
        }
        let k = if self.pal.dark { 1.0 } else { 1.9 };
        let w = Color::WHITE;
        for (i, o) in [(1.0, 0.16), (2.0, 0.09), (3.5, 0.05), (5.5, 0.025)] {
            p.stroke(a.inset(i - 0.5, i - 0.5), radius - i, 1.4, w.alpha(o * k * 0.6));
        }
        p.fill_gradient(rect(a.x + 1.0, a.y + 1.0, a.w - 2.0, a.h * 0.46), radius, &[(0.0, w.alpha(0.13 * k)), (1.0, w.alpha(0.0))], false);
        p.fill_gradient(rect(a.x + radius, a.y + 0.6, a.w - radius * 2.0, 1.2), 0.6, &[(0.0, w.alpha(0.0)), (0.3, w.alpha(0.55)), (0.7, w.alpha(0.55)), (1.0, w.alpha(0.0))], true);
        p.fill_gradient(rect(a.x + radius, a.bottom() - 1.4, a.w - radius * 2.0, 0.9), 0.4, &[(0.0, w.alpha(0.0)), (0.5, w.alpha(0.30)), (1.0, w.alpha(0.0))], true);
    }
}

pub fn ts(size: f32, weight: u16, color: Color) -> TextStyle {
    TextStyle { size, weight, align: Align::Left, color, wrap: false }
}
pub fn tc(size: f32, weight: u16, color: Color) -> TextStyle {
    TextStyle { align: Align::Center, ..ts(size, weight, color) }
}
pub fn tr(size: f32, weight: u16, color: Color) -> TextStyle {
    TextStyle { align: Align::Right, ..ts(size, weight, color) }
}
pub fn bytes(b: u64) -> String {
    let m = b as f64 / 1048576.0;
    if m >= 1000.0 {
        format!("{:.1} GB", m / 1024.0)
    } else {
        format!("{m:.0} MB")
    }
}

// The Windows taskbar.

fn bars() -> Vec<HWND> {
    let mut out = vec![];
    unsafe {
        for c in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut at = None;
            while let Ok(h) = FindWindowExW(None, at, c, None) {
                if h.is_invalid() {
                    break;
                }
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                // The one in tray.rs is ours.
                if pid != std::process::id() {
                    out.push(h);
                }
                at = Some(h);
            }
        }
    }
    out
}
fn bar_state(set: Option<u32>) -> u32 {
    unsafe {
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or_default(), ..Default::default() };
        match set {
            Some(s) => {
                d.lParam = LPARAM(s as isize);
                SHAppBarMessage(ABM_SETSTATE, &mut d) as u32
            }
            None => SHAppBarMessage(ABM_GETSTATE, &mut d) as u32,
        }
    }
}
/// The name Windows knows the Store version by. `None` for a plain `Lumen.exe`.
pub fn family() -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
    let (mut b, mut n) = ([0u16; 256], 256u32);
    unsafe { GetCurrentPackageFamilyName(&mut n, Some(PWSTR(b.as_mut_ptr()))) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)]))
}
pub fn packaged() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| family().is_some())
}
/// What the Store version writes to AppData goes to a copy that only it sees. The guard runs
/// outside of it and would not find the note about the taskbar there, so both are told one folder.
pub fn settle() {
    let Some(f) = family() else { return };
    std::env::set_var("LUMEN_APP", format!("{f}!Lumen"));
    if std::env::var_os("LUMEN_HOME").is_none() {
        let d = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default());
        std::env::set_var("LUMEN_HOME", d.join("Packages").join(f).join("LocalState"));
    }
}
/// Starts Lumen once more. The Store version has to be started as an app, or it would no longer be one.
pub fn again(args: &[&str]) -> bool {
    use windows::Win32::System::Com::*;
    let Ok(me) = std::env::current_exe() else { return false };
    if let Some(id) = std::env::var("LUMEN_APP").ok().filter(|_| me.with_file_name("AppxManifest.xml").exists()) {
        let go = || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
            m.ActivateApplication(&HSTRING::from(id), &HSTRING::from(args.join(" ")), AO_NONE)
        };
        if go().is_ok() {
            return true;
        }
    }
    std::process::Command::new(me).args(args).spawn().is_ok()
}
pub fn data_dir() -> std::path::PathBuf {
    let d = std::path::PathBuf::from(std::env::var_os("LUMEN_HOME").unwrap_or_else(|| std::env::var_os("LOCALAPPDATA").unwrap_or_default()));
    let d = if std::env::var_os("LUMEN_HOME").is_some() { d } else { d.join("Lumen") };
    let _ = std::fs::create_dir_all(&d);
    d
}
fn note() -> std::path::PathBuf {
    data_dir().join("taskbar.txt")
}
/// Hides it, after writing down what it was like. Refuses when that cannot be written.
pub fn hide_taskbar() -> bool {
    if !note().exists() && std::fs::write(note(), bar_state(None).to_string()).is_err() {
        return false;
    }
    if bar_state(None) & ABS_AUTOHIDE == 0 {
        bar_state(Some(ABS_AUTOHIDE));
    }
    keep_hidden();
    true
}
/// Whether Explorer has got as far as showing its taskbar.
pub fn taskbar_ready() -> bool {
    bars().into_iter().any(|h| unsafe { IsWindowVisible(h).as_bool() })
}
pub fn keep_hidden() {
    for h in bars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}
pub fn restore_taskbar() {
    let Ok(was) = std::fs::read_to_string(note()) else { return };
    bar_state(Some(was.trim().parse().unwrap_or(0)));
    for h in bars() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
    let _ = std::fs::remove_file(note());
}
fn watched(pid: u32) -> HSTRING {
    HSTRING::from(format!("Local\\Lumen guard {pid}"))
}
/// Whether somebody looks after this process.
pub fn guarded(pid: u32) -> bool {
    use windows::Win32::System::Threading::*;
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &watched(pid)).map(|h| drop(CloseHandle(h))).is_ok() }
}
/// Starts the guard and returns when it is there. A helper starts it and leaves, so that ending
/// Lumen with everything it started does not end the guard as well.
pub fn call_guard() -> bool {
    let me = std::process::id();
    guarded(me) || std::env::current_exe().and_then(|e| std::process::Command::new(e).args(["--call-guard", &me.to_string()]).status()).is_ok_and(|s| s.success())
}
pub fn start_guard(pid: u32) -> bool {
    let Ok(mut g) = std::env::current_exe().and_then(|e| std::process::Command::new(e).args(["--guard", &pid.to_string()]).spawn()) else { return false };
    for _ in 0..300 {
        if guarded(pid) {
            return true;
        }
        if !matches!(g.try_wait(), Ok(None)) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}
/// Runs as a second process: when the first one is gone, for whatever reason, the taskbar comes
/// back. One that no longer answers is ended first.
pub fn guard(pid: u32) {
    use windows::Win32::System::Threading::*;
    let mut code = 0;
    let mut hung = false;
    unsafe {
        let Ok(_there) = CreateMutexW(None, false, &watched(pid)) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut silent = 0;
            while WaitForSingleObject(h, 2000) == WAIT_TIMEOUT {
                let home = FindWindowW(APP, w!("Lumen Home")).unwrap_or_default();
                let mut of = 0;
                GetWindowThreadProcessId(home, Some(&mut of));
                // Still starting, or already on its way out.
                if of != pid {
                    silent = 0;
                    continue;
                }
                let ok = SendMessageTimeoutW(home, WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, 2000, None).0 != 0;
                silent = if ok { 0 } else { silent + 1 };
                if silent == 4 {
                    hung = true;
                    let _ = TerminateProcess(h, 1);
                    WaitForSingleObject(h, 5000);
                    break;
                }
            }
            let _ = GetExitCodeProcess(h, &mut code);
            let _ = CloseHandle(h);
        }
    }
    restore_taskbar();
    // 1: ended by hand. The other: the person signs out.
    if hung || !matches!(code, 0 | 1 | 0x4001_0004) {
        let t = if hung { "Lumen stopped responding and was closed." } else { "Lumen stopped because of a problem." };
        let t = HSTRING::from(format!("{t}\n\nThe Windows taskbar is back. Open Lumen again?"));
        if unsafe { MessageBoxW(None, &t, w!("Lumen"), MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST) } == IDYES {
            again(&[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn points_and_screens() {
        // A laptop with a screen above and one to the left of it.
        let s = |x, y, w, h| Screen { area: rect(x, y, w, h), scale: 1.0 };
        let all = [s(0.0, 0.0, 2880.0, 1800.0), s(-1920.0, 0.0, 1920.0, 1080.0), s(200.0, -1440.0, 2560.0, 1440.0)];
        assert_eq!(screen_at(&all, 5.0, 5.0), 0);
        assert_eq!(screen_at(&all, -5.0, 5.0), 1);
        assert_eq!(screen_at(&all, 300.0, -5.0), 2);
        assert_eq!(screen_at(&all, 9000.0, 9000.0), 0);
    }
}
