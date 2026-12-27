//! Quick Look: Space on a file in Explorer or on the desktop shows what is in it.
use crate::film::{self, Film};
use crate::office;
use crate::sys::{self, Pixels};
use crate::win::*;
use smooth_compose::*;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::os::windows::fs::MetadataExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::UI::Composition::{CompositionStretch, SpriteVisual};
use windows_numerics::{Vector2, Vector3};
use windows::core::*;
use windows::Graphics::Imaging::*;
use windows::Storage::{StorageFile, Streams::*};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Time::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Body {
    Picture(Pixels),
    Text(Vec<String>),
    /// Paragraphs, and whether each is a heading; broken into lines when they are shown.
    Words(Vec<office::Para>),
    Sheet(office::Sheet),
    /// Nothing to see inside; its icon has to do.
    Plain(Option<Pixels>),
    /// A video without a picture to show before it starts, and its size.
    Film(u32, u32),
}
pub struct Found {
    pub path: String,
    name: String,
    info: Vec<String>,
    body: Body,
    video: bool,
}

// The key. Watched only while Explorer or the desktop is in front, on a thread that does nothing
// else, so that typing never waits.

static THREAD: AtomicU32 = AtomicU32::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);
static HELD: AtomicU32 = AtomicU32::new(0);
static TELL: std::sync::OnceLock<fn(u16)> = std::sync::OnceLock::new();

pub fn explorer(h: HWND) -> bool {
    matches!(sys::class(h).as_str(), "CabinetWClass" | "Progman" | "WorkerW")
}
/// Whether the keys go to a list of files, rather than to a name being typed.
unsafe fn in_list() -> bool {
    let h = GetForegroundWindow();
    let mut i = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    explorer(h) && GetGUIThreadInfo(GetWindowThreadProcessId(h, None), &mut i).is_ok() && matches!(sys::class(i.hwndFocus).as_str(), "DirectUIHWND" | "SysListView32")
}
unsafe extern "system" fn key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode;
        let down = w.0 as u32 == WM_KEYDOWN;
        if !down && HELD.load(Relaxed) == k {
            HELD.store(0, Relaxed);
            return LRESULT(1);
        }
        let shown = SHOWN.load(Relaxed);
        let ours = down && (k == VK_SPACE.0 as u32 || shown && k == VK_ESCAPE.0 as u32);
        let free = || [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().all(|k| GetAsyncKeyState(k.0 as i32) >= 0);
        if ours && free() && in_list() {
            // Holding it down repeats; once is enough.
            if HELD.swap(k, Relaxed) != k {
                TELL.get().inspect(|t| t(k as u16));
            }
            return LRESULT(1);
        }
        if down && shown && matches!(k, 0x21..=0x28 | 0x0D) {
            TELL.get().inspect(|t| t(k as u16));
        }
    }
    CallNextHookEx(None, code, w, l)
}
pub fn start(tell: fn(u16)) {
    let _ = TELL.set(tell);
    std::thread::spawn(|| unsafe {
        let mut m = MSG::default();
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        THREAD.store(GetCurrentThreadId(), Relaxed);
        let mut hook = None;
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if m.message == WM_APP {
                if m.wParam.0 == 1 && hook.is_none() {
                    hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), None, 0).ok();
                } else if m.wParam.0 == 0 {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    HELD.store(0, Relaxed);
                }
            }
        }
    });
}
pub fn watch(on: bool) {
    let t = THREAD.load(Relaxed);
    if t != 0 && ON.load(Relaxed) != on && unsafe { PostThreadMessageW(t, WM_APP, WPARAM(on as usize), LPARAM(0)).is_ok() } {
        ON.store(on, Relaxed);
    }
}

// What is selected, and what is in it. All of this may take a while, so it has a thread too.

/// The first selected file of the window in front.
fn selected() -> Option<String> {
    unsafe {
        let front = GetForegroundWindow();
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let browser = |d: IDispatch| -> Option<IShellBrowser> { d.cast::<IServiceProvider>().ok()?.QueryService(&SID_STopLevelBrowser).ok() };
        let b = if sys::class(front) == "CabinetWClass" {
            // Tabs share a window; the first of its tab windows is the one to be seen.
            let tab = FindWindowExW(Some(front), None, w!("ShellTabWindowClass"), None).ok();
            (0..all.Count().ok()?).find_map(|i| {
                let d = all.Item(&VARIANT::from(i)).ok()?;
                if d.cast::<IWebBrowserApp>().ok()?.HWND().ok()?.0 as isize != front.0 as isize {
                    return None;
                }
                let b = browser(d)?;
                (tab.is_none() || b.GetWindow().ok() == tab).then_some(b)
            })?
        } else {
            let mut h = 0;
            browser(all.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH).ok()?)?
        };
        let v: IFolderView2 = b.QueryActiveShellView().ok()?.cast().ok()?;
        let p = v.GetSelection(false).ok()?.GetItemAt(0).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty())
    }
}
/// What is selected now, unless it is `last`.
pub fn peek(last: Option<&str>, most: u32) -> Option<Found> {
    // Explorer says which tab a view is in only to a thread with an apartment of its own.
    let ask = std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let p = selected();
        CoUninitialize();
        p
    });
    let p = ask.join().ok()?.filter(|p| Some(p.as_str()) != last)?;
    Some(read(&p, most))
}
fn size(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} bytes"),
        1024..=1048575 => format!("{:.0} KB", n as f64 / 1024.0),
        _ if n < 1 << 30 => format!("{:.1} MB", n as f64 / 1048576.0),
        _ => format!("{:.2} GB", n as f64 / 1073741824.0),
    }
}
fn changed(t: u64) -> Option<String> {
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&f, &mut u).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &u, &mut l).ok()?;
    }
    Some(crate::cal::date(l.wYear as i32, l.wMonth as u32, l.wDay as u32, w!("d MMM yyyy")))
}
fn kind(path: &str) -> String {
    let mut i = SHFILEINFOW::default();
    unsafe {
        SHGetFileInfoW(&HSTRING::from(path), Default::default(), Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME);
    }
    sys::from_wide(&i.szTypeName)
}
fn read(path: &str, most: u32) -> Found {
    let p = std::path::Path::new(path);
    let name = p.file_name().map_or(path.into(), |n| n.to_string_lossy().into_owned());
    let mut info = vec![kind(path)];
    let meta = std::fs::metadata(p).ok();
    let dir = meta.as_ref().is_some_and(|m| m.is_dir());
    if dir {
        if let Ok(d) = std::fs::read_dir(p) {
            let n = d.take(10_000).count();
            info.push(if n == 1 { "1 item".into() } else { format!("{n} items") });
        }
    } else if let Some(m) = &meta {
        info.push(size(m.len()));
    }
    info.extend(meta.as_ref().and_then(|m| changed(m.last_write_time())));
    // Files that are only in the cloud would have to be fetched first; leave that to their owner.
    let here = meta.as_ref().is_some_and(|m| m.file_attributes() & (0x400000 | 0x1000) == 0);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let body = (|| {
        if dir || !here {
            return None;
        }
        match ext.as_str() {
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "ico" | "jfif" | "avif" => {
                if let Ok((px, w, h)) = open(path).and_then(|f| decode(&f, most)) {
                    info.insert(1, format!("{w} × {h}"));
                    return Some(Body::Picture(px));
                }
            }
            "pdf" => {
                if let Ok((px, n)) = pdf(path, most) {
                    info.insert(1, if n == 1 { "1 page".into() } else { format!("{n} pages") });
                    return Some(Body::Picture(px));
                }
            }
            "docx" | "docm" | "dotx" | "doc" | "rtf" => {
                if let Some(t) = office::word(path).or_else(|| office::old(path)) {
                    return Some(Body::Words(t));
                }
            }
            "xlsx" | "xlsm" => {
                if let Some(s) = office::excel(path) {
                    if s.sheets > 1 {
                        info.insert(1, format!("{} sheets", s.sheets));
                    }
                    return Some(Body::Sheet(s));
                }
            }
            "xls" => {
                if let Some(t) = office::old(path) {
                    info.insert(1, "Words only, without the numbers".into());
                    return Some(Body::Words(t));
                }
            }
            "exe" | "lnk" | "url" | "zip" | "dll" | "msi" => return None,
            "txt" | "md" | "csv" | "json" | "html" | "xml" | "log" | "ini" | "svg" => {
                if let Some(t) = text(p) {
                    return Some(Body::Text(t));
                }
            }
            _ => {}
        }
        // Videos, documents and whatever else Explorer has a picture of.
        sys::picture(path, most as i32, SIIGBF_THUMBNAILONLY).map(Body::Picture).or_else(|| text(p).map(Body::Text))
    })();
    Found { path: path.into(), video: here && !dir && film::is(&ext), name, info: info.into_iter().filter(|i| !i.is_empty()).collect(), body: body.unwrap_or_else(|| Body::Plain(sys::icon(path, 256))) }
}
fn open(path: &str) -> Result<IRandomAccessStream> {
    StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?.OpenReadAsync()?.join()?.cast()
}
/// The picture no larger than `most` either way, and how large it really is.
pub fn decode(s: &IRandomAccessStream, most: u32) -> Result<(Pixels, u32, u32)> {
    let d = BitmapDecoder::CreateAsync(s)?.join()?;
    let (w, h) = (d.PixelWidth()?, d.PixelHeight()?);
    let k = (most as f64 / w.max(h).max(1) as f64).min(1.0);
    let t = BitmapTransform::new()?;
    t.SetScaledWidth(((w as f64 * k) as u32).max(1))?;
    t.SetScaledHeight(((h as f64 * k) as u32).max(1))?;
    t.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let px = d.GetPixelDataTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied, &t, ExifOrientationMode::RespectExifOrientation, ColorManagementMode::ColorManageToSRgb)?.join()?.DetachPixelData()?;
    // Photos taken on their side come out turned.
    let (rw, rh) = (d.OrientedPixelWidth()?, d.OrientedPixelHeight()?);
    let (mut a, mut b) = (t.ScaledWidth()?, t.ScaledHeight()?);
    if (rw, rh) != (w, h) {
        std::mem::swap(&mut a, &mut b);
    }
    if px.len() != (a * b * 4) as usize {
        return Err(E_UNEXPECTED.into());
    }
    Ok((Pixels { w: a, h: b, bgra: px.to_vec() }, rw, rh))
}
/// The first page, and how many there are.
fn pdf(path: &str, most: u32) -> Result<(Pixels, u32)> {
    use windows::Data::Pdf::*;
    let d = PdfDocument::LoadFromFileAsync(&StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?)?.join()?;
    let p = d.GetPage(0)?;
    let s = p.Size()?;
    let o = PdfPageRenderOptions::new()?;
    let k = most as f32 / s.Width.max(s.Height).max(1.0);
    o.SetDestinationWidth((s.Width * k) as u32)?;
    o.SetDestinationHeight((s.Height * k) as u32)?;
    let to = InMemoryRandomAccessStream::new()?;
    p.RenderWithOptionsToStreamAsync(&to, &o)?.join()?;
    Ok((decode(&to.cast()?, most)?.0, d.PageCount()?))
}
/// The beginning of a file, if it is text at all.
fn text(p: &std::path::Path) -> Option<Vec<String>> {
    use std::io::Read;
    let mut b = vec![];
    std::fs::File::open(p).ok()?.take(48 * 1024).read_to_end(&mut b).ok()?;
    lines(&b)
}
fn lines(b: &[u8]) -> Option<Vec<String>> {
    let s = if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    } else if b.contains(&0) {
        return None;
    } else {
        String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)).into_owned()
    };
    Some(s.lines().take(200).map(|l| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(300).collect()).collect())
}

const EDGE: f32 = 40.0;
const HEAD: f32 = 44.0;
const FOOT: f32 = 36.0;
/// The controls of a video.
const BAR: f32 = 38.0;
const LINE: f32 = 19.0;
/// A line of a document, and a row of a sheet.
const TALL: f32 = 22.0;
const CELL: f32 = 24.0;

/// Paragraphs as lines no wider than `w`.
fn broken(ui: &Ui, all: &[office::Para], w: f32) -> Result<Vec<office::Para>> {
    let mut out = vec![];
    ui.gfx.offscreen(1, 1, 1.0, |p| {
        for (t, head) in all {
            let size = |c: char| p.measure(c.encode_utf8(&mut [0; 4]), if *head { 16.0 } else { 14.0 }, if *head { 600 } else { 400 });
            let (mut line, mut long) = (String::new(), 0.0);
            for word in t.split_inclusive(' ') {
                let n: f32 = word.chars().map(|c| if c == ' ' { 3.9 } else { size(c) }).sum();
                if long + n > w && !line.is_empty() {
                    out.push((std::mem::take(&mut line), *head));
                    long = 0.0;
                }
                line += word;
                long += n;
            }
            out.push((line, *head));
        }
    })?;
    Ok(out)
}
fn grid(p: &Painter, s: &office::Sheet, b: Rect, scroll: usize, pal: &smooth_shapes::color::Palette) {
    let ink = |c: Color, a: f32| c.alpha(c.a * a);
    p.text(&s.name, rect(b.x + 14.0, b.y, b.w - 28.0, 28.0), ts(12.5, 600, pal.dim));
    let b = rect(b.x, b.y + 28.0, b.w, b.h - 28.0);
    let cols = s.rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        p.text("Empty sheet", b, tc(13.0, 400, pal.dim));
        return;
    }
    // As wide as what they hold in the first rows, within reason.
    let mut x = b.x + 40.0;
    let shown = (b.h / CELL) as usize + 1;
    for c in 0..cols {
        let of = || s.rows.iter().skip(scroll).take(shown).enumerate().filter_map(move |(i, r)| r.get(c).map(|v| (i, v)));
        let w = s.rows.iter().take(40).filter_map(|r| r.get(c)).map(|v| p.measure(&v.0.chars().take(40).collect::<String>(), 12.5, 400)).fold(36.0, f32::max).min(240.0) + 22.0;
        if x > b.right() {
            break;
        }
        for (i, (t, number)) in of() {
            let r = rect(x + 10.0, b.y + i as f32 * CELL, w - 20.0, CELL);
            let st = ts(12.5, 400, pal.text);
            p.text(t, r, if *number { TextStyle { align: Align::Right, ..st } } else { st });
        }
        p.fill(rect(x, b.y, 1.0, b.h), 0.0, ink(pal.text, 0.08));
        x += w;
    }
    for i in 0..shown.min(s.rows.len().saturating_sub(scroll)) {
        let y = b.y + i as f32 * CELL;
        p.fill(rect(b.x, y, b.w, 1.0), 0.0, ink(pal.text, 0.08));
        p.text(&(scroll + i + 1).to_string(), rect(b.x, y, 40.0, CELL), tc(11.0, 400, pal.faint));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Close,
    Open,
    Play,
    Seek,
    Sound,
    Screen,
}
pub struct Look {
    over: Overlay,
    glass: Glass,
    page: Layer,
    pub shown: bool,
    /// Asked for, and not called off since.
    pub wanted: bool,
    found: Option<(Found, Option<Rc<Bitmap>>)>,
    size: (f32, f32),
    scroll: usize,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    film: Option<Film>,
    /// Where the video plays, over the picture that was there before it.
    reel: SpriteVisual,
    bar: Layer,
    /// What the controls show: place, second, playing, silent, hover.
    drawn: Option<(i32, u64, bool, bool, Option<Hit>)>,
    /// Where the video is being dragged to, and where it was last sent and when.
    drag: Option<(f64, f64, Instant)>,
    /// Stays for the next video.
    silent: bool,
}
impl Look {
    pub fn new(ui: &Ui) -> Result<Look> {
        let r = rect(0.0, 0.0, 400.0, 300.0);
        let over = Overlay::new(ui, create(APP, "Lumen Quick Look", LAYER, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        let reel = ui.gfx.compositor.CreateSpriteVisual()?;
        glass.content.Children()?.InsertAtTop(&reel)?;
        let bar = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&bar.visual)?;
        Ok(Look { film: None, reel, bar, drawn: None, drag: None, silent: false, over, glass, page, shown: false, wanted: false, found: None, size: (0.0, 0.0), scroll: 0, hits: vec![], hover: None })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn path(&self) -> Option<String> {
        self.found.as_ref().map(|f| f.0.path.clone())
    }
    /// The longest side a picture can have, in pixels.
    pub fn most(ui: &Ui) -> u32 {
        (ui.screen.w.max(ui.screen.h) * 0.66) as u32
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        ui.dress(&self.glass)?;
        if self.shown { self.paint(ui) } else { Ok(()) }
    }
    pub fn show(&mut self, ui: &Ui, mut f: Found) -> Result<()> {
        // Two questions close together get the same answer twice.
        if !self.wanted || self.shown && self.found.as_ref().is_some_and(|o| o.0.path == f.path) {
            return Ok(());
        }
        let u = ui.scale;
        let pic = match &mut f.body {
            Body::Picture(p) | Body::Plain(Some(p)) => Some(Bitmap::new(p.w, p.h, std::mem::take(&mut p.bgra))),
            _ => None,
        };
        let wide = (ui.screen.w / u * 0.5).clamp(420.0, 820.0);
        if let Body::Words(t) = &mut f.body {
            *t = broken(ui, t, wide - 48.0)?;
        }
        self.unreel()?;
        let video = f.video.then(|| f.path.clone());
        self.found = Some((f, pic));
        self.scroll = 0;
        self.hover = None;
        self.lay(ui)?;
        if let Some(p) = video {
            Film::open(p, |p, f| crate::send(crate::Msg::Film(p, f)));
        }
        Ok(())
    }
    /// Give the window the size of what it shows.
    fn lay(&mut self, ui: &Ui) -> Result<()> {
        let Some((f, pic)) = &self.found else { return Ok(()) };
        let u = ui.scale;
        let (sw, sh) = (ui.screen.w / u, ui.screen.h / u);
        let wide = (sw * 0.5).clamp(420.0, 820.0);
        let fit = |w: f32, h: f32| {
            let k = (sw * 0.66 / w).min(sh * 0.68 / h).min(1.0);
            (w * k, h * k)
        };
        let inner = match (&f.body, pic) {
            (Body::Film(w, h), _) => fit(*w as f32 / u, *h as f32 / u),
            (Body::Picture(_), Some(b)) => fit(b.w as f32 / u, b.h as f32 / u),
            (Body::Words(t), _) => (wide, (t.len() as f32 * TALL + 32.0).clamp(120.0, sh * 0.66)),
            (Body::Sheet(s), _) => (sw * 0.6, (s.rows.len() as f32 * CELL + 52.0).clamp(140.0, sh * 0.62)),
            (Body::Text(t), _) => (wide, (t.len() as f32 * LINE + 24.0).clamp(120.0, sh * 0.62)),
            _ => (440.0, 150.0),
        };
        self.size = (inner.0.max(360.0) + 24.0, inner.1.max(80.0) + HEAD + FOOT + if f.video { BAR } else { 0.0 });
        let (w, h) = ((self.size.0 + EDGE * 2.0) * u, (self.size.1 + EDGE * 2.0) * u);
        self.glass.resize_overlay(w, h)?;
        self.glass.move_to(Shape { rect: rect(EDGE, EDGE, self.size.0, self.size.1).scale(u), radius: 22.0 * u }, None)?;
        ui.lens(&self.glass, self.size.0, self.size.1)?;
        self.paint(ui)?;
        place(self.over.hwnd, rect(ui.screen.x + (ui.screen.w - w) / 2.0, ui.screen.y + (ui.screen.h - h) / 2.0, w, h), true);
        if !self.shown {
            self.shown = true;
            SHOWN.store(true, Relaxed);
            self.glass.pop_in((w / 2.0, h / 2.0), Duration::from_millis(160))?;
        }
        Ok(())
    }
    pub fn close(&mut self) -> Result<()> {
        self.wanted = false;
        SHOWN.store(false, Relaxed);
        if self.shown {
            self.shown = false;
            self.glass.hide()?;
            hide(self.over.hwnd);
            self.page.paint(1.0, 1.0, 1.0, |_| {})?;
        }
        self.unreel()?;
        // A large picture is not worth keeping.
        self.found = None;
        Ok(())
    }
    fn unreel(&mut self) -> Result<()> {
        self.let_go()?;
        self.film = None;
        self.drawn = None;
        self.reel.SetIsVisible(false)?;
        self.reel.SetBrush(None)?;
        self.bar.visual.SetIsVisible(false)
    }
    /// A video is ready, or cannot be played.
    pub fn film(&mut self, ui: &Ui, path: String, film: Option<Film>) -> Result<()> {
        let Some((f, pic)) = self.found.as_mut().filter(|f| self.shown && f.0.video && f.0.path == path) else { return Ok(()) };
        let Some(mut film) = film else {
            f.video = false;
            f.info.push("Windows can't play this one".into());
            return self.lay(ui);
        };
        let shape = |w: u32, h: u32| w as f32 / h.max(1) as f32;
        let (w, h) = film.size;
        if !matches!((&f.body, pic), (Body::Picture(_), Some(p)) if (shape(p.w, p.h) / shape(w, h) - 1.0).abs() < 0.04) {
            f.body = Body::Film(w, h);
            self.lay(ui)?;
        }
        let u = ui.scale;
        let b = self.screen();
        let k = (b.w / w as f32).min(b.h / h as f32).min(1.0 / u);
        let b = b.center(w as f32 * k, h as f32 * k).scale(u);
        let (x, y, bw, bh) = (b.x.round(), b.y.round(), b.w.round(), b.h.round());
        let c = &ui.gfx.compositor;
        let brush = c.CreateSurfaceBrushWithSurface(&film.surface(c, bw, bh)?)?;
        brush.SetStretch(CompositionStretch::Uniform)?;
        let size = Vector2 { X: bw, Y: bh };
        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.SetSize(size)?;
        geo.SetCornerRadius(Vector2 { X: 8.0 * u, Y: 8.0 * u })?;
        self.reel.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        self.reel.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        self.reel.SetSize(size)?;
        self.reel.SetBrush(&brush)?;
        self.reel.SetIsVisible(true)?;
        film.mute(self.silent)?;
        film.play()?;
        self.film = Some(film);
        self.paint(ui)
    }
    /// Where the picture is.
    fn screen(&self) -> Rect {
        let bar = if self.found.as_ref().is_some_and(|f| f.0.video) { BAR } else { 0.0 };
        rect(EDGE + 12.0, EDGE + HEAD, self.size.0 - 24.0, self.size.1 - HEAD - FOOT - bar)
    }
    /// The controls: play, the line, the sound.
    fn parts(&self) -> [(Rect, Hit); 3] {
        let y = EDGE + self.size.1 - FOOT - BAR + 4.0;
        let (l, r) = (EDGE + 12.0, EDGE + self.size.0 - 12.0);
        [(rect(l, y, 34.0, 34.0), Hit::Play), (rect(l + 88.0, y, r - l - 176.0, 34.0), Hit::Seek), (rect(r - 34.0, y, 34.0, 34.0), Hit::Sound)]
    }
    /// Move the line along; false once there is no video.
    pub fn tick(&mut self, ui: &Ui) -> Result<bool> {
        let Some(f) = &self.film else { return Ok(false) };
        let u = ui.scale;
        let at = self.drag.map_or_else(|| f.at(), |d| d.0);
        let (playing, silent, hover, dragged) = (f.playing(), self.silent, self.hover, self.drag.is_some());
        let part = if f.length > 0.0 { (at / f.length).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let [play, line, sound] = self.parts().map(|p| p.0);
        let now = Some(((part * line.w * u) as i32, at as u64, playing, silent, hover));
        if now == self.drawn && !self.bar.stale() {
            return Ok(true);
        }
        self.drawn = now;
        let (top, pal, length) = (play.y - 4.0, ui.pal, f.length);
        self.bar.visual.SetOffset(Vector3 { X: (EDGE * u).round(), Y: (top * u).round(), Z: 0.0 })?;
        self.bar.paint(self.size.0, BAR, u, |p| {
            let here = |r: Rect| rect(r.x - EDGE, r.y - top, r.w, r.h);
            for (r, hit, icon) in [(play, Hit::Play, if playing { '\u{E769}' } else { '\u{E768}' }), (sound, Hit::Sound, if silent { '\u{E74F}' } else { '\u{E767}' })] {
                let r = here(r);
                if hover == Some(hit) {
                    p.circle(r.cx(), r.cy(), 15.0, pal.text.alpha(0.12));
                }
                p.icon(icon, r, 14.0, pal.text);
            }
            let l = here(line);
            p.text(&film::clock(at), rect(l.x - 54.0, l.y, 46.0, l.h), tc(11.5, 400, pal.dim));
            if length > 0.0 {
                p.text(&film::clock(length), rect(l.right() + 8.0, l.y, 46.0, l.h), tc(11.5, 400, pal.dim));
            }
            let t = rect(l.x, l.cy() - 2.0, l.w, 4.0);
            p.fill(t, 2.0, pal.text.alpha(0.18));
            p.fill(rect(t.x, t.y, t.w * part, t.h), 2.0, pal.text.alpha(0.85));
            p.circle(t.x + t.w * part, l.cy(), if hover == Some(Hit::Seek) || dragged { 7.0 } else { 5.0 }, pal.text);
        })?;
        self.bar.visual.SetIsVisible(true)?;
        Ok(true)
    }
    fn seek(&mut self, ui: &Ui, x: f32) -> Result<()> {
        let line = self.parts()[1].0;
        let Some(f) = &self.film else { return Ok(()) };
        let to = ((x - line.x) / line.w).clamp(0.0, 1.0) as f64 * f.length;
        // Every place on the way would be too much to ask.
        let (sent, at) = match self.drag.filter(|d| d.2.elapsed() < Duration::from_millis(80)) {
            Some((_, sent, at)) => (sent, at),
            None => {
                f.seek(to)?;
                (to, Instant::now())
            }
        };
        self.drag = Some((to, sent, at));
        self.tick(ui).map(|_| ())
    }
    pub fn press(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        self.moved(ui, x, y)?;
        if self.hover == Some(Hit::Seek) && self.film.as_ref().is_some_and(|f| f.length > 0.0) {
            self.seek(ui, x)?;
            unsafe {
                SetCapture(self.over.hwnd);
            }
        }
        Ok(())
    }
    /// The end of a drag, also when something else ends it.
    pub fn let_go(&mut self) -> Result<()> {
        if let Some((to, sent, _)) = self.drag.take() {
            // Asking for the same place again would call off the picture that is on its way.
            if let Some(f) = self.film.as_ref().filter(|_| to != sent) {
                f.seek(to)?;
            }
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        Ok(())
    }
    fn paint(&mut self, ui: &Ui) -> Result<()> {
        let b = self.screen();
        let Some((f, pic)) = &self.found else { return Ok(()) };
        let (pal, hover, scroll) = (ui.pal, self.hover, self.scroll);
        let (w, h) = self.size;
        let mut hits = vec![];
        self.page.paint(w + EDGE * 2.0, h + EDGE * 2.0, ui.scale, |p| {
            let a = rect(EDGE, EDGE, w, h);
            let c = rect(a.x + 12.0, a.y + 9.0, 26.0, 26.0);
            p.circle(c.cx(), c.cy(), 13.0, pal.text.alpha(if hover == Some(Hit::Close) { 0.24 } else { 0.12 }));
            p.icon('\u{E711}', c, 10.0, pal.text);
            hits.push((c, Hit::Close));
            let o = rect(a.right() - 82.0, a.y + 9.0, 70.0, 26.0);
            p.fill(o, 13.0, pal.text.alpha(if hover == Some(Hit::Open) { 0.24 } else { 0.12 }));
            p.text("Open", o, tc(12.5, 600, pal.text));
            hits.push((o, Hit::Open));
            p.text(&f.name, rect(a.x + 90.0, a.y, a.w - 180.0, HEAD), tc(14.0, 600, pal.text));
            match (&f.body, pic) {
                (Body::Picture(_), Some(i)) => {
                    let k = (b.w / (i.w as f32 / ui.scale)).min(b.h / (i.h as f32 / ui.scale)).min(1.0);
                    p.image(i, b.center(i.w as f32 / ui.scale * k, i.h as f32 / ui.scale * k), 8.0, 1.0);
                }
                (Body::Text(t), _) => {
                    p.fill(b, 12.0, pal.card);
                    p.clip(b.inset(0.0, 8.0));
                    if t.is_empty() {
                        p.text("Empty file", b, tc(13.0, 400, pal.dim));
                    }
                    for (i, l) in t.iter().skip(scroll).take((b.h / LINE) as usize + 1).enumerate() {
                        p.text(l, rect(b.x + 14.0, b.y + 12.0 + i as f32 * LINE, b.w - 28.0, LINE), ts(12.5, 400, pal.text));
                    }
                    p.unclip();
                }
                (Body::Words(t), _) => {
                    p.fill(b, 12.0, pal.card);
                    p.clip(b.inset(0.0, 8.0));
                    for (i, (l, head)) in t.iter().skip(scroll).take((b.h / TALL) as usize + 1).enumerate() {
                        let r = rect(b.x + 24.0, b.y + 16.0 + i as f32 * TALL, b.w - 40.0, TALL);
                        p.text(l, r, if *head { ts(16.0, 600, pal.text) } else { ts(14.0, 400, pal.text) });
                    }
                    p.unclip();
                }
                (Body::Sheet(s), _) => {
                    p.fill(b, 12.0, pal.card);
                    p.clip(b);
                    grid(p, s, b, scroll, &pal);
                    p.unclip();
                }
                (Body::Film(..), _) => {}
                _ => {
                    if let Some(i) = pic {
                        p.image_fit(i, b.center(112.0, 112.0), 1.0);
                    }
                }
            }
            p.text(&f.info.join("   ·   "), rect(a.x + 16.0, a.bottom() - FOOT, a.w - 32.0, FOOT), tc(12.0, 400, pal.dim));
        })?;
        if self.film.is_some() {
            hits.extend(self.parts());
            hits.push((b, Hit::Screen));
        }
        self.hits = hits;
        self.drawn = None;
        self.tick(ui).map(|_| ())
    }
    pub fn moved(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        if self.drag.is_some() {
            return if (x, y) == (-1.0, -1.0) { Ok(()) } else { self.seek(ui, x) };
        }
        let h = self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1);
        if h != self.hover {
            // The controls are painted on their own.
            let whole = [h, self.hover].iter().any(|h| matches!(h, Some(Hit::Close | Hit::Open)));
            self.hover = h;
            if whole {
                self.paint(ui)?;
            } else {
                self.tick(ui)?;
            }
        }
        Ok(())
    }
    /// Scroll by some lines, up when more than 0.
    pub fn wheel(&mut self, ui: &Ui, by: i32) -> Result<()> {
        let Some((f, _)) = &self.found else { return Ok(()) };
        let room = self.size.1 - HEAD - FOOT;
        let (n, fit) = match &f.body {
            Body::Text(t) => (t.len(), (room - 24.0) / LINE),
            Body::Words(t) => (t.len(), (room - 32.0) / TALL),
            Body::Sheet(s) => (s.rows.len(), (room - 28.0) / CELL),
            _ => return Ok(()),
        };
        let to = (self.scroll as i32 - by).clamp(0, n.saturating_sub(fit as usize) as i32) as usize;
        if to != self.scroll {
            self.scroll = to;
            self.paint(ui)?;
        }
        Ok(())
    }
    pub fn click(&mut self, ui: &Ui, x: f32, y: f32) -> Result<Do> {
        if self.drag.is_some() {
            self.let_go()?;
            return Ok(Do::Nothing);
        }
        self.moved(ui, x, y)?;
        let path = self.path();
        match self.hover {
            Some(Hit::Close) => self.close()?,
            Some(Hit::Open) => {
                self.close()?;
                return Ok(path.map_or(Do::Nothing, Do::Open));
            }
            Some(Hit::Play | Hit::Screen) => {
                if let Some(f) = &self.film {
                    if f.playing() { f.pause()? } else { f.play()? }
                }
            }
            Some(Hit::Sound) => {
                self.silent = !self.silent;
                if let Some(f) = &self.film {
                    f.mute(self.silent)?;
                }
                self.tick(ui)?;
            }
            Some(Hit::Seek) | None => {}
        }
        Ok(Do::Nothing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Needs an Explorer window in front with something selected.
    #[test]
    #[ignore]
    fn looks() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let none = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), None, 0);
            let own = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), Some(windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap().into()), 0);
            println!("hook without module {none:?}, with {own:?}");
            for h in [none, own].into_iter().flatten() {
                let _ = UnhookWindowsHookEx(h);
            }
            println!("in list {}", in_list());
        }
        let t = std::time::Instant::now();
        if let Some(f) = peek(None, 1900) {
            let b = match &f.body {
                Body::Picture(p) => format!("picture {}x{}", p.w, p.h),
                Body::Text(t) => format!("text {} lines", t.len()),
                Body::Words(t) => format!("words {}", t.len()),
                Body::Sheet(s) => format!("sheet {} rows {}", s.name, s.rows.len()),
                Body::Film(..) => "film".into(),
                Body::Plain(p) => format!("icon {}", p.is_some()),
            };
            println!("{} {:?} {b} in {:?}", f.name, f.info, t.elapsed());
        }
    }
    #[test]
    fn reads_text() {
        assert_eq!(lines(b"\xEF\xBB\xBFone\r\n\ttwo"), Some(vec!["one".into(), "    two".into()]));
        assert_eq!(lines(b"\xFF\xFEa\0b\0"), Some(vec!["ab".into()]));
        assert_eq!(lines(b"PK\x03\x04\0\0"), None);
        assert_eq!(lines(b""), Some(vec![]));
        assert_eq!([size(5), size(2048), size(5 << 20)], ["5 bytes", "2 KB", "5.0 MB"]);
    }
}
