//! The battery card: this computer and what is connected over Bluetooth, how full, how long, and
//! the last twelve hours. Everything is only read, a few times an hour, from what Windows knows.
use crate::sys;
use crate::win::*;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::{rect, Rect};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A while in which nothing changed: from, to (minutes), level, charging.
type Span = (u32, u32, u8, bool);
/// Minutes between two looks, and how long a gap may be to count as none.
const EVERY: u32 = 5;
const GAP: u32 = 12;
const KEEP: u32 = 14 * 24 * 60;
const SHOWN: u32 = 12 * 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub name: String,
    /// This computer, rather than something connected to it.
    pub pc: bool,
    pub glyph: char,
    pub level: u8,
    pub charging: bool,
    pub plugged: bool,
    pub watts: f32,
    /// Minutes until it is empty, or full while charging.
    pub left: Option<u32>,
    /// What it still holds of what it held when new, in percent.
    pub health: Option<u8>,
    pub cycles: Option<u32>,
    pub past: Vec<Span>,
}

fn minute() -> u32 {
    (SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 60) as u32
}
fn note(past: &mut Vec<Span>, now: u32, level: u8, charging: bool) {
    past.retain(|s| s.1 + KEEP > now && s.0 <= now);
    match past.last_mut() {
        Some(l) if l.2 == level && l.3 == charging && now - l.1 <= GAP => l.1 = now,
        _ => past.push((now, now, level, charging)),
    }
}
/// How long a device lasts at the pace it went down since it was last charged. Only time in which
/// it was connected counts. `None` while there is too little to go by.
fn pace(past: &[Span]) -> Option<u32> {
    let last = past.last()?;
    let (mut used, mut top, mut next) = (0, last.2, last.0);
    for s in past.iter().rev() {
        if s.2 < top || s.3 {
            break;
        }
        top = s.2;
        used += s.1 - s.0 + if next >= s.1 && next - s.1 <= GAP { next - s.1 } else { 0 };
        next = s.0;
    }
    let drop = (top - last.2) as u32;
    (drop >= 2 && used >= 60).then(|| last.2 as u32 * used / drop)
}
fn span(m: u32) -> String {
    match m {
        0..=1 => "about a minute".into(),
        2..=59 => format!("about {m} min"),
        60..=599 if m % 60 >= 5 => format!("about {} h {} min", m / 60, m % 60 / 5 * 5),
        60..=2879 => format!("about {} h", (m + 30) / 60),
        _ => format!("about {} days", (m + 720) / 1440),
    }
}

/// Design capacity, full capacity and cycles.
fn wear() -> Option<(u32, u32, u32)> {
    unsafe {
        let mut n = 0;
        CM_Get_Device_Interface_List_SizeW(&mut n, &GUID_DEVICE_BATTERY, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT);
        let mut b = vec![0u16; n as usize];
        if n < 2 || CM_Get_Device_Interface_ListW(&GUID_DEVICE_BATTERY, PCWSTR::null(), &mut b, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return None;
        }
        b.split(|c| *c == 0).filter(|p| !p.is_empty()).find_map(|p| {
            let h = CreateFileW(&HSTRING::from_wide(p), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            let h = Owned::new(h);
            let (wait, mut tag, mut got) = (0u32, 0u32, 0u32);
            DeviceIoControl(*h, IOCTL_BATTERY_QUERY_TAG, Some(&wait as *const _ as _), 4, Some(&mut tag as *mut _ as _), 4, Some(&mut got), None).ok()?;
            let ask = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
            let mut i = BATTERY_INFORMATION::default();
            DeviceIoControl(*h, IOCTL_BATTERY_QUERY_INFORMATION, Some(&ask as *const _ as _), size_of_val(&ask) as u32, Some(&mut i as *mut _ as _), size_of_val(&i) as u32, Some(&mut got), None).ok()?;
            (i.DesignedCapacity > 0 && i.FullChargedCapacity > 0).then_some((i.DesignedCapacity, i.FullChargedCapacity, i.CycleCount))
        })
    }
}
/// Remaining and full capacity in mWh, what flows in or out in mW, and whether it is charging.
fn state() -> Option<(u32, u32, i32, bool)> {
    let mut s = SYSTEM_BATTERY_STATE::default();
    unsafe {
        CallNtPowerInformation(SystemBatteryState, None, 0, Some(&mut s as *mut _ as _), size_of_val(&s) as u32).ok().ok()?;
    }
    let rate = s.Rate as i32;
    (s.BatteryPresent && s.MaxCapacity > 0).then_some((s.RemainingCapacity, s.MaxCapacity, if rate == i32::MIN { 0 } else { rate }, s.Charging))
}

const LEVEL: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5), pid: 2 };
const CONNECTED: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83DA6326_97A6_4088_9453_A1923F573B29), pid: 15 };
const CLASS: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A), pid: 10 };

fn property(d: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    unsafe {
        let (mut t, mut b, mut n) = (DEVPROPTYPE(0), [0u8; 512], 512u32);
        (CM_Get_DevNode_PropertyW(d, key, &mut t, Some(b.as_mut_ptr()), &mut n, 0) == CR_SUCCESS).then(|| b[..n as usize].to_vec())
    }
}
/// The address of the device that something listed by Windows belongs to.
fn address(id: &str) -> Option<&str> {
    let hex = |s: &str| s.len() == 12 && s.bytes().all(|c| c.is_ascii_hexdigit());
    match id.split('\\').nth(1)?.strip_prefix("DEV_") {
        Some(a) => a.get(..12).filter(|a| hex(a)),
        None => id.rsplit('&').next()?.split('_').next().filter(|a| hex(a)),
    }
}
/// What is connected over Bluetooth and tells how full it is.
fn wireless() -> Vec<(String, char, u8)> {
    #[derive(Default)]
    struct Found {
        name: String,
        on: bool,
        class: u32,
        /// From the device itself, or from its telephone side, which is coarser.
        level: (Option<u8>, Option<u8>),
    }
    let mut all: BTreeMap<String, Found> = BTreeMap::new();
    for kind in ["BTHLE", "BTHENUM"] {
        unsafe {
            let (kind, how, mut n) = (HSTRING::from(kind), CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT, 0);
            if CM_Get_Device_ID_List_SizeW(&mut n, &kind, how) != CR_SUCCESS || n < 2 {
                continue;
            }
            let mut b = vec![0u16; n as usize];
            if CM_Get_Device_ID_ListW(&kind, &mut b, how) != CR_SUCCESS {
                continue;
            }
            for id in b.split(|c| *c == 0).filter(|i| !i.is_empty()) {
                let text = String::from_utf16_lossy(id).to_uppercase();
                let Some(a) = address(&text) else { continue };
                let mut d = 0;
                if CM_Locate_DevNodeW(&mut d, &HSTRING::from_wide(id), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                    continue;
                }
                let f = all.entry(a.to_string()).or_default();
                let level = property(d, &LEVEL).and_then(|b| b.first().copied()).filter(|l| *l <= 100);
                f.on |= property(d, &CONNECTED).is_some_and(|b| b.first().is_some_and(|b| *b != 0));
                if text.contains("\\DEV_") {
                    f.level.0 = f.level.0.or(level);
                    if let Some(b) = property(d, &DEVPKEY_Device_FriendlyName) {
                        f.name = sys::from_wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
                    }
                    if let Some(c) = property(d, &CLASS).and_then(|b| b.get(..4)?.try_into().ok()) {
                        f.class = u32::from_le_bytes(c);
                    }
                } else {
                    f.level.1 = f.level.1.or(level);
                }
            }
        }
    }
    let glyph = |c: u32| match (c >> 8 & 31, c >> 6 & 3) {
        (2, _) => '\u{E8EA}',
        (4, _) => '\u{E7F6}',
        (5, 1) => '\u{E765}',
        (5, 2) => '\u{E962}',
        _ => '\u{E702}',
    };
    all.into_values().filter(|f| f.on && !f.name.is_empty()).filter_map(|f| Some((f.name, glyph(f.class), f.level.0.or(f.level.1)?))).collect()
}

/// Looks, remembers and tells.
struct Watch {
    past: BTreeMap<String, Vec<Span>>,
    /// What flows, evened out, so that the time does not jump about.
    flow: f32,
    wear: Option<(u32, u32, u32)>,
    saved: u32,
}
impl Watch {
    fn file() -> std::path::PathBuf {
        crate::data_dir().join("battery.json")
    }
    fn look(&mut self) -> Vec<Cell> {
        let now = minute();
        let mut out = vec![];
        if let (Some((left, full, rate, charging)), Some((level, plugged))) = (state(), sys::battery()) {
            let r = rate as f32;
            self.flow = if self.flow * r <= 0.0 { r } else { self.flow * 0.7 + r * 0.3 };
            let hours = if charging && self.flow > 0.0 { Some(full.saturating_sub(left) as f32 / self.flow) } else if !plugged && self.flow < 0.0 { Some(left as f32 / -self.flow) } else { None };
            out.push(Cell {
                name: "This computer".into(),
                pc: true,
                glyph: '\u{E7F8}',
                level,
                charging,
                plugged,
                watts: r.abs() / 1000.0,
                left: hours.map(|h| (h * 60.0) as u32).filter(|m| *m < 48 * 60),
                health: self.wear.map(|w| (w.1 as u64 * 100 / w.0 as u64).min(100) as u8),
                cycles: self.wear.map(|w| w.2).filter(|c| *c > 0),
                past: vec![],
            });
        }
        out.extend(wireless().into_iter().map(|(name, glyph, level)| Cell { name, glyph, level, ..Default::default() }));
        for c in &mut out {
            let p = self.past.entry(c.name.clone()).or_default();
            note(p, now, c.level, c.charging);
            if !c.pc {
                c.left = pace(p);
            }
            c.past = p.iter().filter(|s| s.1 + SHOWN >= now).copied().collect();
        }
        if now >= self.saved + EVERY || now < self.saved {
            self.saved = now;
            self.past.retain(|_, p| p.last().is_some_and(|s| s.1 + KEEP > now));
            if let Ok(t) = serde_json::to_string(&self.past) {
                let new = Self::file().with_extension("new");
                if std::fs::write(&new, t).is_ok() {
                    let _ = std::fs::rename(new, Self::file());
                }
            }
        }
        out
    }
}
static ASK: OnceLock<Sender<()>> = OnceLock::new();
pub fn ask() {
    if let Some(a) = ASK.get() {
        let _ = a.send(());
    }
}
pub fn start(tell: fn(Vec<Cell>)) {
    let (to, r) = channel();
    let _ = ASK.set(to);
    std::thread::spawn(move || {
        let past = std::fs::read_to_string(Watch::file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let mut w = Watch { past, flow: 0.0, wear: wear(), saved: 0 };
        loop {
            tell(w.look());
            match r.recv_timeout(Duration::from_secs(EVERY as u64 * 60)) {
                Ok(()) => r.try_iter().for_each(drop),
                Err(RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
        }
    });
}

const WIDE: f32 = 330.0;
const SIDE: f32 = 40.0;
const TOP: f32 = 8.0;
const HIGH: f32 = 640.0;
/// As many as fit.
const MOST: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Cell(usize),
    Settings,
}
pub struct Batt {
    over: Overlay,
    glass: Glass,
    page: Layer,
    pub shown: bool,
    pub cells: Vec<Cell>,
    /// By name: others come and go.
    chosen: String,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
}
impl Batt {
    pub fn new(ui: &Ui) -> Result<Batt> {
        let u = ui.scale;
        let (w, h) = (WIDE + SIDE * 2.0, HIGH + TOP + SIDE);
        let r = rect(ui.screen.right() - (w - SIDE + 10.0) * u, ui.screen.y + crate::bar::TALL * u, w * u, h * u);
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen Battery", ex, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        Ok(Batt { over, glass, page, shown: false, cells: vec![], chosen: String::new(), hits: vec![], hover: None })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        ui.dress(&self.glass)?;
        if self.shown { self.paint(ui, None) } else { Ok(()) }
    }
    pub fn open(&mut self, ui: &Ui) -> Result<()> {
        self.chosen.clear();
        self.hover = None;
        self.shown = true;
        ask();
        self.paint(ui, None)?;
        unsafe {
            let _ = ShowWindow(self.over.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.over.hwnd);
        }
        self.glass.pop_in(((SIDE + WIDE - 90.0) * ui.scale, TOP * ui.scale), Duration::from_millis(170))
    }
    pub fn close(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.glass.hide()?;
            hide(self.over.hwnd);
        }
        Ok(())
    }
    pub fn feed(&mut self, ui: &Ui, cells: Vec<Cell>) -> Result<()> {
        if cells != self.cells {
            self.cells = cells;
            if self.shown {
                self.paint(ui, Some(Spring::new(26.0, 0.95)))?;
            }
        }
        Ok(())
    }
    fn paint(&mut self, ui: &Ui, on: Option<Spring>) -> Result<()> {
        let (pal, hover) = (ui.pal, self.hover);
        let at = self.cells.iter().position(|c| c.name == self.chosen).unwrap_or(0);
        let c = self.cells.get(at).cloned().unwrap_or_default();
        let now = minute();
        let mut hits = vec![];
        let mut end = 0.0;
        let cells = &self.cells;
        self.page.paint(WIDE + SIDE * 2.0, HIGH + TOP + SIDE, ui.scale, |p| {
            let (x, w) = (SIDE + 16.0, WIDE - 32.0);
            let mut y = TOP + 14.0;
            let ink = |c: &Cell| if c.charging { pal.good } else if c.level <= 15 { pal.bad } else { pal.accent };
            p.text(&c.name, rect(x, y, w, 18.0), ts(12.5, 600, pal.dim));
            y += 18.0;
            p.text(&format!("{}%", c.level), rect(x, y, 120.0, 40.0), ts(31.0, 600, pal.text));
            let (what, more) = match c.left {
                _ if !c.pc => ("Connected", c.left.map_or("Time left: still learning".into(), |m| format!("{} of use left", span(m)))),
                Some(m) if c.charging => ("Charging", format!("Full in {}", span(m))),
                Some(m) => ("On battery", format!("{} left", span(m))),
                None if c.charging => ("Charging", String::new()),
                None if c.plugged && c.level >= 99 => ("Fully charged", "Running on mains power".into()),
                None if c.plugged => ("Plugged in", "Not charging right now".into()),
                None => ("On battery", "Working out the time left".into()),
            };
            let mut more: Vec<char> = more.chars().collect();
            if let Some(f) = more.first_mut() {
                *f = f.to_ascii_uppercase();
            }
            p.text(what, rect(x + 90.0, y + 2.0, w - 90.0, 18.0), tr(13.0, 600, if c.charging { pal.good } else { pal.text }));
            p.text(&more.into_iter().collect::<String>(), rect(x + 90.0, y + 20.0, w - 90.0, 18.0), tr(12.0, 400, pal.dim));
            y += 46.0;
            p.fill(rect(x, y, w, 8.0), 4.0, pal.track);
            p.fill(rect(x, y, (w * c.level as f32 / 100.0).max(8.0), 8.0), 4.0, ink(&c));
            y += 20.0;
            // The last twelve hours.
            let card = rect(x - 4.0, y, w + 8.0, 122.0);
            p.fill(card, 16.0, pal.card);
            p.stroke(card, 16.0, 0.8, pal.line);
            let a = rect(card.x + 12.0, card.y + 30.0, card.w - 24.0, 66.0);
            p.text("Last 12 hours", rect(a.x, card.y + 7.0, 160.0, 18.0), ts(12.0, 600, pal.text));
            for k in 0..3 {
                p.fill(rect(a.x, a.y + a.h * k as f32 / 2.0, a.w, 1.0), 0.0, pal.line);
            }
            let from = now.saturating_sub(SHOWN);
            // On whole pixels, or the pieces would show stripes where they meet.
            let snap = |v: f32| (v * ui.scale).round() / ui.scale;
            let px = |t: u32| snap(a.x + a.w * t.saturating_sub(from) as f32 / SHOWN as f32);
            let top = |v: u8| snap(a.bottom() - a.h * v as f32 / 100.0);
            for (i, s) in c.past.iter().enumerate() {
                let col = if s.3 { pal.good } else { pal.accent };
                // Up to where it was seen next, unless it was off in between.
                let next = c.past.get(i + 1).filter(|n| n.0.saturating_sub(s.1) <= GAP);
                let (l, y) = (px(s.0), top(s.2));
                let r = next.map_or(px(s.1).max(l + 2.0), |n| px(n.0));
                p.fill(rect(l, y, r - l, snap(a.bottom()) - y), 0.0, col.alpha(0.28));
                p.fill(rect(l, y, r - l, 2.0), 0.0, col);
                if let Some(n) = next {
                    let (hi, lo) = (y.min(top(n.2)), y.max(top(n.2)));
                    p.fill(rect(r - 1.0, hi, 2.0, lo - hi + 2.0), 0.0, col);
                }
            }
            let young = c.past.first().is_none_or(|s| s.0 + 60 > now);
            if young {
                p.text("Fills up while Lumen runs", rect(a.x, card.y + 7.0, a.w, 18.0), tr(11.5, 400, pal.faint));
            }
            for (t, k) in [("12 h ago", 0.0), ("6 h", 0.5), ("Now", 1.0)] {
                let r = rect(a.x, a.bottom() + 5.0, a.w, 16.0);
                p.text(t, r, if k == 0.0 { ts(10.5, 400, pal.faint) } else if k == 1.0 { tr(10.5, 400, pal.faint) } else { tc(10.5, 400, pal.faint) });
            }
            y = card.bottom() + 8.0;
            let mut fact = |a: &str, b: String| {
                p.text(a, rect(x, y, 140.0, 22.0), ts(12.5, 400, pal.dim));
                p.text(&b, rect(x + 100.0, y, w - 100.0, 22.0), tr(12.5, 500, pal.text));
                y += 22.0;
            };
            if c.pc {
                let flow = if c.watts >= 0.1 { format!(" · {:.0} W", c.watts.max(1.0)) } else { String::new() };
                fact("Power", if c.plugged { format!("Plugged in{flow}") } else { format!("Battery{flow}") });
                if let Some(h) = c.health {
                    fact("Battery health", format!("{h}%{}", c.cycles.map_or(String::new(), |n| format!(" · {n} charge cycles"))));
                }
            } else if !c.name.is_empty() {
                fact("Connection", "Bluetooth".into());
            }
            y += 6.0;
            if cells.len() > 1 {
                p.fill(rect(x, y, w, 1.0), 0.0, pal.line);
                y += 7.0;
                for (i, c) in cells.iter().take(MOST).enumerate() {
                    let r = rect(x - 6.0, y, w + 12.0, 38.0);
                    if i == at || hover == Some(Hit::Cell(i)) {
                        p.fill(r, 12.0, if i == at { pal.track } else { pal.card });
                    }
                    p.icon(c.glyph, rect(r.x + 8.0, r.y, 24.0, r.h), 15.0, pal.text);
                    p.text(&c.name, rect(r.x + 40.0, r.y, r.w - 140.0, r.h), ts(13.0, 500, pal.text));
                    p.text(&format!("{}%", c.level), rect(r.right() - 92.0, r.y, 44.0, r.h), tr(12.5, 600, pal.text));
                    let b = rect(r.right() - 40.0, r.cy() - 3.0, 30.0, 6.0);
                    p.fill(b, 3.0, pal.track);
                    p.fill(rect(b.x, b.y, (b.w * c.level as f32 / 100.0).max(6.0), b.h), 3.0, ink(c));
                    hits.push((r, Hit::Cell(i)));
                    y += 40.0;
                }
                y += 6.0;
            }
            let b = rect(x - 4.0, y, w + 8.0, 34.0);
            p.fill(b, 12.0, if hover == Some(Hit::Settings) { pal.track } else { pal.card });
            p.text("Battery settings", b, tc(12.5, 500, pal.accent));
            hits.push((b, Hit::Settings));
            end = b.bottom() + 12.0;
        })?;
        self.hits = hits;
        ui.lens(&self.glass, WIDE, HIGH)?;
        self.glass.move_to(Shape { rect: rect(SIDE, TOP, WIDE, end - TOP).scale(ui.scale), radius: 26.0 * ui.scale }, on)
    }
    fn choose(&mut self, ui: &Ui, i: usize) -> Result<()> {
        if let Some(c) = self.cells.get(i) {
            self.chosen = c.name.clone();
        }
        self.paint(ui, Some(Spring::new(26.0, 0.95)))
    }
    pub fn moved(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        let h = self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1);
        if h != self.hover {
            self.hover = h;
            self.paint(ui, None)?;
        }
        Ok(())
    }
    pub fn click(&mut self, ui: &Ui, x: f32, y: f32) -> Result<Do> {
        self.moved(ui, x, y)?;
        match self.hover {
            Some(Hit::Cell(i)) => self.choose(ui, i)?,
            Some(Hit::Settings) => {
                self.close()?;
                return Ok(Do::Open("ms-settings:powersleep".into()));
            }
            None if !self.glass.target().rect.contains(x * ui.scale, y * ui.scale) => self.close()?,
            None => {}
        }
        Ok(Do::Nothing)
    }
    pub fn key(&mut self, ui: &Ui, k: u16) -> Result<()> {
        let n = self.cells.len().min(MOST);
        let at = self.cells.iter().position(|c| c.name == self.chosen).unwrap_or(0);
        match k {
            0x1B => self.close(),
            0x26 if at > 0 => self.choose(ui, at - 1),
            0x28 if at + 1 < n => self.choose(ui, at + 1),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn past() {
        let mut p = vec![];
        for (t, l) in [(100, 80), (105, 80), (110, 79), (400, 79), (405, 78)] {
            note(&mut p, t, l, false);
        }
        // A new stretch after being off, even at the same level.
        assert_eq!(p, [(100, 105, 80, false), (110, 110, 79, false), (400, 400, 79, false), (405, 405, 78, false)]);
        note(&mut p, 405 + KEEP, 50, true);
        assert_eq!(p, [(405 + KEEP, 405 + KEEP, 50, true)]);
    }
    #[test]
    fn time() {
        // 10% in 100 minutes, 40 left.
        assert_eq!(pace(&[(0, 50, 50, false), (50, 90, 45, false), (100, 100, 40, false)]), Some(400));
        // The time it was off does not count, nor what was before it was charged.
        assert_eq!(pace(&[(0, 9, 3, false), (1000, 1050, 50, false), (5000, 5050, 40, false)]), Some(400));
        assert_eq!(pace(&[(0, 500, 90, false)]), None);
        assert_eq!(pace(&[(0, 500, 90, true), (500, 505, 88, false)]), None);
        assert_eq!([1, 52, 60, 190, 700, 4000].map(span), ["about a minute", "about 52 min", "about 1 h", "about 3 h 10 min", "about 12 h", "about 3 days"]);
    }
    #[test]
    fn addresses() {
        assert_eq!(address(r"BTHLE\DEV_A1B2C3D4E5F6\7&15065E3B&0&A1B2C3D4E5F6"), Some("A1B2C3D4E5F6"));
        assert_eq!(address(r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0EAF\7&FDF2264&0&A1B2C3D4E5F6_C00000000"), Some("A1B2C3D4E5F6"));
        assert_eq!(address(r"BTHENUM\DEV_A1B2C3D4E5F6\7&FDF2264&0&BLUETOOTHDEVICE_A1B2C3D4E5F6"), Some("A1B2C3D4E5F6"));
        assert_eq!(address(r"BTH\MS_BTHBRB\7&15&0&1"), None);
    }
    /// What this computer says; to be looked at.
    #[test]
    #[ignore]
    fn here() {
        let t = std::time::Instant::now();
        println!("wear {:?} state {:?}", wear(), state());
        println!("{:?}", wireless());
        println!("{:?}", t.elapsed());
    }
}
