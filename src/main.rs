//! Lumen: a menu bar, a glass dock, a search field and a task manager in one program.
#![windows_subsystem = "windows"]
mod bar;
mod batt;
mod play;
mod cal;
mod calc;
mod ctl;
mod dock;
mod film;
mod look;
mod menu;
mod office;
mod pad;
mod panel;
mod spot;
mod swipe;
mod sys;
mod tasks;
mod tray;
mod win;

use bar::Part;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use sys::App;
use win::*;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Config {
    pins: Option<Vec<(String, String)>>,
    /// Windows' taskbar stays beside Lumen. Settings from before 0.3.2 had it the other way round.
    keep_taskbar: bool,
    auto_hide: bool,
    hide_bar: bool,
    plain_icons: bool,
    flat_glass: bool,
    no_glass: bool,
    no_look: bool,
    /// 0: like Windows, 1: dark, 2: light.
    theme: u8,
    uses: HashMap<String, u32>,
}
impl Config {
    fn load() -> Config {
        std::fs::read_to_string(data_dir().join("config.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    fn save(&self) {
        let to = data_dir().join("config.json");
        let new = to.with_extension("new");
        if let Ok(t) = serde_json::to_string_pretty(self) {
            if std::fs::write(&new, t).is_ok() {
                let _ = std::fs::rename(new, to);
            }
        }
    }
    fn dark(&self) -> bool {
        match self.theme {
            1 => true,
            2 => false,
            _ => system_dark(),
        }
    }
}

/// From other threads to the one that draws.
enum Msg {
    Apps(Vec<App>),
    Files(u64, String, Vec<(String, String)>),
    Status(Option<(u8, bool)>, Option<u8>),
    /// Who uses the microphone, who the camera, and whether notifications are held back.
    Uses(Vec<String>, Vec<String>, bool),
    Controls(ctl::State),
    /// This computer's battery and those of what is connected.
    Cells(Vec<batt::Cell>),
    /// Everything that plays or is paused.
    Songs(Vec<play::Song>),
    Notes(std::collections::BTreeMap<String, u32>),
    /// The windows, and if asked for the programs and which of them run.
    Look(Vec<sys::Win>, Option<(Vec<sys::Group>, Vec<String>)>),
    Icon(String, Option<sys::Pixels>),
    /// A key for Quick Look, and what it found.
    Key(u16),
    Found(look::Found),
    /// A video that Quick Look asked for, if it can be played.
    Film(String, Option<film::Film>),
}
/// To the thread that looks at windows and programs.
enum Ask {
    Windows,
    All,
    /// Programs, for somebody who waits.
    Now(Sender<Vec<sys::Group>>),
}
fn looker(mut s: sys::Sampler) -> Sender<Ask> {
    let (to, r) = channel();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        while let Ok(first) = r.recv() {
            // Several questions at once get one answer.
            let (mut all, mut wait) = (false, vec![]);
            for a in std::iter::once(first).chain(r.try_iter()) {
                match a {
                    Ask::Windows => {}
                    Ask::All => all = true,
                    Ask::Now(w) => wait.push(w),
                }
            }
            if all || !wait.is_empty() {
                let g = s.groups();
                for w in wait {
                    let _ = w.send(g.clone());
                }
                send(Msg::Look(s.wins.clone(), Some((g, s.alive.clone()))));
            } else {
                send(Msg::Look(sys::windows(&mut s.who), None));
            }
        }
    });
    to
}
/// Finds out what is in the selected file.
fn peeker() -> Sender<(Option<String>, u32)> {
    let (to, r) = channel::<(Option<String>, u32)>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        while let Ok(first) = r.recv() {
            // While a key repeats only the latest file matters.
            let (last, most) = r.try_iter().last().unwrap_or(first);
            if let Some(f) = look::peek(last.as_deref(), most) {
                send(Msg::Found(f));
            }
        }
    });
    to
}
fn painter() -> Sender<String> {
    let (to, r) = channel::<String>();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        for f in r {
            let p = sys::icon(&f, 128);
            send(Msg::Icon(f, p));
        }
    });
    to
}
static MAIL: Mutex<Vec<Msg>> = Mutex::new(vec![]);
static HOME: AtomicIsize = AtomicIsize::new(0);
const WM_MOUSELEAVE: u32 = 0x02A3;
const POST: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;
const QUIT: u32 = WM_APP + 3;
fn send(m: Msg) {
    MAIL.lock().unwrap().push(m);
    unsafe {
        let _ = PostMessageW(Some(sys::hw(HOME.load(Relaxed))), POST, WPARAM(0), LPARAM(0));
    }
}

const SLOW: usize = 1;
const SOON: usize = 2;
const FAST: usize = 3;
const SAMPLE: usize = 4;
const HOP: usize = 5;
const PAGES: usize = 6;
const PEEK: usize = 7;
const FILM: usize = 8;
const SONG: usize = 9;
const BACK: usize = 10;
const EDGE: usize = 11;
const SCREENS: usize = 12;
const CALL: usize = 13;
/// Windows telling about flashing windows, under a number it hands out.
static SHELL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

/// What is always there on each screen: the bar, and at the lower edge a sliver that calls the Dock.
struct Top {
    ui: Ui,
    bar: bar::Bar,
    edge: HWND,
}

struct Lumen {
    home: HWND,
    screens: Vec<Screen>,
    /// Which screen the cards open on, and which has the Dock.
    on: usize,
    dock_on: usize,
    /// The bar that was clicked, for what opens because of it.
    from: Option<usize>,
    /// For the cards, on the screen `on`.
    ui: Ui,
    dock_ui: Ui,
    tasks_ui: Ui,
    conf: Config,
    pins: Vec<App>,
    tops: Vec<Top>,
    dock: dock::Dock,
    spot: spot::Spot,
    panel: panel::Panel,
    cal: cal::Cal,
    batt: batt::Batt,
    play: play::Play,
    pad: pad::Pad,
    look_at: look::Look,
    menu: menu::Menu,
    peeks: Sender<(Option<String>, u32)>,
    steps: swipe::Steps,
    panel_look: u8,
    tasks: tasks::Tasks,
    look: Sender<Ask>,
    groups: Vec<sys::Group>,
    /// The task manager waits for a measurement.
    measure: bool,
    wins: Vec<sys::Win>,
    alive: Vec<String>,
    alive_at: Option<Instant>,
    front: isize,
    status: (Option<(u8, bool)>, Option<u8>),
    uses: (Vec<String>, Vec<String>, bool),
    hotkey: &'static str,
    tracked: isize,
    high: u16,
    taskbar_away: bool,
    /// The menu belongs to Search or All apps, which stay open behind it.
    behind: bool,
    /// The click that closed that menu does nothing else.
    spent: bool,
    /// The strip other windows keep off, for the Dock.
    kept: Option<RECT>,
    /// Whether somebody looks out for the pointer at the upper edge.
    calling: bool,
    after: Vec<Box<dyn FnOnce()>>,
    trim_at: Option<Instant>,
    tray: Vec<tray::Icon>,
    tray_last: Option<(usize, Instant)>,
    notes: std::collections::BTreeMap<String, u32>,
    /// How many of those had been there when the program was last looked at.
    seen: HashMap<String, u32>,
}

thread_local! {
    static ME: RefCell<Option<Lumen>> = const { RefCell::new(None) };
}

/// Whether the pointer is in sight and does nothing else. Games often hide or hold it, and one that
/// has the screen to itself would be thrown out of it by a window of ours.
fn free_pointer() -> bool {
    use windows::Win32::UI::Shell::*;
    unsafe {
        let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        let seen = GetCursorInfo(&mut c).is_ok() && c.flags == CURSOR_SHOWING;
        seen && [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().all(|k| GetAsyncKeyState(k.0 as i32) >= 0) && SHQueryUserNotificationState().map_or(true, |s| s != QUNS_RUNNING_D3D_FULL_SCREEN)
    }
}
fn say(e: &Error) {
    let _ = std::fs::write(data_dir().join("last-error.txt"), format!("{e:?}"));
}

impl Lumen {
    fn new(home: HWND) -> Result<Lumen> {
        let conf = Config::load();
        let screens = screens();
        let mut ui = Ui::new(conf.dark(), !conf.no_glass, screens[0])?;
        ui.glass_icons = !conf.plain_icons && !conf.no_glass;
        ui.bend = !conf.flat_glass;
        let pins: Vec<App> = match &conf.pins {
            Some(p) => p.iter().map(|(launch, name)| App { id: launch.to_lowercase(), launch: launch.clone(), name: name.clone() }).collect(),
            None => {
                let mut p = sys::taskbar_pins();
                let e = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()) + "\\explorer.exe";
                if !p.iter().any(|a| a.id == e.to_lowercase()) {
                    p.insert(0, App { id: e.to_lowercase(), launch: e, name: "File Explorer".into() });
                }
                p.truncate(12);
                p
            }
        };
        let hotkey = unsafe {
            [(MOD_ALT, VK_SPACE, "Alt + Space"), (MOD_CONTROL, VK_SPACE, "Ctrl + Space"), (MOD_CONTROL | MOD_ALT, VK_SPACE, "Ctrl + Alt + Space")].into_iter().find(|(m, k, _)| RegisterHotKey(Some(home), 1, *m | MOD_NOREPEAT, k.0 as u32).is_ok()).map_or("", |k| k.2)
        };
        let mut samples = sys::Sampler::default();
        let wins = sys::windows(&mut samples.who);
        let mut l = Lumen {
            home,
            tops: screens.iter().enumerate().map(|(i, s)| {
                let ui = ui.on(*s)?;
                // The first has the name it always had.
                let n = if i == 0 { String::new() } else { format!(" {}", i + 1) };
                Ok(Top { bar: bar::Bar::new(&ui, &format!("Lumen Bar{n}"), conf.hide_bar)?, edge: create(APP, &format!("Lumen Edge{n}"), LAYER, WS_POPUP, smooth_shapes::rect(0.0, 0.0, 1.0, 1.0))?, ui })
            }).collect::<Result<_>>()?,
            screens: screens.clone(),
            on: 0,
            dock_on: 0,
            from: None,
            dock_ui: ui.on(screens[0])?,
            tasks_ui: ui.on(screens[0])?,
            dock: dock::Dock::new(&ui)?,
            spot: spot::Spot::new(&ui)?,
            panel: panel::Panel::new(&ui)?,
            cal: cal::Cal::new(&ui)?,
            batt: batt::Batt::new(&ui)?,
            play: play::Play::new(&ui)?,
            pad: pad::Pad::new(&ui)?,
            look_at: look::Look::new(&ui)?,
            menu: menu::Menu::new(&ui)?,
            peeks: peeker(),
            steps: Default::default(),
            panel_look: 0,
            tasks: tasks::Tasks::new(&ui)?,
            ui,
            pins,
            look: looker(samples),
            groups: vec![],
            measure: false,
            wins: vec![],
            alive: vec![],
            alive_at: None,
            front: 0,
            status: (None, None),
            uses: Default::default(),
            hotkey,
            tracked: 0,
            high: 0,
            taskbar_away: false,
            behind: false,
            spent: false,
            kept: None,
            calling: false,
            after: vec![],
            trim_at: Some(Instant::now() + Duration::from_secs(4)),
            tray: vec![],
            tray_last: None,
            notes: Default::default(),
            seen: HashMap::new(),
            conf,
        };
        l.spot.uses = l.conf.uses.clone();
        restore_taskbar();
        if !l.conf.keep_taskbar {
            l.taskbar(true);
        }
        l.room();
        l.looked(wins)?;
        batt::start(|c| send(Msg::Cells(c)));
        play::start(|s| send(Msg::Songs(s)));
        l.ui.fetch_with(painter());
        l.refresh();
        unsafe {
            SetTimer(Some(home), SLOW, 1000, None);
        }
        Ok(l)
    }
    /// While the Dock stays in sight, other windows end above it, as they do above a taskbar.
    fn room(&mut self) {
        use windows::Win32::UI::Shell::*;
        if self.conf.auto_hide {
            self.give_back();
            return self.soon();
        }
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: self.home, uCallbackMessage: bar::APPBAR, uEdge: ABE_BOTTOM, ..Default::default() };
        let (a, h) = (self.screens[self.dock_on].area, dock::Dock::room(&self.dock_ui) as i32);
        let whole = RECT { left: a.x as i32, top: a.bottom() as i32 - h, right: a.right() as i32, bottom: a.bottom() as i32 };
        let (was, away) = (self.kept, self.taskbar_away);
        tray::aside(|| unsafe {
            if was.is_none() {
                SHAppBarMessage(ABM_NEW, &mut d);
            }
            d.rc = whole;
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            // Above Windows' taskbar, if that is there.
            d.rc = if away { whole } else { RECT { top: d.rc.bottom - h, ..d.rc } };
            if was != Some(d.rc) {
                self.kept = Some(d.rc);
                SHAppBarMessage(ABM_SETPOS, &mut d);
            }
        });
        self.soon();
    }
    fn give_back(&mut self) {
        use windows::Win32::UI::Shell::*;
        if self.kept.take().is_some() {
            let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: self.home, ..Default::default() };
            tray::aside(|| unsafe {
                SHAppBarMessage(ABM_REMOVE, &mut d);
            });
        }
    }
    fn taskbar(&mut self, away: bool) {
        if away {
            // The guard has to be there before anything is hidden.
            self.taskbar_away = call_guard() && hide_taskbar();
            if self.taskbar_away {
                if let Err(e) = tray::start() {
                    say(&e);
                }
            }
        } else {
            tray::stop();
            self.taskbar_away = false;
            restore_taskbar();
        }
    }
    fn save(&mut self) {
        self.conf.pins = Some(self.pins.iter().map(|p| (p.launch.clone(), p.name.clone())).collect());
        self.conf.uses = self.spot.uses.clone();
        self.conf.save();
    }
    fn peek(&self) {
        let _ = self.peeks.send((self.look_at.path(), look::Look::most(&self.ui)));
    }
    fn looks(&mut self, k: u16) -> Result<()> {
        match k {
            0x20 if !self.look_at.shown => {
                // Where the Explorer window is.
                let f = self.wins.iter().find(|w| w.hwnd == unsafe { GetForegroundWindow() }.0 as isize).map(|w| w.rect);
                if let Some(r) = f {
                    self.go_to(screen_at(&self.screens, (r.0 + r.2) as f32 / 2.0, (r.1 + r.3) as f32 / 2.0))?;
                }
                self.look_at.wanted = true;
                self.peek();
            }
            0x20 | 0x1B | 0x0D => self.look_at.close()?,
            // Explorer gets this key as well; ask when it has moved on.
            _ => unsafe {
                SetTimer(Some(self.home), PEEK, 70, None);
            },
        }
        Ok(())
    }
    /// Have the windows looked at again; `looked` gets the answer.
    fn refresh(&mut self) {
        let files = look::explorer(unsafe { GetForegroundWindow() });
        look::watch(files && !self.conf.no_look);
        if self.look_at.shown {
            if files {
                self.peek();
            } else if let Err(e) = self.look_at.close() {
                say(&e);
            }
        }
        let all = !self.tasks.shown && self.alive_at.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        if all {
            self.alive_at = Some(Instant::now());
        }
        let _ = self.look.send(if all { Ask::All } else { Ask::Windows });
    }
    /// The programs as they are now, or as last seen if that takes too long.
    fn programs(&self) -> Vec<sys::Group> {
        let (to, r) = channel();
        let _ = self.look.send(Ask::Now(to));
        r.recv_timeout(Duration::from_millis(60)).unwrap_or_else(|_| self.groups.clone())
    }
    /// Bring bar and dock up to date.
    fn looked(&mut self, wins: Vec<sys::Win>) -> Result<()> {
        self.wins = wins;
        let f = unsafe { GetForegroundWindow() };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(f, Some(&mut pid)) };
        // Our own search field does not count as leaving a program.
        if pid != std::process::id() || f == self.tasks.hwnd() {
            self.front = f.0 as isize;
        }
        for k in 0..self.tops.len() {
            let full = self.full(k);
            let t = &mut self.tops[k];
            t.bar.stand(&t.ui, full || self.conf.hide_bar, full)?;
            if k == self.dock_on {
                self.dock.fullscreen(&self.dock_ui, full);
            }
            self.edge(k, full);
        }
        let call = self.tops.iter().any(|t| t.bar.away);
        if call != self.calling {
            self.calling = call;
            unsafe {
                if call {
                    SetTimer(Some(self.home), CALL, 100, None);
                } else {
                    let _ = KillTimer(Some(self.home), CALL);
                }
            }
        }
        let on = &self.screens[self.dock_on];
        let bottom = match self.kept {
            _ if self.taskbar_away => on.area.bottom(),
            Some(r) => r.bottom as f32,
            None => floor(on),
        };
        self.dock.update(&mut self.dock_ui, &self.pins, &self.wins, &self.alive, bottom, self.front)?;
        self.dock.decide(&self.dock_ui, self.conf.auto_hide)?;
        self.badges()?;
        if let Some(t) = tray::news() {
            let pics = t.iter().filter_map(|i| i.pic.as_ref().map(|(n, px)| (smooth_compose::Bitmap::new(*n, *n, px.clone()), i.tip.clone()))).collect();
            self.tray = t;
            let pics: Vec<_> = pics;
            for t in &mut self.tops {
                t.bar.set_tray(&t.ui, pics.clone())?;
            }
        }
        self.top()
    }
    /// Whether a film or a game fills this screen.
    fn full(&self, k: usize) -> bool {
        let a = self.screens[k].area;
        // With several, one can be watched while the work goes on beside it.
        let w = if self.screens.len() == 1 {
            self.wins.iter().find(|w| w.hwnd == self.front)
        } else {
            self.wins.iter().find(|w| {
                let r = (w.rect.0 as f32, w.rect.1 as f32, w.rect.2 as f32, w.rect.3 as f32);
                !w.minimized && (r.2.min(a.right()) - r.0.max(a.x)).max(0.0) * (r.3.min(a.bottom()) - r.1.max(a.y)).max(0.0) > a.w * a.h * 0.5
            })
        };
        w.is_some_and(|w| {
            let r = w.rect;
            let style = unsafe { GetWindowLongPtrW(sys::hw(w.hwnd), GWL_STYLE) } as u32;
            !w.minimized && r.0 <= a.x as i32 && r.1 <= a.y as i32 && r.2 >= a.right() as i32 && r.3 >= a.bottom() as i32 && style & WS_CAPTION.0 != WS_CAPTION.0
        })
    }
    /// Bars that are out of the way come when the pointer rests at the upper edge. Asked for
    /// instead of waited for with a window up there: that would lie over films and games.
    fn called(&mut self) -> Result<()> {
        let (at, p) = self.pointer();
        let y = p.y as f32;
        let cards = self.panel.shown || self.cal.shown || self.batt.shown || self.play.shown || self.menu.shown;
        for k in 0..self.tops.len() {
            let (s, here) = (self.screens[k], k == at);
            let t = &mut self.tops[k];
            if !t.bar.away {
                continue;
            }
            t.bar.settle();
            let wanted = if t.bar.call.out {
                here && y < s.area.y + (bar::TALL + 6.0) * s.scale || cards && self.on == k
            } else {
                here && y < s.area.y + 1.0 && free_pointer()
            };
            if t.bar.call.look(wanted, self.pad.shown && self.on == k, Instant::now()) {
                t.bar.slide(&t.ui)?;
            }
        }
        Ok(())
    }
    fn edge(&self, k: usize, full: bool) {
        let (a, h) = (self.screens[k].area, self.tops[k].edge);
        if k == self.dock_on || full {
            hide(h);
        } else {
            place(h, smooth_shapes::rect(a.x + a.w * 0.2, a.bottom() - 2.0, a.w * 0.6, 2.0), true);
        }
    }
    fn pointer(&self) -> (usize, POINT) {
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        (screen_at(&self.screens, p.x as f32, p.y as f32), p)
    }
    /// Where the pointer is, from the left and the top of the Dock's screen and in its DIPs. The
    /// height counts from the top of all screens, as the Dock itself does.
    fn at_dock(&self) -> (f32, f32) {
        let p = self.pointer().1;
        ((p.x as f32 - self.dock_ui.screen.x) / self.dock_ui.scale, p.y as f32 / self.dock_ui.scale)
    }
    /// Have the cards open on another screen. They are made for one size, so they are made again.
    fn go_to(&mut self, k: usize) -> Result<()> {
        if k == self.on || k >= self.screens.len() {
            return Ok(());
        }
        let mut ui = self.ui.on(self.screens[k])?;
        let old = std::mem::replace(&mut self.spot, spot::Spot::new(&ui)?);
        (self.spot.apps, self.spot.uses, self.spot.asked) = (old.apps, old.uses, old.asked);
        let old = std::mem::replace(&mut self.batt, batt::Batt::new(&ui)?);
        self.batt.cells = old.cells;
        let old = std::mem::replace(&mut self.panel, panel::Panel::new(&ui)?);
        self.panel.state = old.state;
        let old = std::mem::replace(&mut self.play, play::Play::new(&ui)?);
        self.play.chosen = old.chosen;
        self.play.feed(&mut ui, old.songs)?;
        self.cal = cal::Cal::new(&ui)?;
        self.pad = pad::Pad::new(&ui)?;
        self.menu = menu::Menu::new(&ui)?;
        if !self.look_at.shown {
            self.look_at = look::Look::new(&ui)?;
        }
        self.ui = ui;
        self.on = k;
        self.tracked = 0;
        Ok(())
    }
    fn bring_dock(&mut self, k: usize) -> Result<()> {
        self.dock_ui = self.ui.on(self.screens[k])?;
        let old = std::mem::replace(&mut self.dock, dock::Dock::new(&self.dock_ui)?);
        self.dock_on = k;
        self.room();
        unsafe {
            let _ = DestroyWindow(old.input);
            windows::Win32::UI::Shell::DragAcceptFiles(self.dock.input, true);
        }
        drop(old);
        self.tracked = 0;
        self.looked(self.wins.clone())?;
        self.dock.rise(&self.dock_ui)
    }
    fn top(&mut self) -> Result<()> {
        let w = self.wins.iter().find(|w| w.hwnd == self.front);
        let m = sys::memory();
        let (keys, now) = sys::keyboards(self.front);
        let s = bar::State {
            keys: keys.into_iter().find(|k| k.id == now).map(|k| k.short).unwrap_or_default(),
            mic: self.uses.0.clone(),
            cam: self.uses.1.clone(),
            quiet: self.uses.2,
            awake: ctl::awake(),
            app: w.map(|w| w.app.name.clone()).unwrap_or_default(),
            title: w.map(|w| w.title.clone()).unwrap_or_default(),
            memory: (m.used * 100 / m.total) as u8,
            volume: self.status.0,
            net: self.status.1,
            battery: sys::battery(),
            clock: bar::clock(),
        };
        for t in &mut self.tops {
            t.bar.set(&t.ui, s.clone())?;
        }
        self.sung()
    }
    /// What plays, in the bar and in Control Centre.
    fn sung(&mut self) -> Result<()> {
        let t = self.play.tag();
        for k in &mut self.tops {
            k.bar.set_song(&k.ui, t.clone())?;
        }
        self.panel.sing(&self.ui, self.play.brief())
    }
    fn player(&mut self) -> Result<()> {
        self.alone()?;
        // Without a button, below Control Centre's.
        let x = self.tops[self.on].bar.song_at().unwrap_or(self.ui.screen.w);
        self.play.open(&mut self.ui, x)?;
        unsafe {
            SetTimer(Some(self.home), SONG, 250, None);
        }
        self.sung()
    }
    fn badges(&mut self) -> Result<()> {
        // A browser's title is that of a page, not its own.
        const PAGES: [&str; 6] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe"];
        let mut of: HashMap<String, u32> = HashMap::new();
        for w in &self.wins {
            if !PAGES.iter().any(|p| w.app.id.ends_with(p)) {
                let n = of.entry(w.app.id.clone()).or_default();
                *n = (*n).max(sys::unread(&w.title));
            }
        }
        for a in self.pins.iter().chain(self.wins.iter().map(|w| &w.app)) {
            let n = self.notes.iter().filter(|(k, _)| **k == a.name.to_lowercase() || (k.contains('!') && a.id.to_lowercase().contains(*k))).map(|n| *n.1).max().unwrap_or(0);
            let front = self.wins.iter().any(|w| w.hwnd == self.front && w.app.id == a.id);
            let seen = self.seen.entry(a.id.clone()).or_default();
            *seen = if front { n } else { (*seen).min(n) };
            let e = of.entry(a.id.clone()).or_default();
            *e = (*e).max(n - *seen);
        }
        self.dock.badges(&self.dock_ui, &of)
    }
    fn hop(&self) {
        unsafe {
            SetTimer(Some(self.home), HOP, 760, None);
        }
    }
    fn soon(&self) {
        unsafe {
            SetTimer(Some(self.home), SOON, 90, None);
        }
    }
    fn fast(&self) {
        unsafe {
            SetTimer(Some(self.home), FAST, 60, None);
        }
    }
    fn timer(&mut self, id: usize) -> Result<()> {
        match id {
            SLOW => {
                self.panel_look = self.panel_look.wrapping_add(1);
                if self.panel.shown && self.panel_look % 2 == 0 {
                    ctl::ask(ctl::Cmd::Look);
                }
                if self.batt.shown && self.panel_look % 4 == 0 {
                    batt::ask();
                }
                // Without the guard nothing stays hidden.
                if self.taskbar_away && !guarded(std::process::id()) && !call_guard() {
                    self.taskbar(false);
                }
                if self.taskbar_away {
                    keep_hidden();
                    tray::raise();
                }
                self.refresh();
                if self.trim_at.is_some_and(|t| Instant::now() > t) {
                    self.trim_at = None;
                    if !self.pad.shown && !self.spot.shown && !self.tasks.shown {
                        let first = &self.spot.apps[..self.pad.first().min(self.spot.apps.len())];
                        let near: Vec<&App> = self.pins.iter().chain(self.wins.iter().map(|w| &w.app)).chain(first).collect();
                        self.ui.keep(|k| near.iter().any(|a| a.launch == k));
                    }
                    self.ui.gfx.trim();
                    unsafe {
                        let _ = windows::Win32::System::Memory::SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, Default::default());
                    }
                }
            }
            SOON => {
                unsafe {
                    let _ = KillTimer(Some(self.home), SOON);
                }
                self.refresh();
            }
            CALL => self.called()?,
            EDGE => {
                unsafe {
                    let _ = KillTimer(Some(self.home), EDGE);
                }
                let (k, p) = self.pointer();
                if k != self.dock_on && p.y as f32 >= self.screens[k].area.bottom() - 3.0 && !self.dock.dragging() {
                    self.bring_dock(k)?;
                }
            }
            SCREENS => {
                unsafe {
                    let _ = KillTimer(Some(self.home), SCREENS);
                }
                // Another screen or size: starting over is simplest, and quick.
                if screens() != self.screens {
                    if again(&["--after", &std::process::id().to_string(), if ctl::awake() { "awake" } else { "" }]) {
                        self.act(Do::Exit)?;
                    }
                }
            }
            BACK => {
                unsafe {
                    let _ = KillTimer(Some(self.home), BACK);
                }
                self.play.back();
            }
            SONG => {
                if !self.play.tick(&self.ui)? {
                    unsafe {
                        let _ = KillTimer(Some(self.home), SONG);
                    }
                }
            }
            // Whatever the Dock would do now would be in the way of the menu.
            FAST if self.menu.shown => {}
            FAST => {
                self.dock.tick(&self.dock_ui)?;
                self.dock.decide(&self.dock_ui, self.conf.auto_hide)?;
                if let Some((n, q)) = self.spot.due() {
                    std::thread::spawn(move || {
                        unsafe {
                            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                        }
                        let f = sys::find_files(&q, 12);
                        send(Msg::Files(n, q, f));
                    });
                }
                if !self.dock.busy() && self.spot.ask_at.is_none() {
                    unsafe {
                        let _ = KillTimer(Some(self.home), FAST);
                    }
                }
            }
            HOP => {
                if !self.dock.bounce(&self.dock_ui)? {
                    unsafe {
                        let _ = KillTimer(Some(self.home), HOP);
                    }
                }
            }
            PAGES => {
                if self.pad.tick(&mut self.ui)? {
                    unsafe {
                        let _ = KillTimer(Some(self.home), PAGES);
                    }
                }
            }
            PEEK => {
                unsafe {
                    let _ = KillTimer(Some(self.home), PEEK);
                }
                if self.look_at.shown {
                    self.peek();
                }
            }
            FILM => {
                if !self.look_at.tick(&self.ui)? {
                    unsafe {
                        let _ = KillTimer(Some(self.home), FILM);
                    }
                    self.trim_at = Some(Instant::now() + Duration::from_secs(3));
                }
            }
            SAMPLE if self.tasks.shown => {
                self.measure = true;
                let _ = self.look.send(Ask::All);
            }
            _ => unsafe {
                let _ = KillTimer(Some(self.home), id);
            },
        }
        Ok(())
    }
    fn menu(&mut self, items: Vec<Entry>, x: i32, y: i32, up: bool) -> Result<()> {
        self.alone()?;
        self.menu.open(&self.ui, items, x, y, up)
    }
    /// For an app in Search or All apps. Those stay open.
    fn app_menu(&mut self, a: App, open: Do) -> Result<()> {
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        let a = sys::for_dock(&a);
        let on = self.pins.iter().any(|p| p.id == a.id);
        let items = vec![entry("Open", open), line(), Entry { ticked: on, ..entry("Keep in Dock", Do::Pin(a, !on)) }];
        let up = p.y as f32 > self.ui.screen.bottom() - 150.0 * self.ui.scale;
        self.menu.open(&self.ui, items, p.x, p.y, up)?;
        (self.behind, self.spent) = (self.menu.shown, false);
        Ok(())
    }
    /// One thing open at a time. They do not hear that the keyboard goes to another of ours while
    /// we are busy here, so they have to be told.
    fn alone(&mut self) -> Result<()> {
        self.spot.close()?;
        self.panel.close()?;
        self.cal.close()?;
        self.batt.close()?;
        self.play.close()?;
        self.menu.close(false)?;
        let k = self.from.take().unwrap_or_else(|| self.pointer().0);
        self.go_to(k)
    }
    fn act(&mut self, what: Do) -> Result<()> {
        match what {
            Do::Launch(a) => {
                *self.spot.uses.entry(a.id.clone()).or_default() += 1;
                sys::launch(&a.launch, "");
                self.save();
            }
            Do::Open(p) => sys::launch(&p, ""),
            Do::Activate(w) => {
                sys::activate(w);
                self.front = w;
            }
            Do::Close(w) => sys::close(w),
            Do::Quit(g, force) => sys::quit(&g, force),
            Do::Pin(a, on) => {
                self.pins.retain(|p| p.id != a.id);
                if on {
                    self.pins.push(a);
                }
                self.save();
            }
            Do::Order(p) => {
                self.pins = p;
                self.save();
            }
            Do::GlassIcons(on) => {
                self.conf.plain_icons = !on;
                self.ui.glass_icons = on && self.ui.glass;
                self.save();
                self.theme()?;
            }
            Do::Bend(on) => {
                self.conf.flat_glass = !on;
                self.ui.bend = on;
                self.save();
                self.theme()?;
            }
            Do::Glass(on) => {
                self.conf.no_glass = !on;
                self.ui.glass = on;
                self.ui.glass_icons = on && !self.conf.plain_icons;
                self.save();
                self.theme()?;
            }
            Do::Copy(s) => copy(self.home, &s),
            Do::Credits => {
                let f = data_dir().join("credits.txt");
                if std::fs::write(&f, include_str!("../CREDITS.txt")).is_ok() {
                    sys::launch(&f.to_string_lossy(), "");
                }
            }
            Do::Startup(s, on) => drop(sys::set_startup(&s, on)),
            Do::Tasks(tab) => {
                self.tasks.open(tab);
                self.tasks.show(&mut self.tasks_ui, self.groups.clone())?;
                self.measure = true;
                let _ = self.look.send(Ask::All);
                unsafe {
                    SetTimer(Some(self.home), SAMPLE, 1500, None);
                }
            }
            Do::Search => return self.search(),
            Do::Pad if self.pad.shown => self.pad.close()?,
            Do::Pad => {
                self.alone()?;
                self.pad.open(&mut self.ui, &self.spot.apps)?;
                self.pages();
            }
            Do::Calendar => {
                self.alone()?;
                self.cal.open(&self.ui)?
            }
            Do::QuickLook(on) => {
                self.conf.no_look = !on;
                self.save();
            }
            Do::Power(p) => self.power(p),
            Do::HideTaskbar(on) => {
                self.conf.keep_taskbar = !on;
                self.taskbar(on);
                self.room();
                self.save();
            }
            Do::AutoHide(on) => {
                self.conf.auto_hide = on;
                self.save();
                self.room();
                self.looked(self.wins.clone())?;
            }
            Do::HideBar(on) => {
                self.conf.hide_bar = on;
                self.save();
                tray::aside(|| self.tops.iter().for_each(|t| t.bar.reserve(&t.ui, !on)));
                self.looked(self.wins.clone())?;
            }
            Do::Autostart(on) => sys::set_autostart(on),
            Do::Theme(t) => {
                self.conf.theme = t;
                self.save();
                self.theme()?;
            }
            Do::Keys(k) => {
                let one = |vk: u16, up| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } } };
                let all: Vec<INPUT> = k.iter().map(|v| one(*v, false)).chain(k.iter().rev().map(|v| one(*v, true))).collect();
                unsafe {
                    SendInput(&all, size_of::<INPUT>() as i32);
                }
            }
            Do::Exit => unsafe {
                let _ = PostMessageW(Some(self.home), QUIT, WPARAM(0), LPARAM(0));
            },
            Do::Ctl(c) => ctl::ask(c),
            Do::Music(3) => self.player()?,
            Do::Music(n) => {
                self.play.ask(&mut self.ui, [play::Cmd::Back, play::Cmd::Toggle, play::Cmd::Next][n as usize % 3])?;
                self.sung()?;
            }
            Do::Keyboard(k) => unsafe {
                let _ = PostMessageW(Some(sys::hw(self.front)), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(k));
            },
            Do::Player(a, title) => {
                // A browser's window says what it shows.
                let mine: Vec<_> = self.wins.iter().filter(|w| w.app.id == a.id || w.app.name == a.name).collect();
                match mine.iter().find(|w| !title.is_empty() && w.title.contains(&title)).or(mine.first()).map(|w| w.hwnd) {
                    Some(w) => self.act(Do::Activate(w))?,
                    None if !a.launch.is_empty() => sys::launch(&a.launch, ""),
                    None => {}
                }
            }
            Do::Controls(list) => {
                self.alone()?;
                self.panel.open(&self.ui, list)?
            }
            Do::Nothing => {}
        }
        self.soon();
        Ok(())
    }
    fn pages(&self) {
        unsafe {
            SetTimer(Some(self.home), PAGES, 16, None);
        }
    }
    fn power(&mut self, p: Power) {
        let home = self.home;
        self.after.push(Box::new(move || unsafe {
            let ask = |t: PCWSTR| MessageBoxW(Some(home), t, w!("Lumen"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST) == IDYES;
            match p {
                Power::Lock => drop(windows::Win32::System::Shutdown::LockWorkStation()),
                // Returns when the computer wakes up.
                Power::Sleep => drop(std::thread::spawn(|| windows::Win32::System::Power::SetSuspendState(false, false, false))),
                Power::Restart if ask(w!("Restart this computer now?")) => sys::launch("shutdown.exe", "/r /t 0"),
                Power::Off if ask(w!("Shut down this computer now?")) => sys::launch("shutdown.exe", "/s /t 0"),
                _ => {}
            }
        }));
    }
    fn theme(&mut self) -> Result<()> {
        self.ui.theme(self.conf.dark())?;
        dark_menus(self.ui.pal.dark);
        for (t, s) in self.tops.iter_mut().zip(&self.screens) {
            t.ui = self.ui.on(*s)?;
            t.bar.restyle(&t.ui)?;
        }
        self.dock_ui = self.ui.on(self.screens[self.dock_on])?;
        self.tasks_ui = self.ui.on(Screen { area: self.tasks_ui.screen, scale: self.tasks_ui.scale })?;
        self.dock.restyle(&mut self.dock_ui)?;
        self.spot.restyle(&self.ui)?;
        self.panel.restyle(&self.ui)?;
        self.cal.restyle(&self.ui)?;
        self.batt.restyle(&self.ui)?;
        self.play.restyle(&mut self.ui)?;
        self.pad.restyle(&self.ui)?;
        self.look_at.restyle(&self.ui)?;
        self.menu.restyle(&self.ui)?;
        self.tasks.restyle(&mut self.tasks_ui)?;
        self.looked(self.wins.clone())
    }
    fn search(&mut self) -> Result<()> {
        if self.spot.shown {
            return self.spot.close();
        }
        self.alone()?;
        let _ = self.look.send(Ask::All);
        self.spot.open(&mut self.ui, self.wins.clone(), self.groups.clone())
    }
    /// Chosen in the menu.
    fn picked(&mut self, d: Do) -> Result<()> {
        if self.behind && !self.menu.shown {
            self.behind = false;
            if matches!(d, Do::Launch(_) | Do::Activate(_)) {
                self.pad.close()?;
                self.spot.close()?;
                self.trim_at = Some(Instant::now() + Duration::from_secs(20));
            }
        }
        self.act(d)
    }
    fn chosen(&mut self, d: Do) -> Result<()> {
        self.spot.close()?;
        self.trim_at = Some(Instant::now() + Duration::from_secs(20));
        self.act(d)
    }
    fn bar_click(&mut self, k: usize, right: bool) -> Result<()> {
        let (u, a) = (self.screens[k].scale, self.screens[k].area);
        let y = (a.y + bar::TALL * u) as i32;
        let (part, x) = match self.tops[k].bar.part() {
            Some((p, r)) => (p, (a.x + r.x * u) as i32),
            // The free part of the bar has the same menu as the sun.
            None if right => {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                }
                (Part::Logo, p.x)
            }
            None => return Ok(()),
        };
        match part {
            Part::Logo => {
                let t = |s: &str, d, k| Entry { ticked: k, ..entry(s, d) };
                let mut m = vec![
                    entry(if self.hotkey.is_empty() { "Search".into() } else { format!("Search\t{}", self.hotkey) }, Do::Search),
                    entry("All apps", Do::Pad),
                    entry("Task Manager", Do::Tasks(0)),
                    entry("Startup programs", Do::Tasks(2)),
                    entry("Windows Settings", Do::Open("ms-settings:".into())),
                    line(),
                    t("Hide the Windows taskbar", Do::HideTaskbar(!self.taskbar_away), self.taskbar_away),
                    t("Always hide the top bar until needed", Do::HideBar(!self.conf.hide_bar), self.conf.hide_bar),
                    t("Always hide the Dock until needed", Do::AutoHide(!self.conf.auto_hide), self.conf.auto_hide),
                    t("Start Lumen with Windows", Do::Autostart(!sys::autostart()), sys::autostart()),
                    line(),
                    t("Quick Look: Space shows a file", Do::QuickLook(self.conf.no_look), !self.conf.no_look),
                    t("Glass", Do::Glass(self.conf.no_glass), !self.conf.no_glass),
                    t("Glass app icons", Do::GlassIcons(self.conf.plain_icons), !self.conf.plain_icons),
                    t("Thick glass edges", Do::Bend(self.conf.flat_glass), !self.conf.flat_glass),
                    line(),
                    t("Theme: same as Windows", Do::Theme(0), self.conf.theme == 0),
                    t("Theme: dark", Do::Theme(1), self.conf.theme == 1),
                    t("Theme: light", Do::Theme(2), self.conf.theme == 2),
                    line(),
                    entry("Lock", Do::Power(Power::Lock)),
                    entry("Sleep", Do::Power(Power::Sleep)),
                    entry("Restart…", Do::Power(Power::Restart)),
                    entry("Shut down…", Do::Power(Power::Off)),
                    line(),
                    entry("Credits and licences", Do::Credits),
                    entry("Quit Lumen, back to Windows taskbar", Do::Exit),
                ];
                if self.conf.no_glass {
                    m.retain(|e| !matches!(e.does, Do::GlassIcons(_) | Do::Bend(_)));
                }
                self.menu(m, x, y, false)?;
            }
            Part::App => {
                let Some(w) = self.wins.iter().find(|w| w.hwnd == self.front).cloned() else { return Ok(()) };
                let mut m = vec![entry("Close window", Do::Close(w.hwnd))];
                if let Some(g) = self.programs().into_iter().find(|g| g.app.id == w.app.id && !g.guarded) {
                    m.push(line());
                    m.push(entry(format!("Quit {} completely  ({})", w.app.name, bytes(g.mem)), Do::Quit(g, false)));
                }
                self.menu(m, x, y, false)?;
            }
            Part::Search => self.act(Do::Search)?,
            Part::Tray(i) => {
                let Some(icon) = self.tray.get(i) else { return Ok(()) };
                let quick = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                let double = !right && self.tray_last.is_some_and(|(n, t)| n == i && t.elapsed() < quick);
                self.tray_last = (!right && !double).then(|| (i, Instant::now()));
                tray::click(icon, right, double, x + (14.0 * u) as i32, y);
            }
            Part::Memory => self.act(Do::Tasks(0))?,
            Part::Keys if right => self.act(Do::Open("ms-settings:regionlanguage".into()))?,
            Part::Keys => {
                let (all, now) = sys::keyboards(self.front);
                let mut m: Vec<Entry> = all.into_iter().map(|k| Entry { ticked: k.id == now, ..entry(k.name, Do::Keyboard(k.id)) }).collect();
                m.push(line());
                m.push(entry("Language settings", Do::Open("ms-settings:regionlanguage".into())));
                self.menu(m, x, y, false)?;
            }
            Part::Eyes => {
                let mut m: Vec<Entry> = vec![];
                for (who, what, page) in [(&self.uses.0, "microphone", "ms-settings:privacy-microphone"), (&self.uses.1, "camera", "ms-settings:privacy-webcam")] {
                    m.extend(who.iter().map(|w| entry(format!("{w} is using the {what}"), Do::Open(page.into()))));
                }
                self.menu(m, x, y, false)?;
            }
            Part::Volume if right => self.act(Do::Open("ms-settings:sound".into()))?,
            Part::Volume | Part::Controls | Part::Net | Part::Quiet | Part::Awake if self.panel.shown => self.panel.close()?,
            Part::Volume | Part::Controls | Part::Quiet | Part::Awake => {
                self.alone()?;
                self.panel.open(&self.ui, false)?
            }
            Part::Net if right => self.act(Do::Open("ms-settings:network-status".into()))?,
            Part::Net => {
                self.alone()?;
                self.panel.open(&self.ui, true)?
            }
            Part::Battery if right => self.act(Do::Open("ms-settings:powersleep".into()))?,
            Part::Battery if self.batt.shown => self.batt.close()?,
            Part::Battery => {
                self.alone()?;
                self.batt.open(&self.ui)?
            }
            Part::Song if right => self.act(Do::Music(1))?,
            Part::Song if self.play.shown => self.play.close()?,
            Part::Song => self.player()?,
            // Windows' own calendar and notifications.
            Part::Clock if right => self.act(Do::Keys(&[0x5B, 0x4E]))?,
            Part::Clock if self.cal.shown => self.cal.close()?,
            Part::Clock => {
                self.alone()?;
                self.cal.open(&self.ui)?
            }
        }
        Ok(())
    }
    /// Something about the screens is different. Several messages come at once.
    fn changed(&self) {
        unsafe {
            SetTimer(Some(self.home), SCREENS, 600, None);
        }
    }
    fn loudness(&mut self) -> Result<()> {
        self.status.0 = sys::volume().map(|(v, m)| ((v * 100.0).round() as u8, m));
        self.top()
    }

    fn message(&mut self, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Result<Option<isize>> {
        let u = match h {
            h if h == self.dock.input || h == self.dock.preview.hwnd() => self.dock_ui.scale,
            h if h == self.tasks.hwnd() => self.tasks_ui.scale,
            h => self.tops.iter().find(|t| t.bar.hwnd() == h).map_or(self.ui.scale, |t| t.ui.scale),
        };
        let (x, y) = (l.0 as i16 as f32 / u, (l.0 >> 16) as i16 as f32 / u);
        if m == WM_MOUSEMOVE && self.tracked != h.0 as isize {
            self.tracked = h.0 as isize;
            unsafe {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
            }
        }
        if m == WM_MOUSELEAVE && self.tracked == h.0 as isize {
            self.tracked = 0;
        }
        if h == self.menu.hwnd() {
            match m {
                WM_MOUSEMOVE => self.menu.moved(&self.ui, x, y)?,
                WM_MOUSELEAVE => self.menu.moved(&self.ui, -1.0, -1.0)?,
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    let d = self.menu.click(&self.ui, x, y)?;
                    self.picked(d)?;
                }
                WM_KEYDOWN => {
                    let d = self.menu.key(&self.ui, w.0 as u16)?;
                    self.picked(d)?;
                }
                WM_ACTIVATE if w.0 & 0xffff == 0 => {
                    self.menu.close(false)?;
                    if std::mem::take(&mut self.behind) {
                        if l.0 == self.pad.hwnd().0 as isize || l.0 == self.spot.hwnd().0 as isize {
                            self.spent = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 };
                        } else {
                            self.pad.close()?;
                            self.spot.close()?;
                        }
                    }
                }
                WM_CLOSE => self.menu.close(true)?,
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        // The bar and the Dock never take the keyboard, so a click there has to be noticed.
        if self.menu.shown && matches!(m, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            self.menu.close(true)?;
            self.behind = false;
        }
        if h == self.home {
            if m == SHELL.load(Relaxed) {
                // HSHELL_FLASH
                if w.0 == 0x8006 {
                    self.dock.attention(&self.dock_ui, l.0)?;
                    self.hop();
                }
                // HSHELL_LANGUAGE
                if w.0 == 8 {
                    self.top()?;
                }
                return Ok(Some(0));
            }
            match m {
                WM_TIMER => self.timer(w.0)?,
                WM_HOTKEY => self.search()?,
                SHOW => self.act(Do::Tasks(0))?,
                POST => {
                    let all: Vec<Msg> = MAIL.lock().unwrap().drain(..).collect();
                    let mut pics = vec![];
                    // Of several looks only the latest matters.
                    let last = all.iter().rposition(|m| matches!(m, Msg::Look(..)));
                    for (i, m) in all.into_iter().enumerate() {
                        match m {
                            Msg::Icon(f, p) => {
                                self.ui.got_icon(f.clone(), p);
                                pics.push(f);
                            }
                            Msg::Look(w, more) => {
                                if let Some((g, alive)) = more {
                                    self.alive = alive;
                                    self.spot.know(&mut self.ui, &w, &g)?;
                                    if std::mem::take(&mut self.measure) && self.tasks.shown {
                                        self.tasks.feed(&mut self.tasks_ui, g.clone())?;
                                    }
                                    self.groups = g;
                                }
                                if last == Some(i) {
                                    self.looked(w)?;
                                }
                            }
                            Msg::Cells(c) => self.batt.feed(&self.ui, c)?,
                            Msg::Songs(s) => {
                                self.play.feed(&mut self.ui, s)?;
                                self.sung()?;
                            }
                            Msg::Notes(n) => {
                                self.notes = n;
                                self.badges()?;
                            }
                            Msg::Apps(a) => {
                                // All apps should open with its first page complete.
                                for a in a.iter().take(self.pad.first()) {
                                    self.ui.icon(&a.launch);
                                }
                                self.spot.apps = a;
                            }
                            Msg::Key(k) => self.looks(k)?,
                            Msg::Found(f) => self.look_at.show(&self.ui, f)?,
                            Msg::Film(p, f) => {
                                self.look_at.film(&self.ui, p, f)?;
                                unsafe {
                                    SetTimer(Some(self.home), FILM, 100, None);
                                }
                            }
                            Msg::Files(n, q, f) => self.spot.found(&mut self.ui, n, q, f)?,
                            Msg::Status(v, n) => {
                                self.status = (v, n);
                                self.top()?;
                            }
                            Msg::Uses(m, c, q) => {
                                self.uses = (m, c, q);
                                self.top()?;
                            }
                            Msg::Controls(s) => {
                                self.status = (s.volume, s.bars);
                                self.uses.2 = s.quiet == Some(true);
                                self.panel.feed(&self.ui, s)?;
                                self.top()?;
                            }
                        }
                    }
                    if !pics.is_empty() {
                        self.dock.pictures(&mut self.dock_ui, &pics)?;
                        self.spot.redraw(&mut self.ui)?;
                        self.play.redraw(&mut self.ui)?;
                        if self.pad.shown {
                            self.pad.pictures(&pics);
                            self.pages();
                        }
                        if self.tasks.shown {
                            self.tasks.paint(&mut self.tasks_ui)?;
                        }
                    }
                }
                WM_SETTINGCHANGE => {
                    if self.conf.dark() != self.ui.pal.dark || self.ui.stale() {
                        self.theme()?;
                    }
                    self.soon();
                    return Ok(None);
                }
                WM_DISPLAYCHANGE => self.changed(),
                bar::APPBAR => self.room(),
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.dock.input {
            match m {
                WM_MOUSEMOVE => {
                    let p = self.at_dock();
                    if w.0 & 1 != 0 && self.dock.carry(&self.dock_ui, p.0, p.1)? {
                        return Ok(Some(0));
                    }
                    self.dock.hush(&self.dock_ui, self.menu.shown)?;
                    self.dock.moved(&self.dock_ui, p.0)?;
                    self.fast();
                }
                WM_MOUSELEAVE => {
                    self.dock.left(&self.dock_ui)?;
                    self.fast();
                }
                WM_LBUTTONDOWN => {
                    let p = self.at_dock();
                    unsafe {
                        SetCapture(h);
                    }
                    self.dock.moved(&self.dock_ui, p.0)?;
                    self.dock.press(p.0, p.1)?;
                }
                WM_CAPTURECHANGED if self.dock.dragging() => {
                    // Taken away in the middle of it: everything stays as it was.
                    self.dock.put_down(&self.dock_ui)?;
                    self.soon();
                }
                WM_DROPFILES => {
                    use windows::Win32::UI::Shell::*;
                    let d = HDROP(w.0 as _);
                    unsafe {
                        for i in 0..DragQueryFileW(d, u32::MAX, None).min(20) {
                            let mut b = [0u16; 1024];
                            DragQueryFileW(d, i, Some(&mut b));
                            if let Some(a) = sys::dropped(&sys::from_wide(&b)) {
                                self.act(Do::Pin(a, true))?;
                            }
                        }
                        DragFinish(d);
                    }
                }
                WM_LBUTTONUP if self.dock.dragging() => {
                    let pins = self.dock.put_down(&self.dock_ui)?;
                    unsafe {
                        let _ = ReleaseCapture();
                        let (mut p, mut r) = (POINT::default(), RECT::default());
                        let _ = (GetCursorPos(&mut p), GetWindowRect(h, &mut r));
                        if p.y < r.top || p.x < r.left || p.x >= r.right {
                            self.tracked = 0;
                            self.dock.left(&self.dock_ui)?;
                        }
                    }
                    if let Some(p) = pins {
                        self.act(Do::Order(p))?;
                    }
                    self.fast();
                }
                WM_LBUTTONUP | WM_MBUTTONUP => {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let d = self.dock.click(&self.dock_ui, m == WM_MBUTTONUP)?;
                    self.act(d)?;
                    self.hop();
                    self.fast();
                }
                WM_RBUTTONUP => {
                    let g = self.programs();
                    let mut items = self.dock.menu(&g);
                    if items.is_empty() {
                        items = vec![
                            Entry { ticked: self.conf.auto_hide, ..entry("Always hide the Dock until needed", Do::AutoHide(!self.conf.auto_hide)) },
                            Entry { ticked: !self.conf.no_glass, ..entry("Glass", Do::Glass(self.conf.no_glass)) },
                            line(),
                            entry("Quit Lumen, back to Windows taskbar", Do::Exit),
                        ];
                    }
                    self.dock.preview.hide()?;
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                    }
                    let y = self.dock.strip(&self.dock_ui).y as i32 - (30.0 * u) as i32;
                    self.from = Some(self.dock_on);
                    self.menu(items, p.x, y, true)?;
                    self.dock.hush(&self.dock_ui, self.menu.shown)?;
                }
                WM_MOUSEACTIVATE => return Ok(Some(MA_NOACTIVATE as isize)),
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.dock.preview.hwnd() {
            match m {
                WM_MOUSEMOVE => self.dock.preview.moved(&self.dock_ui, x, y)?,
                WM_LBUTTONUP => {
                    let d = self.dock.preview.click()?;
                    self.act(d)?;
                }
                WM_MOUSEACTIVATE => return Ok(Some(MA_NOACTIVATE as isize)),
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if self.tops.iter().any(|t| t.edge == h) {
            if m == WM_MOUSEMOVE {
                // Only for whoever stays there.
                unsafe {
                    SetTimer(Some(self.home), EDGE, 220, None);
                }
            }
            return Ok(if m == WM_MOUSEACTIVATE { Some(MA_NOACTIVATE as isize) } else { None });
        }
        if let Some(k) = self.tops.iter().position(|t| t.bar.hwnd() == h) {
            let t = &mut self.tops[k];
            match m {
                WM_MOUSEMOVE => t.bar.moved(&t.ui, x)?,
                WM_MOUSELEAVE => t.bar.hovered(&t.ui, None)?,
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    // A finger taps without having hovered.
                    t.bar.moved(&t.ui, x)?;
                    self.from = Some(k);
                    let r = self.bar_click(k, m == WM_RBUTTONUP);
                    self.from = None;
                    r?
                }
                WM_MOUSEWHEEL if t.bar.part().is_some_and(|p| p.0 == Part::Volume) => {
                    let n = self.steps.take((w.0 >> 16) as i16 as i32, 120, Instant::now());
                    if n != 0 {
                        sys::change_volume(n as f32 * 0.02);
                        self.loudness()?;
                    }
                }
                WM_MOUSEACTIVATE => return Ok(Some(MA_NOACTIVATE as isize)),
                bar::APPBAR => self.soon(),
                WM_DPICHANGED => self.changed(),
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.cal.hwnd() {
            match m {
                WM_MOUSEMOVE => self.cal.moved(&self.ui, x, y)?,
                WM_MOUSELEAVE => self.cal.moved(&self.ui, -1.0, -1.0)?,
                WM_LBUTTONUP => {
                    let d = self.cal.click(&self.ui, x, y)?;
                    self.act(d)?;
                }
                WM_MOUSEWHEEL => self.cal.wheel(&self.ui, (w.0 >> 16) as i16 as i32)?,
                WM_KEYDOWN => self.cal.key(&self.ui, w.0 as u16)?,
                WM_ACTIVATE if w.0 & 0xffff == 0 => self.cal.close()?,
                WM_CLOSE => self.cal.close()?,
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.batt.hwnd() {
            match m {
                WM_MOUSEMOVE => self.batt.moved(&self.ui, x, y)?,
                WM_MOUSELEAVE => self.batt.moved(&self.ui, -1.0, -1.0)?,
                WM_LBUTTONUP => {
                    let d = self.batt.click(&self.ui, x, y)?;
                    self.act(d)?;
                }
                WM_KEYDOWN => self.batt.key(&self.ui, w.0 as u16)?,
                WM_ACTIVATE if w.0 & 0xffff == 0 => self.batt.close()?,
                WM_CLOSE => self.batt.close()?,
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.play.hwnd() {
            match m {
                WM_MOUSEMOVE => self.play.moved(&mut self.ui, x, y)?,
                WM_MOUSELEAVE => self.play.moved(&mut self.ui, -1.0, -1.0)?,
                WM_LBUTTONDOWN => self.play.press(&mut self.ui, x, y)?,
                WM_CAPTURECHANGED => self.play.let_go(&mut self.ui)?,
                WM_LBUTTONUP => {
                    let d = self.play.click(&mut self.ui, x, y)?;
                    self.act(d)?;
                    self.sung()?;
                }
                WM_KEYDOWN => {
                    self.play.key(&mut self.ui, w.0 as u16)?;
                    self.sung()?;
                }
                WM_ACTIVATE if w.0 & 0xffff == 0 => {
                    if self.play.left()? {
                        unsafe {
                            SetTimer(Some(self.home), BACK, 20, None);
                        }
                    }
                }
                WM_CLOSE => self.play.close()?,
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.pad.hwnd() {
            let was = self.pad.shown;
            match m {
                WM_MOUSEMOVE => self.pad.moved(&self.ui, x, y)?,
                WM_LBUTTONUP if std::mem::take(&mut self.spent) => {}
                WM_RBUTTONUP => {
                    self.spent = false;
                    if let Some(a) = self.pad.app_at(x, y) {
                        self.app_menu(a.clone(), Do::Launch(a))?;
                    }
                }
                WM_LBUTTONUP => {
                    let d = self.pad.click(&mut self.ui, x, y)?;
                    self.act(d)?;
                }
                WM_MOUSEWHEEL => self.pad.wheel(&mut self.ui, (w.0 >> 16) as i16 as i32)?,
                WM_MOUSEHWHEEL => self.pad.wheel(&mut self.ui, -((w.0 >> 16) as i16 as i32))?,
                WM_KEYDOWN => {
                    let d = self.pad.key(&mut self.ui, w.0 as u16)?;
                    self.act(d)?;
                }
                WM_CHAR => self.pad.typed(&mut self.ui, char::from_u32(w.0 as u32).unwrap_or('\0'))?,
                WM_ACTIVATE if w.0 & 0xffff == 0 => self.pad.close()?,
                WM_CLOSE => self.pad.close()?,
                _ => return Ok(None),
            }
            if self.pad.shown {
                if m != WM_MOUSEMOVE {
                    self.pages();
                }
            } else if was {
                self.trim_at = Some(Instant::now() + Duration::from_secs(20));
            }
            return Ok(Some(0));
        }
        if h == self.look_at.hwnd() {
            match m {
                WM_MOUSEMOVE => self.look_at.moved(&self.ui, x, y)?,
                WM_MOUSELEAVE => self.look_at.moved(&self.ui, -1.0, -1.0)?,
                WM_LBUTTONDOWN => self.look_at.press(&self.ui, x, y)?,
                WM_CAPTURECHANGED => self.look_at.let_go()?,
                WM_LBUTTONUP => {
                    let d = self.look_at.click(&self.ui, x, y)?;
                    self.act(d)?;
                }
                WM_MOUSEWHEEL => self.look_at.wheel(&self.ui, self.steps.take((w.0 >> 16) as i16 as i32, 40, Instant::now()))?,
                WM_MOUSEACTIVATE => return Ok(Some(MA_NOACTIVATE as isize)),
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.panel.hwnd() {
            match m {
                WM_MOUSEMOVE => {
                    self.panel.moved(&self.ui, x, y)?;
                    if self.panel.volume().is_some() && w.0 & 1 != 0 {
                        self.status.0 = self.panel.volume();
                        self.top()?;
                    }
                }
                WM_MOUSELEAVE => self.panel.moved(&self.ui, -1.0, -1.0)?,
                WM_LBUTTONDOWN => self.panel.press(&self.ui, x, y)?,
                WM_LBUTTONUP => {
                    self.panel.moved(&self.ui, x, y)?;
                    let d = self.panel.release(&self.ui, x, y)?;
                    self.act(d)?;
                }
                WM_MOUSEWHEEL => {
                    let n = self.steps.take((w.0 >> 16) as i16 as i32, 120, Instant::now());
                    for _ in 0..n.abs() {
                        self.panel.wheel(&self.ui, n > 0)?;
                    }
                }
                WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => self.panel.close()?,
                WM_ACTIVATE if w.0 & 0xffff == 0 => self.panel.close()?,
                WM_CLOSE => self.panel.close()?,
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.spot.hwnd() {
            let ctrl = || unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
            match m {
                WM_KEYDOWN => {
                    if w.0 == VK_V.0 as usize && ctrl() {
                        if let Some(t) = clipboard(self.home) {
                            self.spot.paste(&mut self.ui, &t)?;
                        }
                    } else if let Some(d) = self.spot.key(&mut self.ui, w.0 as u16, ctrl())? {
                        self.chosen(d)?;
                    }
                    self.fast();
                }
                WM_CHAR => {
                    // Characters beyond the first plane come in two halves.
                    let c = w.0 as u16;
                    if (0xD800..0xDC00).contains(&c) {
                        self.high = c;
                    } else if let Some(Ok(c)) = char::decode_utf16([self.high, c].into_iter().filter(|c| *c != 0)).next() {
                        self.high = 0;
                        self.spot.typed(&mut self.ui, c)?;
                    }
                    self.fast();
                }
                WM_MOUSEMOVE => self.spot.moved(&mut self.ui, x, y)?,
                WM_LBUTTONUP if std::mem::take(&mut self.spent) => {}
                WM_RBUTTONUP => {
                    self.spent = false;
                    if let Some((a, d)) = self.spot.app_at(x, y) {
                        self.app_menu(a, d)?;
                    }
                }
                WM_LBUTTONUP => {
                    if let Some(d) = self.spot.click(x, y) {
                        self.chosen(d)?;
                    }
                }
                WM_ACTIVATE if w.0 & 0xffff == 0 => self.spot.close()?,
                WM_CLOSE => self.spot.close()?,
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        if h == self.tasks.hwnd() {
            match m {
                WM_SIZE if self.tasks.shown && w.0 != SIZE_MINIMIZED as usize => self.tasks.paint(&mut self.tasks_ui)?,
                WM_MOUSEMOVE => self.tasks.moved(&mut self.tasks_ui, x, y)?,
                WM_MOUSELEAVE => self.tasks.moved(&mut self.tasks_ui, -1.0, -1.0)?,
                WM_LBUTTONUP => {
                    for d in self.tasks.click(&mut self.tasks_ui)? {
                        self.act(d)?;
                    }
                }
                WM_MOUSEWHEEL => self.tasks.wheel(&mut self.tasks_ui, (w.0 >> 16) as i16 as f32 / 120.0)?,
                WM_CHAR => self.tasks.key(&mut self.tasks_ui, char::from_u32(w.0 as u32).unwrap_or('\0'))?,
                WM_CLOSE => {
                    self.tasks.close();
                    self.trim_at = Some(Instant::now() + Duration::from_secs(3));
                }
                // Dragged to a screen where things have another size.
                WM_DPICHANGED => {
                    self.tasks_ui = self.ui.on(Screen { area: self.tasks_ui.screen, scale: (w.0 & 0xffff) as f32 / 96.0 })?;
                    let r = unsafe { *(l.0 as *const RECT) };
                    unsafe {
                        SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE)?;
                    }
                    self.tasks.paint(&mut self.tasks_ui)?;
                }
                WM_GETMINMAXINFO => {
                    let i = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                    i.ptMinTrackSize = POINT { x: (640.0 * u) as i32, y: (420.0 * u) as i32 };
                }
                _ => return Ok(None),
            }
            return Ok(Some(0));
        }
        Ok(None)
    }
}

/// Hears at once when somebody starts or stops using the microphone or the camera.
struct Asked(windows::Win32::System::Registry::HKEY, HANDLE);
impl Asked {
    fn new() -> Option<Asked> {
        use windows::Win32::System::Registry::*;
        unsafe {
            let mut k = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(sys::ASKED), None, KEY_READ, &mut k).ok().ok()?;
            let a = Asked(k, CreateEventW(None, false, false, None).ok()?);
            a.listen();
            Some(a)
        }
    }
    fn listen(&self) {
        use windows::Win32::System::Registry::*;
        unsafe {
            let _ = RegNotifyChangeKeyValue(self.0, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, Some(self.1), true);
        }
    }
}
trait Wait {
    fn wait(&self, ms: u32);
}
impl Wait for Option<Asked> {
    fn wait(&self, ms: u32) {
        match self {
            Some(a) => {
                if unsafe { WaitForSingleObject(a.1, ms) } == WAIT_OBJECT_0 {
                    a.listen();
                }
            }
            None => std::thread::sleep(Duration::from_millis(ms as u64)),
        }
    }
}

/// Do something with the program, then whatever has to wait until it is free again.
fn with<T>(f: impl FnOnce(&mut Lumen) -> Result<T>) -> Option<T> {
    let (out, after) = ME.with(|m| {
        // Windows calls us back in the middle of our own calls; those messages are not for us.
        let Ok(mut m) = m.try_borrow_mut() else { return (None, vec![]) };
        let Some(l) = m.as_mut() else { return (None, vec![]) };
        let r = f(l);
        if let Err(e) = &r {
            say(e);
        }
        (r.ok(), std::mem::take(&mut l.after))
    });
    after.into_iter().for_each(|a| a());
    out
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Windows may end us as soon as this is answered.
    if m == WM_ENDSESSION && w.0 != 0 {
        restore_taskbar();
    }
    if m == QUIT || (m == WM_ENDSESSION && w.0 != 0) || (m == WM_CLOSE && h.0 as isize == HOME.load(Relaxed)) {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    if m == WM_DESTROY {
        return LRESULT(0);
    }
    match with(|x| x.message(h, m, w, l)).flatten() {
        Some(r) => LRESULT(r),
        None => DefWindowProcW(h, m, w, l),
    }
}
unsafe extern "system" fn noticed(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == 0 && child == 0 && !h.is_invalid() && (event < 0x8000 || GetAncestor(h, GA_ROOT) == h || event == EVENT_OBJECT_DESTROY) {
        SetTimer(Some(sys::hw(HOME.load(Relaxed))), SOON, 90, None);
    }
}

fn copy(home: HWND, s: &str) {
    let t = sys::wide(s);
    unsafe {
        if OpenClipboard(Some(home)).is_ok() {
            let _ = EmptyClipboard();
            if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, t.len() * 2) {
                let p = GlobalLock(g) as *mut u16;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
                    let _ = GlobalUnlock(g);
                    let _ = SetClipboardData(13, Some(HANDLE(g.0)));
                }
            }
            let _ = CloseClipboard();
        }
    }
}
fn clipboard(home: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(home)).ok()?;
        let s = (|| {
            let g = HGLOBAL(GetClipboardData(13).ok()?.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let s = sys::from_wide(std::slice::from_raw_parts(p, (GlobalSize(g) / 2).min(4000)));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        s
    }
}
/// Let the menus Windows draws follow the theme.
fn dark_menus(dark: bool) {
    unsafe {
        let Ok(m) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        if let (Some(mode), Some(flush)) = (GetProcAddress(m, PCSTR(135 as _)), GetProcAddress(m, PCSTR(136 as _))) {
            let mode: extern "system" fn(i32) -> i32 = std::mem::transmute(mode);
            let flush: extern "system" fn() = std::mem::transmute(flush);
            mode(if dark { 2 } else { 3 });
            flush();
        }
    }
}

fn main() -> Result<()> {
    settle();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.first().map(String::as_str).unwrap_or("");
    let pid = args.get(1).and_then(|p| p.parse::<u32>().ok());
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        let running = || FindWindowW(APP, w!("Lumen Home")).ok().filter(|h| !h.is_invalid());
        match (arg, pid) {
            ("--call-guard", Some(p)) => std::process::exit(!start_guard(p) as i32),
            ("--guard", Some(p)) => {
                guard(p);
                return Ok(());
            }
            ("--after", Some(p)) => {
                if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, p) {
                    WaitForSingleObject(h, 8000);
                    let _ = CloseHandle(h);
                }
            }
            // The desktop is being set up at the same time. The taskbar has to be there first.
            // The Store version is not told that it was started at sign-in.
            (a, _) if a == "--signin" || (a.is_empty() && packaged()) => {
                let t = Instant::now();
                while !taskbar_ready() && t.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            ("--quit", _) => {
                if let Some(h) = running() {
                    PostMessageW(Some(h), QUIT, WPARAM(0), LPARAM(0))?;
                }
                return Ok(());
            }
            ("--restore", _) => {
                restore_taskbar();
                return Ok(());
            }
            _ => {}
        }
        // Started a second time: show the task manager of the first.
        if let Some(h) = running() {
            let _ = AllowSetForegroundWindow(u32::MAX);
            PostMessageW(Some(h), SHOW, WPARAM(0), LPARAM(0))?;
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _queue = std::mem::ManuallyDrop::new(CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE })?);
        register(Some(wndproc));
        dark_menus(Config::load().dark());
        let home = create(APP, "Lumen Home", WS_EX_TOOLWINDOW, WS_POPUP, smooth_shapes::rect(0.0, 0.0, 1.0, 1.0))?;
        HOME.store(home.0 as isize, Relaxed);
        match Lumen::new(home) {
            Ok(l) => ME.with(|m| *m.borrow_mut() = Some(l)),
            Err(e) => {
                say(&e);
                restore_taskbar();
                MessageBoxW(None, &HSTRING::from(format!("Lumen could not start.\n\n{e}")), w!("Lumen"), MB_ICONERROR);
                return Err(e);
            }
        }
        SHELL.store(RegisterWindowMessageW(w!("SHELLHOOK")), Relaxed);
        let _ = RegisterShellHookWindow(home);
        with(|l| {
            windows::Win32::UI::Shell::DragAcceptFiles(l.dock.input, true);
            Ok(())
        });
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
            SetWinEventHook(a, b, None, Some(noticed), 0, 0, flags);
        }
        ctl::start(|s| send(Msg::Controls(s)));
        if arg == "--after" && args.get(2).is_some_and(|a| a == "awake") {
            ctl::ask(ctl::Cmd::Awake(true));
        }
        look::start(|k| send(Msg::Key(k)));
        // Slow questions are asked elsewhere.
        std::thread::spawn(|| {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            sys::renew_autostart();
            let (mut n, mut last) = (0u32, None);
            let mut notes = Default::default();
            let mut uses = Default::default();
            let asked = Asked::new();
            loop {
                if n % 400 == 0 {
                    send(Msg::Apps(sys::installed()));
                }
                let s = (sys::volume().map(|(v, m)| ((v * 100.0).round() as u8, m)), sys::network());
                if last != Some(s) {
                    last = Some(s);
                    send(Msg::Status(s.0, s.1));
                }
                if let Some(new) = sys::notes().filter(|n| *n != notes) {
                    notes = new.clone();
                    send(Msg::Notes(new));
                }
                let mut mic = sys::users("microphone");
                mic.extend(ctl::recorders().unwrap_or_default());
                mic.sort();
                mic.dedup();
                let u = (mic, sys::users("webcam"), ctl::quiet() == Some(true));
                if u != uses {
                    uses = u.clone();
                    send(Msg::Uses(u.0, u.1, u.2));
                }
                n += 1;
                asked.wait(1500);
            }
        });
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        tray::stop();
        ME.with(|m| {
            if let Some(mut l) = m.borrow_mut().take() {
                for t in &l.tops {
                    t.bar.reserve(&t.ui, false);
                }
                l.give_back();
                l.save();
                // Windows frees all of it anyway. Left in place it would be taken apart while
                // the process is already being closed, and that crashes.
                std::mem::forget(l);
            }
        });
        restore_taskbar();
        // Everything is saved. An ordinary end would let every graphics driver tidy up first, and
        // Intel's has crashed there: the person quits, and is told that Lumen had a problem.
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    Ok(())
}
