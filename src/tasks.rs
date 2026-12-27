//! The task manager: what runs, how much it takes, and what starts with Windows.
use crate::sys::{self, Group, Memory, Startup};
use crate::win::*;
use smooth_compose::*;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::{HashSet, VecDeque};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, PartialEq, Debug)]
enum Hit {
    Tab(u8),
    Row(String),
    Sort(u8),
    Quit,
    Force,
    Clear,
    AllHidden,
    Startup(usize),
}
const KEEP: usize = 90;

pub struct Tasks {
    over: Overlay,
    page: Layer,
    pub shown: bool,
    tab: u8,
    groups: Vec<Group>,
    startups: Vec<Startup>,
    chosen: HashSet<String>,
    sort: u8,
    filter: String,
    scroll: f32,
    tall: f32,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    past: [VecDeque<f32>; 4],
    cpu: (u64, u64),
    net: (u64, u64),
    at: Option<std::time::Instant>,
    mem: Memory,
    note: String,
}

impl Tasks {
    pub fn new(ui: &Ui) -> Result<Tasks> {
        let u = ui.scale;
        let (w, h) = ((860.0 * u).min(ui.screen.w * 0.9), (640.0 * u).min(ui.screen.h * 0.82));
        let r = rect(ui.screen.x + (ui.screen.w - w) / 2.0, ui.screen.y + (ui.screen.h - h) / 2.0, w, h);
        let hwnd = create(w!("LumenTasks"), "Task Manager", WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW, r)?;
        let over = Overlay::new(ui, hwnd)?;
        let page = ui.gfx.layer()?;
        over.root.Children()?.InsertAtTop(&page.visual)?;
        let t = Tasks { over, page, shown: false, tab: 0, groups: vec![], startups: vec![], chosen: HashSet::new(), sort: 1, filter: String::new(), scroll: 0.0, tall: 0.0, hits: vec![], hover: None, past: Default::default(), cpu: (0, 0), net: (0, 0), at: None, mem: Memory::default(), note: String::new() };
        t.frame(ui);
        Ok(t)
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    /// Let Windows draw its own glass behind the whole window.
    fn frame(&self, ui: &Ui) {
        unsafe {
            let h = self.over.hwnd;
            let dark = BOOL(ui.pal.dark as i32);
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
            let kind = DWMSBT_TRANSIENTWINDOW;
            let _ = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &kind as *const _ as _, 4);
            let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        }
    }
    pub fn restyle(&mut self, ui: &mut Ui) -> Result<()> {
        self.frame(ui);
        self.paint(ui)
    }
    pub fn open(&mut self, tab: u8) {
        self.tab = tab;
        self.scroll = 0.0;
        self.startups = sys::startups();
        self.shown = true;
        unsafe {
            let _ = ShowWindow(self.over.hwnd, if IsIconic(self.over.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.over.hwnd);
        }
    }
    pub fn close(&mut self) {
        self.shown = false;
        hide(self.over.hwnd);
        self.groups.clear();
        self.chosen.clear();
        self.filter.clear();
        self.note.clear();
        self.past = Default::default();
        self.at = None;
    }
    /// What is known already, until the first measurement comes in.
    pub fn show(&mut self, ui: &mut Ui, groups: Vec<Group>) -> Result<()> {
        self.mem = sys::memory();
        self.groups = groups;
        self.paint(ui)
    }
    pub fn feed(&mut self, ui: &mut Ui, groups: Vec<Group>) -> Result<()> {
        let now = std::time::Instant::now();
        let (cpu, net, mem) = (sys::cpu_times(), sys::net_bytes(), sys::memory());
        if let Some(t) = self.at {
            let s = (now - t).as_secs_f32().max(0.1);
            let all = cpu.1.saturating_sub(self.cpu.1).max(1) as f32;
            let busy = 1.0 - cpu.0.saturating_sub(self.cpu.0) as f32 / all;
            let io: f32 = groups.iter().map(|g| g.io).sum();
            let bytes = (net.0.saturating_sub(self.net.0) + net.1.saturating_sub(self.net.1)) as f32 / s;
            for (q, v) in self.past.iter_mut().zip([busy.clamp(0.0, 1.0) * 100.0, mem.used as f32 / mem.total as f32 * 100.0, io, bytes]) {
                q.push_back(v);
                if q.len() > KEEP {
                    q.pop_front();
                }
            }
        }
        (self.at, self.cpu, self.net, self.mem) = (Some(now), cpu, net, mem);
        self.chosen.retain(|id| groups.iter().any(|g| g.app.id == *id && !g.guarded));
        self.groups = groups;
        unsafe {
            if IsIconic(self.over.hwnd).as_bool() {
                return Ok(());
            }
        }
        self.paint(ui)
    }
    fn ordered(&self) -> Vec<&Group> {
        let mut v: Vec<&Group> = self.groups.iter().filter(|g| self.filter.is_empty() || g.app.name.to_lowercase().contains(&self.filter.to_lowercase())).collect();
        match self.sort {
            0 => v.sort_by_key(|g| g.app.name.to_lowercase()),
            2 => v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
            _ => {}
        }
        v
    }
    pub fn paint(&mut self, ui: &mut Ui) -> Result<()> {
        let u = ui.scale;
        let mut c = RECT::default();
        unsafe {
            GetClientRect(self.over.hwnd, &mut c)?;
        }
        let (w, h) = (c.right as f32 / u, c.bottom as f32 / u);
        if w < 50.0 || h < 50.0 {
            return Ok(());
        }
        let pal = ui.pal;
        let order: Vec<Group> = self.ordered().into_iter().cloned().collect();
        let pics: std::collections::HashMap<String, _> = if self.tab == 0 { order.iter().filter(|g| !g.app.launch.is_empty()).map(|g| (g.app.id.clone(), ui.icon(&g.app.launch))).collect() } else { Default::default() };
        let mut hits: Vec<(Rect, Hit)> = vec![];
        let (hover, chosen) = (self.hover.clone(), self.chosen.clone());
        let hot = |x: &Hit| hover.as_ref() == Some(x);
        let mut tall = 0.0;
        let scroll = self.scroll;
        let me = &*self;
        let glass = ui.glass;
        self.page.paint(w, h, u, |p| {
            if !glass {
                p.fill(p.area(), 0.0, pal.solid);
            }
            // A tint that keeps the numbers easy to read. It sets in slowly below the title bar,
            // which Windows draws and which has none.
            let tint = |a: f32| if pal.dark { rgb(0x0b0c12).alpha(a) } else { Color::WHITE.alpha(a) };
            p.fill_gradient(rect(0.0, 0.0, w, 110.0), 0.0, &[(0.0, tint(0.0)), (1.0, tint(0.42))], false);
            p.fill(rect(0.0, 110.0, w, (h - 110.0).max(0.0)), 0.0, tint(0.42));
            // Tabs.
            let mut x = 22.0;
            for (i, t) in ["Apps", "Performance", "Startup"].iter().enumerate() {
                let r = rect(x, 14.0, p.measure(t, 13.5, 600) + 30.0, 32.0);
                let on = me.tab == i as u8;
                p.fill(r, 16.0, if on { pal.accent } else if hot(&Hit::Tab(i as u8)) { pal.track } else { pal.card });
                p.text(t, r, tc(13.5, 600, if on { Color::WHITE } else { pal.text }));
                x = r.right() + 8.0;
                hits.push((r, Hit::Tab(i as u8)));
            }
            let cpu = me.past[0].back().copied().unwrap_or(0.0);
            p.text(&format!("Memory {} of {}      CPU {cpu:.0}%", bytes(me.mem.used), bytes(me.mem.total)), rect(x, 14.0, w - x - 24.0, 32.0), tr(13.0, 500, pal.dim));
            let body = rect(22.0, 58.0, w - 44.0, h - 58.0);
            match me.tab {
                0 => {
                    let foot = 64.0;
                    let head = rect(body.x, body.y, body.w, 26.0);
                    let (cm, cc) = (head.right() - 16.0 - 90.0, head.right() - 16.0 - 180.0);
                    for (i, (t, r)) in [("Name", rect(head.x + 46.0, head.y, 220.0, 26.0)), ("Memory", rect(cm, head.y, 90.0, 26.0)), ("CPU", rect(cc, head.y, 80.0, 26.0))].into_iter().enumerate() {
                        let on = me.sort == i as u8;
                        let st = if i == 0 { ts(12.0, 600, pal.dim) } else { tr(12.0, 600, pal.dim) };
                        p.text(&if i == 0 && !me.filter.is_empty() { format!("Showing “{}” · Esc clears", me.filter) } else if on && i > 0 { format!("▾ {t}") } else { t.to_string() }, r, st);
                        hits.push((r, Hit::Sort(i as u8)));
                    }
                    let list = rect(body.x, head.bottom() + 2.0, body.w, h - head.bottom() - foot - 2.0);
                    p.clip(list);
                    let mut y = list.y - scroll;
                    let parts: [(&str, fn(&Group) -> bool); 3] = [("Running with no window", |g| !g.guarded && g.windows.is_empty()), ("Open apps", |g| !g.guarded && !g.windows.is_empty()), ("Protected", |g| g.guarded)];
                    for (pi, (name, is)) in parts.iter().enumerate() {
                        let part: Vec<&Group> = order.iter().filter(|g| is(g)).collect();
                        if part.is_empty() {
                            continue;
                        }
                        let sum: u64 = part.iter().map(|g| g.mem).sum();
                        p.text(&format!("{name}  ·  {}", bytes(sum)), rect(list.x + 4.0, y + 6.0, 400.0, 24.0), ts(13.0, 700, if pi == 0 { pal.warn } else { pal.text }));
                        if pi == 0 {
                            let r = rect(list.right() - 100.0, y + 6.0, 96.0, 24.0);
                            p.text("Select all", r, tr(12.5, 600, if hot(&Hit::AllHidden) { pal.text } else { pal.accent }));
                            if list.contains(r.cx(), r.cy()) {
                                hits.push((r, Hit::AllHidden));
                            }
                        }
                        y += 34.0;
                        for g in part {
                            let r = rect(list.x, y, list.w, 44.0);
                            y += 46.0;
                            if !p.sees(r) {
                                continue;
                            }
                            let hit = Hit::Row(g.app.id.clone());
                            let on = chosen.contains(&g.app.id);
                            p.fill(r, 11.0, if on { pal.accent.alpha(0.26) } else if hot(&hit) && !g.guarded { pal.track } else { pal.card });
                            let b = rect(r.x + 12.0, r.cy() - 9.0, 18.0, 18.0);
                            if g.guarded {
                                p.icon('\u{E72E}', b, 12.0, pal.faint);
                            } else {
                                if on {
                                    p.fill(b, 5.0, pal.accent);
                                    p.icon('\u{E73E}', b, 11.0, Color::WHITE);
                                } else {
                                    p.stroke(b, 5.0, 1.4, pal.faint);
                                }
                                let top = r.y.max(list.y);
                                let seen = rect(r.x, top, r.w, r.bottom().min(list.bottom()) - top);
                                hits.push((seen, hit));
                            }
                            let i = rect(r.x + 42.0, r.cy() - 14.0, 28.0, 28.0);
                            match pics.get(&g.app.id).and_then(|i| i.as_ref()) {
                                Some(b) => p.image_fit(b, i, 1.0),
                                None => p.icon('\u{E770}', i, 20.0, pal.dim),
                            }
                            let n = g.procs.len();
                            let mut sub = format!("{n} process{}", if n == 1 { "" } else { "es" });
                            if !g.windows.is_empty() {
                                sub += &format!(" · {} window{}", g.windows.len(), if g.windows.len() == 1 { "" } else { "s" });
                            }
                            if g.web > 0 {
                                sub += &format!(" · {} of it is WebView2", bytes(g.web));
                            }
                            p.text(&g.app.name, rect(r.x + 82.0, r.y + 5.0, cc - r.x - 90.0, 19.0), ts(13.5, 500, pal.text));
                            p.text(&sub, rect(r.x + 82.0, r.y + 23.0, cc - r.x - 90.0, 16.0), ts(11.5, 400, pal.dim));
                            let big = g.mem > 1 << 30;
                            p.text(&bytes(g.mem), rect(cm, r.y, 90.0, r.h), tr(13.5, 600, if big { pal.warn } else { pal.text }));
                            p.text(&format!("{:.1}%", g.cpu), rect(cc, r.y, 80.0, r.h), tr(13.0, 400, if g.cpu > 20.0 { pal.warn } else { pal.dim }));
                        }
                        y += 8.0;
                    }
                    tall = y + scroll - list.y - list.h;
                    p.unclip();
                    // What to do with the chosen ones.
                    let f = rect(body.x, h - foot + 8.0, body.w, 44.0);
                    let sum: u64 = order.iter().filter(|g| chosen.contains(&g.app.id)).map(|g| g.mem).sum();
                    if chosen.is_empty() {
                        p.text(if me.note.is_empty() { "Tick programs to quit them together. Type to find one." } else { &me.note }, f, ts(13.0, 400, pal.dim));
                    } else {
                        let t = format!("Quit {} program{}  ·  frees about {}", chosen.len(), if chosen.len() == 1 { "" } else { "s" }, bytes(sum));
                        let r = rect(f.x, f.y + 3.0, p.measure(&t, 13.5, 600) + 36.0, 38.0);
                        p.fill(r, 19.0, if hot(&Hit::Quit) { pal.accent.mix(Color::WHITE, 0.15) } else { pal.accent });
                        p.text(&t, r, tc(13.5, 600, Color::WHITE));
                        hits.push((r, Hit::Quit));
                        for (i, (t, x)) in [("Force quit", Hit::Force), ("Clear", Hit::Clear)].into_iter().enumerate() {
                            let r = rect(r.right() + 10.0 + i as f32 * 112.0, r.y, 104.0, 38.0);
                            p.fill(r, 19.0, if hot(&x) { pal.raised } else { pal.track });
                            p.text(t, r, tc(13.0, 600, if i == 0 { pal.bad } else { pal.text }));
                            hits.push((r, x));
                        }
                    }
                }
                1 => {
                    let top = |v: &VecDeque<f32>| v.iter().copied().fold(0.0f32, f32::max);
                    let rate = |v: f32| if v >= 1048576.0 { format!("{:.1} MB/s", v / 1048576.0) } else { format!("{:.0} KB/s", v / 1024.0) };
                    let last = |i: usize| me.past[i].back().copied().unwrap_or(0.0);
                    let cards = [
                        ("Processor", format!("{:.0}%", last(0)), 100.0, rgb(0x0a84ff)),
                        ("Memory", format!("{} of {}", bytes(me.mem.used), bytes(me.mem.total)), 100.0, rgb(0xbf5af2)),
                        ("Files and devices", rate(last(2)), top(&me.past[2]).max(1e6), rgb(0x30d158)),
                        ("Network", rate(last(3)), top(&me.past[3]).max(1e5), rgb(0xff9f0a)),
                    ];
                    let (cw, ch) = ((body.w - 14.0) / 2.0, (body.h - 36.0) / 2.0);
                    for (i, (name, now, max, col)) in cards.into_iter().enumerate() {
                        let r = rect(body.x + (i % 2) as f32 * (cw + 14.0), body.y + (i / 2) as f32 * (ch + 14.0), cw, ch);
                        p.fill(r, 16.0, pal.card);
                        p.text(name, rect(r.x + 18.0, r.y + 12.0, 200.0, 20.0), ts(13.0, 600, pal.dim));
                        p.text(&now, rect(r.x + 18.0, r.y + 32.0, r.w - 36.0, 32.0), ts(23.0, 600, pal.text));
                        let v: Vec<f32> = std::iter::repeat_n(0.0, KEEP - me.past[i].len()).chain(me.past[i].iter().map(|v| v / max)).collect();
                        let a = rect(r.x + 1.0, r.y + 76.0, r.w - 2.0, (r.h - 84.0).max(10.0));
                        for k in 1..4 {
                            p.fill(rect(a.x + 14.0, a.y + a.h * k as f32 / 4.0, a.w - 28.0, 0.7), 0.0, pal.line);
                        }
                        p.chart(rect(a.x + 14.0, a.y, a.w - 28.0, a.h), &v, 2.0, col, true);
                    }
                }
                _ => {
                    p.text("Programs that start with Windows. Turning one off only stops it from starting by itself; you can still open it.", rect(body.x + 2.0, body.y, body.w, 24.0), ts(12.5, 400, pal.dim));
                    let list = rect(body.x, body.y + 32.0, body.w, body.h - 44.0);
                    p.clip(list);
                    let mut y = list.y - scroll;
                    for (i, s) in me.startups.iter().enumerate() {
                        let r = rect(list.x, y, list.w, 50.0);
                        y += 54.0;
                        p.fill(r, 12.0, if hot(&Hit::Startup(i)) && !s.shared { pal.track } else { pal.card });
                        p.text(s.name.trim_end_matches(".lnk"), rect(r.x + 18.0, r.y + 7.0, r.w - 120.0, 20.0), ts(13.5, 500, pal.text));
                        p.text(&if s.shared { format!("For all users, change it in Settings · {}", s.command) } else { s.command.clone() }, rect(r.x + 18.0, r.y + 27.0, r.w - 120.0, 16.0), ts(11.5, 400, pal.dim));
                        let k = rect(r.right() - 62.0, r.cy() - 12.0, 44.0, 24.0);
                        p.fill(k, 12.0, if s.on { pal.good.alpha(if s.shared { 0.4 } else { 0.9 }) } else { pal.track });
                        p.circle(if s.on { k.right() - 12.0 } else { k.x + 12.0 }, k.cy(), 9.5, Color::WHITE.alpha(if s.shared { 0.6 } else { 1.0 }));
                        if !s.shared && r.y < list.bottom() && r.bottom() > list.y {
                            hits.push((r, Hit::Startup(i)));
                        }
                    }
                    tall = y + scroll - list.y - list.h;
                    p.unclip();
                }
            }
        })?;
        self.hits = hits;
        self.tall = tall.max(0.0);
        if self.scroll > self.tall {
            self.scroll = self.tall;
        }
        Ok(())
    }
    pub fn moved(&mut self, ui: &mut Ui, x: f32, y: f32) -> Result<()> {
        let h = self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1.clone());
        if h != self.hover {
            self.hover = h;
            self.paint(ui)?;
        }
        Ok(())
    }
    pub fn wheel(&mut self, ui: &mut Ui, by: f32) -> Result<()> {
        let to = (self.scroll - by * 92.0).clamp(0.0, self.tall);
        if to != self.scroll {
            self.scroll = to;
            self.paint(ui)?;
        }
        Ok(())
    }
    pub fn key(&mut self, ui: &mut Ui, c: char) -> Result<()> {
        match c {
            '\u{8}' => drop(self.filter.pop()),
            '\u{1b}' => self.filter.clear(),
            c if !c.is_control() && self.tab == 0 => self.filter.push(c),
            _ => return Ok(()),
        }
        self.scroll = 0.0;
        self.paint(ui)
    }
    pub fn click(&mut self, ui: &mut Ui) -> Result<Vec<Do>> {
        let mut out = vec![];
        match self.hover.clone() {
            Some(Hit::Tab(t)) => {
                self.tab = t;
                self.scroll = 0.0;
                self.startups = sys::startups();
            }
            Some(Hit::Row(id)) => {
                if !self.chosen.remove(&id) {
                    self.chosen.insert(id);
                }
            }
            Some(Hit::Sort(s)) => self.sort = s,
            Some(Hit::AllHidden) => {
                let ids: Vec<String> = self.ordered().iter().filter(|g| !g.guarded && g.windows.is_empty()).map(|g| g.app.id.clone()).collect();
                self.chosen.extend(ids);
            }
            Some(h @ (Hit::Quit | Hit::Force)) => {
                out = self.groups.iter().filter(|g| self.chosen.contains(&g.app.id)).map(|g| Do::Quit(g.clone(), h == Hit::Force)).collect();
                self.note = if h == Hit::Force { String::new() } else { "Asked them to quit. One that is still open may be asking whether to save.".into() };
                self.chosen.clear();
            }
            Some(Hit::Clear) => self.chosen.clear(),
            Some(Hit::Startup(i)) => {
                let s = self.startups[i].clone();
                if sys::set_startup(&s, !s.on) {
                    self.startups[i].on = !s.on;
                }
            }
            None => {}
        }
        self.paint(ui)?;
        Ok(out)
    }
}
