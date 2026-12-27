//! The small icons of programs in the background, while the Windows taskbar that shows them is hidden.
//!
//! Programs hand their icons to whichever window is called `Shell_TrayWnd`. We put one in front of
//! Explorer's, take a note of what comes by, and pass everything on, so that Explorer still knows it
//! all when we are gone.
use crate::sys;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
pub struct Icon {
    pub hwnd: isize,
    uid: u32,
    guid: [u8; 16],
    call: u32,
    version: u32,
    hidden: bool,
    pub tip: String,
    pub pic: Option<(u32, Vec<u8>)>,
}
static REAL: AtomicIsize = AtomicIsize::new(0);
static OURS: AtomicIsize = AtomicIsize::new(0);
static NEW: AtomicBool = AtomicBool::new(false);
static ICONS: Mutex<Vec<Icon>> = Mutex::new(vec![]);
const SIZE: i32 = 40;

fn owner(h: isize) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(sys::hw(h), Some(&mut p)) };
    p
}
/// Explorer's own, never ours.
fn real() -> HWND {
    unsafe {
        let h = sys::hw(REAL.load(Relaxed));
        if IsWindow(Some(h)).as_bool() {
            return h;
        }
        let mut at = None;
        while let Ok(h) = FindWindowExW(None, at, w!("Shell_TrayWnd"), None) {
            if h.is_invalid() {
                break;
            }
            if owner(h.0 as isize) != std::process::id() {
                REAL.store(h.0 as isize, Relaxed);
                return h;
            }
            at = Some(h);
        }
        HWND::default()
    }
}

pub fn start() -> Result<()> {
    unsafe {
        if OURS.load(Relaxed) != 0 || real().is_invalid() {
            return Ok(());
        }
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("Shell_TrayWnd"), ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None)?;
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        OURS.store(h.0 as isize, Relaxed);
        raise();
        // Everybody shows their icon again when a taskbar appears.
        let m = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(0), LPARAM(0));
        Ok(())
    }
}
pub fn stop() {
    let h = OURS.swap(0, Relaxed);
    if h != 0 {
        unsafe {
            let _ = DestroyWindow(sys::hw(h));
        }
        ICONS.lock().unwrap().clear();
        NEW.store(true, Relaxed);
    }
}
/// Stay the first to be found, and forget icons whose program has gone.
pub fn raise() {
    let h = OURS.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = SetWindowPos(sys::hw(h), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
            let mut all = ICONS.lock().unwrap();
            let n = all.len();
            all.retain(|i| IsWindow(Some(sys::hw(i.hwnd))).as_bool());
            if all.len() != n {
                NEW.store(true, Relaxed);
            }
        }
    }
}
/// Do something for which Windows' own taskbar has to be the first to be found: what is asked of it
/// about free edges of the screen cannot be passed on.
pub fn aside(f: impl FnOnce()) {
    let h = OURS.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = SetWindowPos(sys::hw(h), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
    }
    f();
    raise();
}
/// The icons to show, if anything about them has changed.
pub fn news() -> Option<Vec<Icon>> {
    let explorer = owner(real().0 as isize);
    NEW.swap(false, Relaxed).then(|| ICONS.lock().unwrap().iter().filter(|i| !i.hidden && i.pic.is_some() && owner(i.hwnd) != explorer).cloned().collect())
}
pub fn click(i: &Icon, right: bool, double: bool, x: i32, y: i32) {
    unsafe {
        let h = sys::hw(i.hwnd);
        let _ = AllowSetForegroundWindow(owner(i.hwnd));
        let say = |m: u32| {
            let (w, l) = if i.version >= 4 { ((x as u16 as usize) | (y as u16 as usize) << 16, (m & 0xffff) as isize | (i.uid as isize & 0xffff) << 16) } else { (i.uid as usize, m as isize) };
            let _ = PostMessageW(Some(h), i.call, WPARAM(w), LPARAM(l));
        };
        if right {
            say(WM_RBUTTONDOWN);
            say(WM_RBUTTONUP);
            if i.version >= 3 {
                say(WM_CONTEXTMENU);
            }
        } else {
            say(if double { WM_LBUTTONDBLCLK } else { WM_LBUTTONDOWN });
            say(WM_LBUTTONUP);
            if i.version >= 3 && !double {
                say(WM_USER); // NIN_SELECT
            }
        }
    }
}

fn picture(icon: u32) -> Option<(u32, Vec<u8>)> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: SIZE, biHeight: -SIZE, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let b = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut out = None;
        if let Ok(b) = b {
            let old = SelectObject(dc, b.into());
            if DrawIconEx(dc, 0, 0, HICON(icon as i32 as isize as _), SIZE, SIZE, 0, None, DI_NORMAL).is_ok() {
                let _ = GdiFlush();
                let mut px = std::slice::from_raw_parts(bits as *const u8, (SIZE * SIZE * 4) as usize).to_vec();
                // Icons from long ago have no transparency of their own.
                if px.chunks_exact(4).all(|p| p[3] == 0) {
                    px.chunks_exact_mut(4).filter(|p| p[0] | p[1] | p[2] != 0).for_each(|p| p[3] = 255);
                }
                for p in px.chunks_exact_mut(4) {
                    (0..3).for_each(|i| p[i] = p[i].min(p[3]));
                }
                out = px.iter().any(|v| *v != 0).then_some((SIZE as u32, px));
            }
            SelectObject(dc, old);
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(dc);
        out
    }
}
/// What Shell_NotifyIcon sends: a mark, what to do, then the 32-bit form of NOTIFYICONDATAW.
fn note(d: &[u8]) {
    let n = |at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
    if d.len() < 296 || n(0) != 0x34753423 {
        return;
    }
    let (what, hwnd, uid, flags) = (n(4), n(12) as i32 as isize, n(16), n(20));
    let guid: [u8; 16] = if flags & 0x20 != 0 { d.get(944..960).and_then(|g| g.try_into().ok()).unwrap_or_default() } else { [0; 16] };
    let mut all = ICONS.lock().unwrap();
    let at = all.iter().position(|i| if guid != [0; 16] { i.guid == guid } else { i.hwnd == hwnd && i.uid == uid });
    match what {
        0 | 1 => {
            let at = match at {
                Some(a) => a,
                None if hwnd != 0 => {
                    all.push(Icon { hwnd, uid, guid, call: 0, version: 0, hidden: false, tip: String::new(), pic: None });
                    all.len() - 1
                }
                None => return,
            };
            let i = &mut all[at];
            if hwnd != 0 {
                (i.hwnd, i.uid) = (hwnd, uid);
            }
            if flags & 1 != 0 {
                i.call = n(24);
            }
            if flags & 2 != 0 {
                i.pic = picture(n(28));
            }
            if flags & 4 != 0 {
                let t: Vec<u16> = d[32..288].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                i.tip = sys::from_wide(&t).lines().next().unwrap_or("").to_string();
            }
            if flags & 8 != 0 && n(292) & 1 != 0 {
                i.hidden = n(288) & 1 != 0;
            }
        }
        2 => {
            if let Some(a) = at {
                all.remove(a);
            }
        }
        4 => {
            if let Some(a) = at {
                all[a].version = n(808);
            }
        }
        _ => return,
    }
    NEW.store(true, Relaxed);
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_COPYDATA {
        let c = &*(l.0 as *const COPYDATASTRUCT);
        if c.dwData == 1 && !c.lpData.is_null() {
            note(std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize));
        }
        let mut r = 0usize;
        let to = real();
        if !to.is_invalid() {
            SendMessageTimeoutW(to, m, w, l, SMTO_ABORTIFHUNG, 2000, Some(&mut r));
        }
        return LRESULT(r as isize);
    }
    if m == WM_COMMAND || (m >= WM_USER && m < 0xC000) {
        let _ = PostMessageW(Some(real()), m, w, l);
        return LRESULT(0);
    }
    DefWindowProcW(h, m, w, l)
}

#[cfg(test)]
mod tests {
    #[test]
    fn follows_an_icon() {
        let mut d = vec![0u8; 964];
        let mut put = |at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x34753423);
        put(12, 77);
        put(16, 5);
        put(20, 1 | 4);
        put(24, 0x401);
        d[32] = b'H';
        d[34] = b'i';
        super::note(&d);
        d[4] = 4;
        d[808] = 4;
        super::note(&d);
        {
            let all = super::ICONS.lock().unwrap();
            assert_eq!((all.len(), all[0].hwnd, all[0].uid, all[0].call, all[0].version, all[0].tip.as_str()), (1, 77, 5, 0x401, 4, "Hi"));
        }
        super::note(&d[..100]);
        d[4] = 2;
        super::note(&d);
        assert!(super::ICONS.lock().unwrap().is_empty());
    }
}
