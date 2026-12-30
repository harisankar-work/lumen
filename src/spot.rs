//! The search field in the middle of the screen.
use crate::ctl::Cmd;
use crate::sys::{self, App, Group, Win};
use crate::win::*;
use smooth_compose::parts::Caret;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::rect;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WIDE: f32 = 660.0;
const FIELD: f32 = 62.0;
const ROW: f32 = 50.0;
const MOST: usize = 8;
const EDGE: f32 = 46.0;

#[derive(Clone)]
enum Pic {
    File(String),
    Glyph(char, u32),
}
#[derive(Clone)]
struct Row {
    title: String,
    sub: String,
    pic: Pic,
    does: Do,
    score: i32,
}

pub struct Spot {
    over: Overlay,
    glass: Glass,
    page: Layer,
    caret: Caret,
    pub shown: bool,
    text: Vec<char>,
    at: usize,
    all: bool,
    rows: Vec<Row>,
    pick: usize,
    pub apps: Vec<App>,
    files: (String, Vec<(String, String)>),
    wins: Vec<Win>,
    groups: Vec<Group>,
    pub uses: HashMap<String, u32>,
    pub asked: u64,
    pub ask_at: Option<Instant>,
    fresh: bool,
}

/// How well `name` answers `q`; both lower case. 0: not at all.
pub fn score(name: &str, q: &str) -> i32 {
    if q.is_empty() {
        return 0;
    }
    if name == q {
        return 100;
    }
    if name.starts_with(q) {
        return 80;
    }
    let words = || name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    if words().any(|w| w.starts_with(q)) {
        return 60;
    }
    if q.len() > 1 && words().filter_map(|w| w.chars().next()).collect::<String>().starts_with(q) {
        return 50;
    }
    if q.split_whitespace().count() > 1 && q.split_whitespace().all(|p| words().any(|w| w.starts_with(p))) {
        return 45;
    }
    if q.len() > 2 && name.contains(q) {
        return 30;
    }
    0
}

const PAGES: &[(&str, &str)] = &[
    ("Bluetooth", "bluetooth"),
    ("Wi-Fi", "network-wifi"),
    ("Network", "network-status"),
    ("Display and brightness", "display"),
    ("Night light", "nightlight"),
    ("Sound", "sound"),
    ("Notifications", "notifications"),
    ("Power and battery", "powersleep"),
    ("Storage", "storagesense"),
    ("Installed apps", "appsfeatures"),
    ("Default apps", "defaultapps"),
    ("Startup apps", "startupapps"),
    ("Wallpaper and background", "personalization-background"),
    ("Colours and transparency", "colors"),
    ("Themes", "themes"),
    ("Taskbar", "taskbar"),
    ("Mouse", "mousetouchpad"),
    ("Touchpad", "devices-touchpad"),
    ("Keyboard", "easeofaccess-keyboard"),
    ("Printers", "printers"),
    ("Date and time", "dateandtime"),
    ("Language and region", "regionlanguage"),
    ("Accounts", "yourinfo"),
    ("Privacy and security", "privacy"),
    ("Windows Update", "windowsupdate"),
    ("About this PC", "about"),
];

impl Spot {
    pub fn new(ui: &Ui) -> Result<Spot> {
        let u = ui.scale;
        let (w, h) = (WIDE + EDGE * 2.0, FIELD + ROW * MOST as f32 + 16.0 + EDGE * 2.0);
        let r = rect((ui.screen.x + (ui.screen.w - w * u) / 2.0).round(), (ui.screen.y + ui.screen.h * 0.2 - EDGE * u).round(), w * u, h * u);
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen Search", ex, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        let caret = Caret::new(&ui.gfx, ui.pal.accent)?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        glass.content.Children()?.InsertAtTop(&caret.visual)?;
        Ok(Spot { over, glass, page, caret, shown: false, text: vec![], at: 0, all: false, rows: vec![], pick: 0, apps: vec![], files: Default::default(), wins: vec![], groups: vec![], uses: HashMap::new(), asked: 0, ask_at: None, fresh: false })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        ui.dress(&self.glass)
    }
    pub fn open(&mut self, ui: &mut Ui, wins: Vec<Win>, groups: Vec<Group>) -> Result<()> {
        (self.wins, self.groups) = (wins, groups);
        self.fresh = false;
        self.text.clear();
        self.at = 0;
        self.files = Default::default();
        self.shown = true;
        self.pick = 0;
        self.search();
        self.fit(ui, None)?;
        self.paint(ui)?;
        unsafe {
            let _ = ShowWindow(self.over.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.over.hwnd);
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(self.over.hwnd));
        }
        self.glass.pop_in(((WIDE / 2.0 + EDGE) * ui.scale, (EDGE + FIELD / 2.0) * ui.scale), Duration::from_millis(150))
    }
    /// What the programs are doing right now; `open` made do with what was known.
    pub fn know(&mut self, ui: &mut Ui, wins: &[Win], groups: &[Group]) -> Result<()> {
        if self.shown && !self.fresh {
            self.fresh = true;
            (self.wins, self.groups) = (wins.to_vec(), groups.to_vec());
            if !self.query().is_empty() {
                self.search();
                self.pick = self.pick.min(self.rows.len().saturating_sub(1));
                self.fit(ui, Some(Spring::new(26.0, 0.92)))?;
                self.paint(ui)?;
            }
        }
        Ok(())
    }
    /// Pictures have come in.
    pub fn redraw(&mut self, ui: &mut Ui) -> Result<()> {
        if self.shown && !self.rows.is_empty() { self.paint(ui) } else { Ok(()) }
    }
    pub fn close(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.ask_at = None;
            self.glass.hide()?;
            hide(self.over.hwnd);
            (self.wins, self.groups) = Default::default();
        }
        Ok(())
    }
    fn query(&self) -> String {
        self.text.iter().collect::<String>().trim().to_string()
    }
    fn fit(&self, ui: &Ui, on: Option<Spring>) -> Result<()> {
        let n = self.rows.len();
        let h = FIELD + if n > 0 { n as f32 * ROW + 14.0 } else { 0.0 };
        ui.lens(&self.glass, WIDE, FIELD + ROW * MOST as f32 + 16.0)?;
        self.glass.move_to(Shape { rect: rect(EDGE, EDGE, WIDE, h).scale(ui.scale), radius: 26.0 * ui.scale }, on)
    }

    fn search(&mut self) {
        let full = self.query();
        let q = full.to_lowercase();
        let mut rows: Vec<Row> = vec![];
        let row = |title: &str, sub: &str, pic: Pic, does: Do, score: i32| Row { title: title.into(), sub: sub.into(), pic, does, score };
        if q.is_empty() {
            self.rows = rows;
            return;
        }
        let gpic = |g: &Group| if g.app.launch.is_empty() { Pic::Glyph('\u{E770}', 0x5a5a66) } else { Pic::File(g.app.launch.clone()) };
        let (word, rest) = q.split_once(' ').map_or((q.as_str(), ""), |(a, b)| (a, b.trim()));
        // Our own words come first.
        match word {
            "kill" | "quit" if !rest.is_empty() => {
                for g in self.groups.iter().filter(|g| !g.guarded) {
                    let s = score(&g.app.name.to_lowercase(), rest);
                    if s > 0 {
                        let n = g.procs.len();
                        rows.push(row(&format!("Quit {}", g.app.name), &format!("Frees about {} · {n} process{}", bytes(g.mem), if n == 1 { "" } else { "es" }), gpic(g), Do::Quit(g.clone(), false), 200 + s));
                    }
                }
            }
            "ram" | "memory" if rest.is_empty() => {
                rows.push(row("Open Task Manager", "All programs", Pic::Glyph('\u{E9D9}', 0x4a4a58), Do::Tasks(0), 300));
                for (i, g) in self.groups.iter().filter(|g| !g.guarded).take(6).enumerate() {
                    rows.push(row(&g.app.name, &format!("{} · press Enter to quit it", bytes(g.mem)), gpic(g), Do::Quit(g.clone(), false), 290 - i as i32));
                }
            }
            "clean" if rest.is_empty() => {
                let hidden: Vec<_> = self.groups.iter().filter(|g| !g.guarded && g.windows.is_empty() && g.mem > 30 << 20).collect();
                let sum: u64 = hidden.iter().map(|g| g.mem).sum();
                rows.push(row(&format!("{} programs run with no window", hidden.len()), &format!("They use {} · choose which to quit", bytes(sum)), Pic::Glyph('\u{E9D9}', 0x4a4a58), Do::Tasks(0), 300));
                for (i, g) in hidden.iter().take(6).enumerate() {
                    rows.push(row(&g.app.name, &format!("{} · press Enter to quit it", bytes(g.mem)), gpic(g), Do::Quit((*g).clone(), false), 290 - i as i32));
                }
            }
            "startup" => {
                for s in sys::startups().into_iter().filter(|s| !s.shared && (rest.is_empty() || s.name.to_lowercase().contains(rest))) {
                    let t = format!("{} {} starting with Windows", if s.on { "Stop" } else { "Let" }, s.name.trim_end_matches(".lnk"));
                    let on = s.on;
                    rows.push(row(&t, if on { "Now on" } else { "Now off" }, Pic::Glyph('\u{E7E8}', if on { 0x2f9e5b } else { 0x5a5a66 }), Do::Startup(s, !on), 200 + on as i32));
                }
            }
            "volume" | "brightness" => {
                if let Ok(v) = rest.trim_end_matches('%').parse::<u8>() {
                    let v = v.min(100);
                    let (t, g, c) = if word == "volume" { ("volume", '\u{E995}', Cmd::Volume(v)) } else { ("brightness", '\u{E706}', Cmd::Bright(v.max(1))) };
                    rows.push(row(&format!("Set {t} to {v}%"), "Press Enter", Pic::Glyph(g, 0x2f7de1), Do::Ctl(c), 500));
                }
            }
            "wifi" | "wi-fi" | "bluetooth" if rest == "on" || rest == "off" => {
                let on = rest == "on";
                let (t, g, c) = if word == "bluetooth" { ("Bluetooth", '\u{E702}', Cmd::Bluetooth(on)) } else { ("Wi-Fi", '\u{E701}', Cmd::Wifi(on)) };
                rows.push(row(&format!("Turn {t} {rest}"), "Press Enter", Pic::Glyph(g, 0x2f7de1), Do::Ctl(c), 500));
            }
            _ => {}
        }
        // "night light" offers both ways, "night light on" just the one.
        let (what, way) = ["on", "off"].into_iter().find_map(|w| q.strip_suffix(w)?.strip_suffix(' ').map(|r| (r.trim_end(), Some(w == "on")))).unwrap_or((&q, None));
        type Make = fn(bool) -> Cmd;
        for (name, also, glyph, make) in [("aeroplane mode", "airplane mode", '\u{E709}', Cmd::Plane as Make), ("night light", "nightlight", '\u{E708}', Cmd::Night), ("battery saver", "energy saver", '\u{E867}', Cmd::Saver)] {
            if what.len() > 2 && score(name, what).max(score(also, what)) >= 80 {
                for on in [true, false].into_iter().filter(|o| way.is_none_or(|w| w == *o)) {
                    rows.push(row(&format!("Turn {name} {}", if on { "on" } else { "off" }), "Press Enter", Pic::Glyph(glyph, 0x2f7de1), Do::Ctl(make(on)), if way.is_some() { 500 } else { 120 + on as i32 }));
                }
            }
        }
        for (name, glyph, does) in [("Lock", '\u{E72E}', Power::Lock), ("Sleep", '\u{E708}', Power::Sleep), ("Restart", '\u{E777}', Power::Restart), ("Shut down", '\u{E7E8}', Power::Off)] {
            let s = score(&name.to_lowercase(), &q);
            if s >= 80 && q.len() > 2 {
                rows.push(row(name, "This computer", Pic::Glyph(glyph, 0x8a4b4b), Do::Power(does), s - 5));
            }
        }
        if ["control centre", "controls", "volume", "brightness", "wifi", "wi-fi"].iter().any(|n| score(n, &q) >= 80) {
            rows.push(row("Control Centre", "Sound, brightness, Wi-Fi, battery saver", Pic::Glyph('\u{E9E9}', 0x4a4a58), Do::Controls(false), 90));
        }
        if q.len() > 2 && score("all apps", &q) >= 80 {
            rows.push(row("All apps", "Every app on pages", Pic::Glyph('\u{E80A}', 0x59627a), Do::Pad, 95));
        }
        if score("calendar", &q) >= 80 {
            rows.push(row("Show calendar", "Lumen", Pic::Glyph('\u{E787}', 0xd94f45), Do::Calendar, 90));
        }
        if q.len() > 2 && ["quit lumen", "exit lumen", "close lumen", "lumen", "windows taskbar", "taskbar"].iter().any(|n| score(n, &q) >= 80) {
            rows.push(row("Quit Lumen", "Goes back to the Windows taskbar", Pic::Glyph('\u{E7E8}', 0x8a4b4b), Do::Exit, 96));
        }
        if score("task manager", &q) >= 60 {
            rows.push(row("Task Manager", "Lumen", Pic::Glyph('\u{E9D9}', 0x4a4a58), Do::Tasks(0), 95));
        }
        if let Some(a) = crate::calc::answer(&full) {
            rows.push(row(&a, "Press Enter to copy", Pic::Glyph('\u{E8EF}', 0xf08c1a), Do::Copy(a.clone()), 400));
        }
        for w in &self.wins {
            let s = score(&w.app.name.to_lowercase(), &q).max(score(&w.title.to_lowercase(), &q) - 8);
            if s > 0 {
                rows.push(row(&w.title, &format!("Switch to window · {}", w.app.name), Pic::File(w.app.launch.clone()), Do::Activate(w.hwnd), s - 4));
            }
        }
        for a in &self.apps {
            let s = score(&a.name.to_lowercase(), &q);
            if s > 0 {
                rows.push(row(&a.name, "App", Pic::File(a.launch.clone()), Do::Launch(a.clone()), s + self.uses.get(&a.id).copied().unwrap_or(0).min(12) as i32));
            }
        }
        for (name, page) in PAGES {
            let s = score(&name.to_lowercase(), &q);
            if s > 0 {
                rows.push(row(name, "Settings", Pic::Glyph('\u{E713}', 0x6d7684), Do::Open(format!("ms-settings:{page}")), s - 12));
            }
        }
        rows.sort_by_key(|r| -r.score);
        let files = if self.files.0 == q || q.starts_with(&self.files.0) && !self.files.0.is_empty() { self.files.1.clone() } else { vec![] };
        let files: Vec<_> = files.into_iter().filter(|f| f.0.to_lowercase().contains(&q)).collect();
        // Leave some room for files and always for the web.
        rows.truncate(MOST - 1 - files.len().min(3));
        for (n, p) in files.into_iter().take(MOST - 1 - rows.len()) {
            let dir = std::path::Path::new(&p).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            rows.push(row(&n, &dir, Pic::File(p.clone()), Do::Open(p), 0));
        }
        let enc: String = full.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        rows.push(row(&format!("Search the web for “{full}”"), "Opens your browser", Pic::Glyph('\u{E774}', 0x2f7de1), Do::Open(format!("https://www.google.com/search?q={enc}")), 0));
        self.rows = rows;
    }
    fn changed(&mut self, ui: &mut Ui) -> Result<()> {
        self.pick = 0;
        self.asked += 1;
        self.ask_at = (self.query().chars().count() >= 2).then(|| Instant::now() + Duration::from_millis(160));
        self.search();
        self.fit(ui, Some(Spring::new(26.0, 0.92)))?;
        self.paint(ui)
    }
    /// The question for the file index, once typing has paused.
    pub fn due(&mut self) -> Option<(u64, String)> {
        self.ask_at.filter(|t| self.shown && Instant::now() >= *t)?;
        self.ask_at = None;
        Some((self.asked, self.query()))
    }
    pub fn found(&mut self, ui: &mut Ui, n: u64, q: String, files: Vec<(String, String)>) -> Result<()> {
        if self.shown && n == self.asked {
            self.files = (q.to_lowercase(), files);
            self.search();
            self.pick = self.pick.min(self.rows.len().saturating_sub(1));
            self.fit(ui, Some(Spring::new(26.0, 0.92)))?;
            self.paint(ui)?;
        }
        Ok(())
    }
    fn paint(&mut self, ui: &mut Ui) -> Result<()> {
        let icons: Vec<_> = self.rows.clone().iter().map(|r| if let Pic::File(f) = &r.pic { ui.icon(f) } else { None }).collect();
        let pal = ui.pal;
        let text: String = self.text.iter().collect();
        let h = FIELD + self.rows.len() as f32 * ROW + 14.0;
        self.page.paint(WIDE + EDGE * 2.0, h + EDGE, ui.scale, |p| {
            let a = rect(EDGE, EDGE, WIDE, FIELD);
            p.fill_gradient(rect(a.x + 1.0, a.y + 1.0, a.w - 2.0, 30.0), 25.0, &[(0.0, Color::WHITE.alpha(0.12)), (1.0, Color::WHITE.alpha(0.0))], false);
            p.icon('\u{E721}', rect(a.x + 14.0, a.y, 36.0, a.h), 20.0, pal.dim);
            let f = rect(a.x + 58.0, a.y, a.w - 80.0, a.h);
            if self.all && !text.is_empty() {
                p.fill(rect(f.x - 2.0, f.y + 14.0, p.measure(&text, 22.0, 400).min(f.w) + 4.0, 34.0), 5.0, pal.accent.alpha(0.45));
            }
            if text.is_empty() {
                p.text("Search apps, files, windows, or type a sum", f, ts(22.0, 400, pal.faint));
            } else {
                p.text(&text, f, ts(22.0, 400, pal.text));
            }
            if !self.rows.is_empty() {
                p.fill(rect(a.x + 14.0, a.bottom(), a.w - 28.0, 1.0), 0.0, pal.line);
            }
            for (i, r) in self.rows.iter().enumerate() {
                let c = rect(a.x + 8.0, a.bottom() + 7.0 + i as f32 * ROW, a.w - 16.0, ROW);
                let on = i == self.pick;
                if on {
                    p.fill(c.inset(0.0, 1.0), 14.0, pal.accent.alpha(0.88));
                }
                let ink = if on { Color::WHITE } else { pal.text };
                let box_ = rect(c.x + 11.0, c.y + 9.0, 32.0, 32.0);
                match (&r.pic, &icons[i]) {
                    (Pic::File(_), Some(b)) => p.image_fit(b, box_, 1.0),
                    (Pic::Glyph(g, col), _) => {
                        p.fill(box_.inset(1.0, 1.0), 8.0, smooth_shapes::color::rgb(*col));
                        p.icon(*g, box_, 15.0, Color::WHITE);
                    }
                    _ => p.icon('\u{E7C3}', box_, 22.0, ink),
                }
                p.text(&r.title, rect(c.x + 56.0, c.y + 6.0, c.w - 76.0, 21.0), ts(14.5, 500, ink));
                p.text(&r.sub, rect(c.x + 56.0, c.y + 26.0, c.w - 76.0, 17.0), ts(12.0, 400, ink.alpha(0.68)));
            }
        })?;
        let before: String = self.text[..self.at].iter().collect();
        let x = EDGE + 58.0 + ui.gfx.shared.measure(&before, 22.0, 400, None).0.min(WIDE - 82.0);
        self.caret.place(rect(x, EDGE + 18.0, 1.6, 27.0).scale(ui.scale))
    }

    pub fn typed(&mut self, ui: &mut Ui, c: char) -> Result<()> {
        if c.is_control() || self.text.len() > 200 {
            return Ok(());
        }
        self.wipe();
        self.text.insert(self.at, c);
        self.at += 1;
        self.changed(ui)
    }
    fn wipe(&mut self) -> bool {
        let y = std::mem::take(&mut self.all);
        if y {
            self.text.clear();
            self.at = 0;
        }
        y
    }
    pub fn paste(&mut self, ui: &mut Ui, s: &str) -> Result<()> {
        self.wipe();
        for c in s.chars().filter(|c| !c.is_control()).take(200) {
            self.text.insert(self.at, c);
            self.at += 1;
        }
        self.changed(ui)
    }
    pub fn key(&mut self, ui: &mut Ui, vk: u16, ctrl: bool) -> Result<Option<Do>> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let n = self.rows.len();
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE if self.text.is_empty() => return Ok(Some(Do::Nothing)),
            VK_ESCAPE => {
                self.all = true;
                self.wipe();
                self.changed(ui)?;
            }
            VK_RETURN => return Ok(self.rows.get(self.pick).map(|r| r.does.clone())),
            VK_DOWN | VK_TAB if n > 0 => {
                self.pick = (self.pick + 1) % n;
                self.paint(ui)?;
            }
            VK_UP if n > 0 => {
                self.pick = (self.pick + n - 1) % n;
                self.paint(ui)?;
            }
            VK_BACK => {
                if !self.wipe() && self.at > 0 {
                    let from = if ctrl { self.text[..self.at - 1].iter().rposition(|c| *c == ' ').map_or(0, |i| i + 1) } else { self.at - 1 };
                    self.text.drain(from..self.at);
                    self.at = from;
                }
                self.changed(ui)?;
            }
            VK_DELETE => {
                if !self.wipe() && self.at < self.text.len() {
                    self.text.remove(self.at);
                }
                self.changed(ui)?;
            }
            VK_LEFT | VK_RIGHT | VK_HOME | VK_END => {
                self.all = false;
                self.at = match VIRTUAL_KEY(vk) {
                    VK_LEFT => self.at.saturating_sub(1),
                    VK_RIGHT => (self.at + 1).min(self.text.len()),
                    VK_HOME => 0,
                    _ => self.text.len(),
                };
                self.paint(ui)?;
            }
            VK_A if ctrl => {
                self.all = true;
                self.at = self.text.len();
                self.paint(ui)?;
            }
            _ => {}
        }
        Ok(None)
    }
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let i = ((y - EDGE - FIELD - 7.0) / ROW).floor();
        (x > EDGE && x < EDGE + WIDE && i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }
    pub fn moved(&mut self, ui: &mut Ui, x: f32, y: f32) -> Result<()> {
        if let Some(i) = self.row_at(x, y).filter(|i| *i != self.pick) {
            self.pick = i;
            self.paint(ui)?;
        }
        Ok(())
    }
    /// The app of a row, and what a click there does.
    pub fn app_at(&self, x: f32, y: f32) -> Option<(App, Do)> {
        let d = &self.rows[self.row_at(x, y)?].does;
        let a = match d {
            Do::Launch(a) => a,
            Do::Activate(h) => &self.wins.iter().find(|w| w.hwnd == *h)?.app,
            _ => return None,
        };
        (!a.launch.is_empty()).then(|| (a.clone(), d.clone()))
    }
    /// `Nothing` closes it: a click beside the glass.
    pub fn click(&self, x: f32, y: f32) -> Option<Do> {
        if let Some(i) = self.row_at(x, y) {
            return Some(self.rows[i].does.clone());
        }
        let r = self.glass.target().rect;
        let u = self.glass.target().radius / 26.0;
        (!r.contains(x * u, y * u)).then_some(Do::Nothing)
    }
}

#[cfg(test)]
mod tests {
    use super::score;
    #[test]
    fn better_matches_win() {
        assert!(score("google chrome", "google chrome") > score("google chrome", "goo"));
        assert!(score("google chrome", "goo") > score("google chrome", "chr"));
        assert!(score("google chrome", "chr") > score("google chrome", "gc"));
        assert!(score("google chrome", "gc") > score("google chrome", "rom"));
        assert_eq!(score("google chrome", "xyz"), 0);
        assert!(score("visual studio code", "code vis") > 0);
    }
}
