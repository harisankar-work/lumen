//! Control Centre: the basic switches and sliders, under the right end of the bar.
use crate::ctl::{ask, Cmd, State};
use crate::win::*;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WIDE: f32 = 330.0;
const SIDE: f32 = 40.0;
const TOP: f32 = 8.0;
const HIGH: f32 = 580.0;
const LIST: usize = 7;

#[derive(Clone, PartialEq, Debug)]
enum Hit {
    Outputs,
    Output(usize),
    Device(usize),
    AllDevices,
    Wifi,
    Networks,
    Bluetooth,
    Devices,
    Volume,
    Mute,
    Bright,
    Join(usize),
    Other,
    Back,
    Play,
    Next,
    Song,
    Quick(usize),
    Plane,
    Night,
    Saver,
    Quiet,
    Awake,
}
#[derive(Clone, Copy, PartialEq)]
enum Page {
    Main,
    Wifi,
    Bluetooth,
    Sound,
}
const QUICK: [(&str, char); 3] = [("Screenshot", '\u{E722}'), ("Project", '\u{EBC6}'), ("Lock", '\u{E72E}')];

pub struct Panel {
    over: Overlay,
    glass: Glass,
    page: Layer,
    pub shown: bool,
    pub state: State,
    page_of: Page,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    drag: Option<Hit>,
    /// What the sliders were set to by hand stays put for a moment.
    held: Option<Instant>,
}

impl Panel {
    pub fn new(ui: &Ui) -> Result<Panel> {
        let u = ui.scale;
        let (w, h) = (WIDE + SIDE * 2.0, HIGH + TOP + SIDE);
        let r = rect(ui.screen.right() - (w - SIDE + 10.0) * u, ui.screen.y + crate::bar::TALL * u, w * u, h * u);
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen Controls", ex, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        Ok(Panel { over, glass, page, shown: false, state: State::default(), page_of: Page::Main, hits: vec![], hover: None, drag: None, held: None })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        ui.dress(&self.glass)?;
        if self.shown {
            self.paint(ui, None)?;
        }
        Ok(())
    }
    pub fn open(&mut self, ui: &Ui, list: bool) -> Result<()> {
        self.shown = true;
        self.page_of = if list { Page::Wifi } else { Page::Main };
        self.hover = None;
        ask(if list { Cmd::Networks } else { Cmd::Look });
        self.paint(ui, None)?;
        unsafe {
            let _ = ShowWindow(self.over.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.over.hwnd);
        }
        self.glass.pop_in(((SIDE + WIDE - 60.0) * ui.scale, TOP * ui.scale), Duration::from_millis(170))
    }
    pub fn close(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.drag = None;
            self.glass.hide()?;
            hide(self.over.hwnd);
        }
        Ok(())
    }
    pub fn sing(&mut self, ui: &Ui, song: Option<crate::ctl::Song>) -> Result<()> {
        if song != self.state.song {
            self.state.song = song;
            if self.shown {
                self.paint(ui, Some(Spring::new(26.0, 0.95)))?;
            }
        }
        Ok(())
    }
    pub fn feed(&mut self, ui: &Ui, mut s: State) -> Result<()> {
        s.song = self.state.song.clone();
        if self.drag.is_some() || self.held.is_some_and(|t| t.elapsed() < Duration::from_millis(700)) {
            s.volume = self.state.volume;
            s.bright = self.state.bright;
        }
        if s != self.state {
            self.state = s;
            if self.shown {
                self.paint(ui, Some(Spring::new(26.0, 0.95)))?;
            }
        }
        Ok(())
    }
    fn paint(&mut self, ui: &Ui, on: Option<Spring>) -> Result<()> {
        let (pal, u) = (ui.pal, ui.scale);
        let (s, hover) = (self.state.clone(), self.hover.clone());
        let page = match self.page_of {
            Page::Wifi if s.wifi == Some(false) => Page::Main,
            Page::Bluetooth if s.bluetooth != Some(true) => Page::Main,
            p => p,
        };
        let list = page == Page::Wifi;
        let mut hits: Vec<(Rect, Hit)> = vec![];
        let mut end = 0.0;
        let mut sound = None;
        self.page.paint(WIDE + SIDE * 2.0, HIGH + TOP + SIDE, u, |p| {
            let hot = |h: &Hit| hover.as_ref() == Some(h);
            let (x, w) = (SIDE + 12.0, WIDE - 24.0);
            let mut y = TOP + 12.0;
            let card = |p: &Painter, r: Rect, lit: bool| {
                p.fill(r, 16.0, if lit { pal.track } else { pal.card });
                p.stroke(r, 16.0, 0.8, pal.line);
            };
            // Radios.
            let half = (w - 10.0) / 2.0;
            let word = |on: Option<bool>| match on { Some(true) => "On", Some(false) => "Off", None => "Not found" };
            let net = if s.wifi == Some(true) && s.bars.is_some_and(|b| b < 5) { s.network.clone() } else { None };
            let two = [
                ("Wi-Fi", '\u{E701}', s.wifi, net.unwrap_or_else(|| word(s.wifi).into()), Hit::Wifi, Hit::Networks),
                ("Bluetooth", '\u{E702}', s.bluetooth, word(s.bluetooth).into(), Hit::Bluetooth, Hit::Devices),
            ];
            for (i, (name, glyph, on, sub, flip, more)) in two.into_iter().enumerate() {
                let r = rect(x + i as f32 * (half + 10.0), y, half, 60.0);
                card(p, r, hot(&more) || (i == 0 && list) || (i == 1 && page == Page::Bluetooth));
                let c = rect(r.x + 10.0, r.cy() - 17.0, 34.0, 34.0);
                let lit = on == Some(true);
                p.circle(c.cx(), c.cy(), 17.0, if lit { pal.accent } else { pal.text.alpha(if hot(&flip) { 0.26 } else { 0.16 }) });
                p.icon(glyph, c, 15.0, if lit { Color::WHITE } else { pal.text });
                p.text(name, rect(r.x + 52.0, r.y + 11.0, r.w - 68.0, 19.0), ts(13.5, 600, pal.text));
                p.text(&sub, rect(r.x + 52.0, r.y + 30.0, r.w - 68.0, 17.0), ts(11.5, 400, pal.dim));
                p.icon('\u{E76C}', rect(r.right() - 20.0, r.y, 14.0, r.h), 8.0, pal.dim);
                if on.is_some() {
                    hits.push((c, flip));
                }
                hits.push((r, more));
            }
            y += 70.0;
            if list {
                let nets = s.nets.clone().unwrap_or_default();
                let n = nets.len().min(LIST);
                let r = rect(x, y, w, (n as f32 + 1.0) * 40.0 + if n == 0 { 40.0 } else { 0.0 } + 8.0);
                card(p, r, false);
                let mut yy = r.y + 4.0;
                if n == 0 {
                    p.text(if s.nets.is_some() { "Looking for networks…" } else { "Windows is not sharing the list" }, rect(r.x + 14.0, yy, r.w - 28.0, 40.0), ts(13.0, 400, pal.dim));
                    yy += 40.0;
                }
                for (i, net) in nets.iter().take(LIST).enumerate() {
                    let l = rect(r.x + 4.0, yy, r.w - 8.0, 40.0);
                    if hot(&Hit::Join(i)) {
                        p.fill(l, 12.0, pal.track);
                    }
                    p.icon(['\u{E872}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'][net.bars as usize], rect(l.x + 8.0, l.y, 26.0, l.h), 15.0, if net.on { pal.accent } else { pal.text });
                    p.text(&net.name, rect(l.x + 42.0, l.y, l.w - 130.0, l.h), ts(13.0, if net.on { 600 } else { 400 }, pal.text));
                    let t = if net.on { "Connected" } else if net.saved { "Saved" } else { "" };
                    p.text(t, rect(l.right() - 106.0, l.y, 74.0, l.h), tr(11.5, 400, pal.dim));
                    if net.locked {
                        p.icon('\u{E72E}', rect(l.right() - 26.0, l.y, 18.0, l.h), 10.0, pal.dim);
                    }
                    hits.push((l, Hit::Join(i)));
                    yy += 40.0;
                }
                let l = rect(r.x + 4.0, yy, r.w - 8.0, 40.0);
                if hot(&Hit::Other) {
                    p.fill(l, 12.0, pal.track);
                }
                p.text("Other networks…", rect(l.x + 12.0, l.y, l.w, l.h), ts(13.0, 500, pal.accent));
                hits.push((l, Hit::Other));
                end = r.bottom() + 12.0;
                return;
            }
            if page != Page::Main {
                // Rows of a sign, a name and a note.
                let (rows, last): (Vec<(char, String, &str, bool, Hit)>, _) = if page == Page::Sound {
                    (s.outs.iter().enumerate().map(|(i, o)| (if o.name.to_lowercase().contains("head") { '\u{E7F6}' } else { '\u{E7F5}' }, o.name.clone(), if o.on { "In use" } else { "" }, o.on, Hit::Output(i))).collect(), ("Back", Hit::Outputs))
                } else {
                    let d = s.devices.as_deref().unwrap_or(&[]);
                    (d.iter().enumerate().map(|(i, d)| (if d.sound { '\u{E7F6}' } else { '\u{E702}' }, d.name.clone(), if d.on { "Connected" } else { "" }, d.on, Hit::Device(i))).collect(), ("Bluetooth settings…", Hit::AllDevices))
                };
                let n = rows.len().min(LIST);
                let r = rect(x, y, w, (n.max(1) as f32 + 1.0) * 40.0 + 8.0);
                card(p, r, false);
                let mut yy = r.y + 4.0;
                if n == 0 {
                    p.text(if s.devices.is_none() && page == Page::Bluetooth { "Looking…" } else { "Nothing found" }, rect(r.x + 14.0, yy, r.w - 28.0, 40.0), ts(13.0, 400, pal.dim));
                    yy += 40.0;
                }
                for (g, name, note, on, hit) in rows.into_iter().take(LIST) {
                    let l = rect(r.x + 4.0, yy, r.w - 8.0, 40.0);
                    if hot(&hit) {
                        p.fill(l, 12.0, pal.track);
                    }
                    p.icon(g, rect(l.x + 8.0, l.y, 26.0, l.h), 15.0, if on { pal.accent } else { pal.text });
                    p.text(&name, rect(l.x + 42.0, l.y, l.w - 128.0, l.h), ts(13.0, if on { 600 } else { 400 }, pal.text));
                    p.text(note, rect(l.right() - 88.0, l.y, 76.0, l.h), tr(11.5, 400, pal.dim));
                    hits.push((l, hit));
                    yy += 40.0;
                }
                let l = rect(r.x + 4.0, yy, r.w - 8.0, 40.0);
                if hot(&last.1) {
                    p.fill(l, 12.0, pal.track);
                }
                p.text(last.0, rect(l.x + 12.0, l.y, l.w, l.h), ts(13.0, 500, pal.accent));
                hits.push((l, last.1));
                end = r.bottom() + 12.0;
                return;
            }
            // The two that are easily forgotten say whether they are on.
            for (i, (name, glyph, on, hit)) in [("Do Not Disturb", '\u{E7ED}', s.quiet, Hit::Quiet), ("Keep awake", '\u{EC32}', Some(s.awake), Hit::Awake)].into_iter().enumerate() {
                let r = rect(x + i as f32 * (half + 10.0), y, half, 52.0);
                card(p, r, hot(&hit));
                let c = rect(r.x + 10.0, r.cy() - 15.0, 30.0, 30.0);
                let lit = on == Some(true);
                p.circle(c.cx(), c.cy(), 15.0, if lit { pal.accent } else { pal.text.alpha(0.16) });
                p.icon(glyph, c, 14.0, if lit { Color::WHITE } else { pal.text });
                p.text(name, rect(r.x + 48.0, r.y + 8.0, r.w - 52.0, 18.0), ts(12.5, 600, pal.text));
                p.text(word(on), rect(r.x + 48.0, r.y + 26.0, r.w - 52.0, 16.0), ts(11.5, 400, pal.dim));
                hits.push((r, hit));
            }
            y += 62.0;
            // Sliders.
            let mut slide = |p: &Painter, y: f32, name: &str, v: u8, off: bool, glyph: char, hit: Hit, button: Option<Hit>| {
                let r = rect(x, y, w, 68.0);
                card(p, r, false);
                p.text(name, rect(r.x + 14.0, r.y + 8.0, 150.0, 18.0), ts(12.5, 600, pal.text));
                p.text(&if off { "Muted".into() } else { format!("{v}%") }, rect(r.right() - 94.0, r.y + 8.0, 80.0, 18.0), tr(12.0, 400, pal.dim));
                let b = rect(r.x + 14.0, r.y + 32.0, r.w - 28.0, 24.0);
                p.fill(b, 12.0, pal.text.alpha(0.14));
                let k = b.x + 12.0 + (b.w - 24.0) * v as f32 / 100.0;
                let full = rect(b.x, b.y, k + 12.0 - b.x, b.h);
                p.fill(full, 12.0, Color::WHITE.alpha(if off { 0.4 } else { 0.95 }));
                if !pal.dark {
                    // White on what may be white as well.
                    p.stroke(full, 12.0, 1.0, pal.text.alpha(0.22));
                }
                p.circle(k, b.cy(), 11.5, Color::WHITE);
                p.stroke(rect(k - 11.5, b.y + 0.5, 23.0, 23.0), 11.5, 0.8, Color::BLACK.alpha(0.18));
                let i = rect(b.x + 2.0, b.y, 24.0, 24.0);
                p.icon(glyph, i, 13.0, rgb(0x55555c));
                if let Some(h) = button {
                    if v > 14 {
                        hits.push((i, h));
                    }
                }
                hits.push((b.inset(-4.0, -7.0), hit));
            };
            if let Some((v, mute)) = s.volume {
                slide(p, y, "Sound", v, mute, if mute { '\u{E74F}' } else { '\u{E995}' }, Hit::Volume, Some(Hit::Mute));
                // Where the sound comes out.
                let to = s.outs.iter().find(|o| o.on).map(|o| o.name.clone()).unwrap_or_else(|| "Output".into());
                let to = to.split(" (").next().unwrap_or("").to_string();
                let r = rect(x + 70.0, y + 5.0, w - 170.0, 24.0);
                if hot(&Hit::Outputs) {
                    p.fill(r, 8.0, pal.track);
                }
                p.text(&format!("{to}  ›"), rect(r.x + 8.0, r.y, r.w - 12.0, r.h), ts(11.5, 500, pal.accent));
                sound = Some(r);
                y += 78.0;
            }
            if let Some(v) = s.bright {
                slide(p, y, "Brightness", v, false, '\u{E706}', Hit::Bright, None);
                y += 78.0;
            }
            if let Some(m) = &s.song {
                let r = rect(x, y, w, 60.0);
                card(p, r, hot(&Hit::Song));
                p.text(if m.title.is_empty() { "Playing" } else { &m.title }, rect(r.x + 14.0, r.y + 11.0, r.w - 138.0, 19.0), ts(13.0, 600, pal.text));
                p.text(&m.artist, rect(r.x + 14.0, r.y + 30.0, r.w - 138.0, 17.0), ts(11.5, 400, pal.dim));
                for (i, (g, h)) in [('\u{E892}', Hit::Back), (if m.playing { '\u{E769}' } else { '\u{E768}' }, Hit::Play), ('\u{E893}', Hit::Next)].into_iter().enumerate() {
                    let b = rect(r.right() - 118.0 + i as f32 * 36.0, r.cy() - 17.0, 34.0, 34.0);
                    if hot(&h) {
                        p.circle(b.cx(), b.cy(), 17.0, pal.track);
                    }
                    p.icon(g, b, 15.0, pal.text);
                    hits.push((b, h));
                }
                hits.push((r, Hit::Song));
                y += 70.0;
            }
            let q = (w - 20.0) / 3.0;
            for (i, (name, g, on, hit)) in [("Aeroplane", '\u{E709}', s.plane, Hit::Plane), ("Night light", '\u{E708}', s.night, Hit::Night), ("Battery saver", '\u{E867}', s.saver, Hit::Saver)].into_iter().enumerate() {
                let r = rect(x + i as f32 * (q + 10.0), y, q, 62.0);
                let lit = on == Some(true);
                card(p, r, hot(&hit));
                if lit {
                    p.fill(r, 16.0, pal.accent.alpha(if hot(&hit) { 1.0 } else { 0.9 }));
                }
                p.icon(g, rect(r.x, r.y + 8.0, r.w, 28.0), 17.0, if lit { Color::WHITE } else { pal.text });
                p.text(name, rect(r.x, r.y + 38.0, r.w, 16.0), tc(10.5, 500, if lit { Color::WHITE } else { pal.dim }));
                hits.push((r, hit));
            }
            y += 72.0;
            for (i, (name, g)) in QUICK.iter().enumerate() {
                let r = rect(x + i as f32 * (q + 10.0), y, q, 62.0);
                card(p, r, hot(&Hit::Quick(i)));
                p.icon(*g, rect(r.x, r.y + 8.0, r.w, 28.0), 17.0, pal.text);
                p.text(name, rect(r.x, r.y + 38.0, r.w, 16.0), tc(10.5, 500, pal.dim));
                hits.push((r, Hit::Quick(i)));
            }
            end = y + 62.0 + 12.0;
        })?;
        if let Some(r) = sound {
            hits.insert(0, (r, Hit::Outputs));
        }
        self.hits = hits;
        ui.lens(&self.glass, WIDE, HIGH)?;
        self.glass.move_to(Shape { rect: rect(SIDE, TOP, WIDE, end - TOP).scale(u), radius: 26.0 * u }, on)
    }
    fn slide(&mut self, ui: &Ui, x: f32) -> Result<()> {
        let v = ((x - (SIDE + 12.0 + 26.0)) / (WIDE - 24.0 - 52.0) * 100.0).round().clamp(0.0, 100.0) as u8;
        self.held = Some(Instant::now());
        match self.drag {
            Some(Hit::Volume) if self.state.volume.is_some_and(|s| s.0 != v || s.1) => {
                // Turning it up or down also ends the silence.
                if self.state.volume.is_some_and(|s| s.1) {
                    ask(Cmd::Mute);
                }
                self.state.volume = Some((v, false));
                ask(Cmd::Volume(v));
            }
            Some(Hit::Bright) if self.state.bright != Some(v.max(1)) => {
                self.state.bright = Some(v.max(1));
                ask(Cmd::Bright(v.max(1)));
            }
            _ => return Ok(()),
        }
        self.paint(ui, None)
    }
    pub fn volume(&self) -> Option<(u8, bool)> {
        self.state.volume
    }
    pub fn moved(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        if self.drag.is_some() {
            return self.slide(ui, x);
        }
        let h = self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1.clone());
        if h != self.hover {
            self.hover = h;
            self.paint(ui, None)?;
        }
        Ok(())
    }
    pub fn wheel(&mut self, ui: &Ui, up: bool) -> Result<()> {
        let step = |v: u8| if up { v.saturating_add(4).min(100) } else { v.saturating_sub(4) };
        self.held = Some(Instant::now());
        if let (Some(Hit::Bright), Some(b)) = (&self.hover, self.state.bright) {
            self.state.bright = Some(step(b).max(1));
            ask(Cmd::Bright(step(b).max(1)));
        } else if let (Some(Hit::Volume | Hit::Mute), Some((v, m))) = (&self.hover, self.state.volume) {
            self.state.volume = Some((step(v), m));
            ask(Cmd::Volume(step(v)));
        }
        self.paint(ui, None)
    }
    pub fn press(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        self.moved(ui, x, y)?;
        if let Some(h @ (Hit::Volume | Hit::Bright)) = self.hover.clone() {
            self.drag = Some(h);
            unsafe {
                SetCapture(self.over.hwnd);
            }
            self.slide(ui, x)?;
        }
        Ok(())
    }
    pub fn release(&mut self, ui: &Ui, x: f32, y: f32) -> Result<Do> {
        if self.drag.take().is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
            return Ok(Do::Nothing);
        }
        let r = self.glass.target().rect;
        if !r.contains(x * ui.scale, y * ui.scale) {
            self.close()?;
            return Ok(Do::Nothing);
        }
        let mut out = Do::Nothing;
        match self.hover.clone() {
            Some(Hit::Wifi) => {
                let on = self.state.wifi != Some(true);
                self.state.wifi = Some(on);
                ask(Cmd::Wifi(on));
            }
            Some(Hit::Bluetooth) => {
                let on = self.state.bluetooth != Some(true);
                self.state.bluetooth = Some(on);
                ask(Cmd::Bluetooth(on));
            }
            // Where a switch is missing, Windows' own page has to do.
            Some(Hit::Plane) => match self.state.plane {
                Some(on) => {
                    self.state.plane = Some(!on);
                    ask(Cmd::Plane(!on));
                }
                None => out = Do::Open("ms-settings:network-airplanemode".into()),
            },
            Some(Hit::Night) => match self.state.night {
                Some(on) => {
                    self.state.night = Some(!on);
                    ask(Cmd::Night(!on));
                }
                None => out = Do::Open("ms-settings:nightlight".into()),
            },
            Some(Hit::Saver) => match self.state.saver {
                Some(on) => {
                    self.state.saver = Some(!on);
                    ask(Cmd::Saver(!on));
                }
                None => out = Do::Open("ms-settings:batterysaver".into()),
            },
            Some(Hit::Quiet) => match self.state.quiet {
                Some(on) => {
                    self.state.quiet = Some(!on);
                    ask(Cmd::Quiet(!on));
                }
                None => out = Do::Open("ms-settings:notifications".into()),
            },
            Some(Hit::Awake) => {
                self.state.awake = !self.state.awake;
                ask(Cmd::Awake(self.state.awake));
            }
            Some(Hit::Networks) => {
                self.page_of = if self.page_of == Page::Wifi { Page::Main } else { Page::Wifi };
                ask(Cmd::Networks);
            }
            Some(Hit::Devices) => {
                self.page_of = if self.page_of == Page::Bluetooth { Page::Main } else { Page::Bluetooth };
                ask(Cmd::Devices);
            }
            Some(Hit::Device(i)) => {
                if let Some(d) = self.state.devices.as_ref().and_then(|d| d.get(i)) {
                    if d.sound {
                        ask(Cmd::Device(d.name.clone(), !d.on));
                    } else {
                        // Mice, keyboards and phones connect by themselves.
                        out = Do::Open("ms-settings:bluetooth".into());
                    }
                }
            }
            Some(Hit::AllDevices) => out = Do::Open("ms-settings:bluetooth".into()),
            Some(Hit::Outputs) => self.page_of = if self.page_of == Page::Sound { Page::Main } else { Page::Sound },
            Some(Hit::Output(i)) => {
                if let Some(o) = self.state.outs.get(i) {
                    ask(Cmd::Output(o.id.clone()));
                }
            }
            Some(Hit::Mute) => ask(Cmd::Mute),
            Some(Hit::Join(i)) => {
                if let Some(n) = self.state.nets.as_ref().and_then(|n| n.get(i)) {
                    if n.saved && !n.on {
                        ask(Cmd::Join(n.name.clone()));
                    } else if !n.on {
                        // Windows asks for the password itself; it is none of our business.
                        out = Do::Open("ms-availablenetworks:".into());
                    }
                }
            }
            Some(Hit::Other) => out = Do::Open("ms-availablenetworks:".into()),
            Some(Hit::Back) => out = Do::Music(0),
            Some(Hit::Play) => out = Do::Music(1),
            Some(Hit::Next) => out = Do::Music(2),
            Some(Hit::Song) => out = Do::Music(3),
            Some(Hit::Quick(i)) => {
                out = match i {
                    0 => Do::Keys(&[0x5B, 0x10, 0x53]),
                    1 => Do::Keys(&[0x5B, 0x50]),
                    _ => Do::Power(Power::Lock),
                }
            }
            _ => {}
        }
        if !matches!(out, Do::Nothing) {
            self.close()?;
        } else {
            self.paint(ui, Some(Spring::new(26.0, 0.95)))?;
        }
        Ok(out)
    }
}
