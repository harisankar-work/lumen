//! The menu bar along the top.
use crate::sys;
use crate::win::*;
use smooth_compose::glass::go;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TALL: f32 = 30.0;
/// Without a bounce, which would leave a gap above the bar.
const MOVE: Spring = Spring::new(22.0, 1.0);
pub const APPBAR: u32 = WM_APP + 7;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub app: String,
    pub title: String,
    pub memory: u8,
    pub volume: Option<(u8, bool)>,
    pub net: Option<u8>,
    pub battery: Option<(u8, bool)>,
    pub clock: String,
    /// How the keyboard is set, if there is a choice.
    pub keys: String,
    /// Who uses the microphone and the camera.
    pub mic: Vec<String>,
    pub cam: Vec<String>,
    pub quiet: bool,
    pub awake: bool,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Logo,
    App,
    Search,
    Song,
    Tray(usize),
    Memory,
    Volume,
    Net,
    Battery,
    Controls,
    Clock,
    Keys,
    Eyes,
    Quiet,
    Awake,
}

pub struct Bar {
    over: Overlay,
    glass: Glass,
    page: Layer,
    pub state: State,
    hover: Option<Part>,
    hits: Vec<(Rect, Part)>,
    /// Out of the way, for a film or because that is wanted; then it comes when called.
    pub away: bool,
    pub call: Call,
    gone_at: Option<Instant>,
    tray: Vec<(std::rc::Rc<Bitmap>, String)>,
    song: Option<crate::play::Tag>,
}

/// When a bar that is out of the way comes, and when it goes again.
#[derive(Default)]
pub struct Call {
    pub out: bool,
    since: Option<Instant>,
}
impl Call {
    /// `wanted`: the pointer rests at the edge, or on the bar once that is there. `needed`:
    /// something that needs the bar is open. True if it changed.
    pub fn look(&mut self, wanted: bool, needed: bool, now: Instant) -> bool {
        if self.out == (wanted || needed) {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        // Long enough not to come for a pointer that only passes, nor to go at a small slip.
        let wait = if needed { 0 } else if self.out { 400 } else { 400 };
        if now.duration_since(since) < Duration::from_millis(wait) {
            return false;
        }
        self.out = !self.out;
        self.since = None;
        true
    }
}

pub fn clock() -> String {
    use windows::Win32::Globalization::*;
    unsafe {
        let (mut d, mut t) = ([0u16; 64], [0u16; 64]);
        GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), None, w!("ddd d MMM"), Some(&mut d), PCWSTR::null());
        GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, None, Some(&mut t));
        format!("{}   {}", sys::from_wide(&d), sys::from_wide(&t))
    }
}

impl Bar {
    pub fn new(ui: &Ui, name: &str, away: bool) -> Result<Bar> {
        let r = rect(ui.screen.x, ui.screen.y, ui.screen.w, (TALL * ui.scale).round());
        let over = Overlay::new(ui, create(APP, name, LAYER, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        glass.style(&ui.style, &ui.pal)?;
        // The rim shows only along the lower edge.
        glass.move_to(Shape { rect: rect(-4.0, -4.0, r.w + 8.0, r.h + 4.0), radius: 0.0 }, None)?;
        glass.show()?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        let b = Bar { over, glass, page, state: State::default(), hover: None, hits: vec![], away, call: Call::default(), gone_at: None, tray: vec![], song: None };
        if !away {
            b.reserve(ui, true);
            place(b.over.hwnd, r, true);
        }
        Ok(b)
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    /// Ask Windows to keep other windows off the strip, or to stop doing so.
    pub fn reserve(&self, ui: &Ui, on: bool) {
        unsafe {
            let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: self.over.hwnd, uCallbackMessage: APPBAR, uEdge: ABE_TOP, ..Default::default() };
            if !on {
                SHAppBarMessage(ABM_REMOVE, &mut d);
                return;
            }
            SHAppBarMessage(ABM_NEW, &mut d);
            d.rc = RECT { left: ui.screen.x as i32, top: ui.screen.y as i32, right: ui.screen.right() as i32, bottom: ui.screen.y as i32 + (TALL * ui.scale).round() as i32 };
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            d.rc.top = ui.screen.y as i32;
            d.rc.bottom = d.rc.top + (TALL * ui.scale).round() as i32;
            SHAppBarMessage(ABM_SETPOS, &mut d);
        }
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        self.glass.style(&ui.style, &ui.pal)?;
        self.paint(ui)
    }
    /// Out of the way or back for good. `full`: at once, there is a film or a game.
    pub fn stand(&mut self, ui: &Ui, away: bool, full: bool) -> Result<()> {
        if self.away == away {
            return Ok(());
        }
        self.away = away;
        // Otherwise it is still there, and goes when the pointer has left it.
        self.call = Call { out: away && !full, since: None };
        self.gone_at = None;
        if away && full {
            hide(self.over.hwnd);
            return Ok(());
        }
        go(&self.over.root, h!("Offset.Y"), None, 0.0, Some(MOVE), Duration::ZERO)?;
        self.raise(ui);
        Ok(())
    }
    fn raise(&self, ui: &Ui) {
        place(self.over.hwnd, rect(ui.screen.x, ui.screen.y, ui.screen.w, (TALL * ui.scale).round()), true);
    }
    /// Slide in or out, as `call` says.
    pub fn slide(&mut self, ui: &Ui) -> Result<()> {
        let up = -(TALL * ui.scale).round();
        if self.call.out {
            // Halfway out it turns round where it is.
            let from = self.gone_at.take().is_none().then_some(up);
            go(&self.over.root, h!("Offset.Y"), from, 0.0, Some(MOVE), Duration::ZERO)?;
            self.raise(ui);
        } else {
            go(&self.over.root, h!("Offset.Y"), None, up, Some(MOVE), Duration::ZERO)?;
            self.gone_at = Some(Instant::now());
        }
        Ok(())
    }
    /// Take the window away once it is out of sight.
    pub fn settle(&mut self) {
        if self.gone_at.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) {
            self.gone_at = None;
            hide(self.over.hwnd);
        }
    }
    pub fn set(&mut self, ui: &Ui, s: State) -> Result<()> {
        if s != self.state {
            self.state = s;
            self.paint(ui)?;
        }
        Ok(())
    }
    pub fn set_tray(&mut self, ui: &Ui, t: Vec<(std::rc::Rc<Bitmap>, String)>) -> Result<()> {
        self.tray = t;
        self.hover = None;
        self.paint(ui)
    }
    pub fn set_song(&mut self, ui: &Ui, s: Option<crate::play::Tag>) -> Result<()> {
        if s != self.song {
            self.song = s;
            self.paint(ui)?;
        }
        Ok(())
    }
    /// The middle of the song's button.
    pub fn song_at(&self) -> Option<f32> {
        self.hits.iter().find(|h| h.1 == Part::Song).map(|h| h.0.cx())
    }
    fn paint(&mut self, ui: &Ui) -> Result<()> {
        let song = self.song.clone();
        let (pal, s, hover) = (ui.pal, self.state.clone(), self.hover);
        let mut hits = vec![];
        let tray = &self.tray;
        // What a small icon is called shows where the title is.
        let tip = match hover {
            Some(Part::Tray(i)) => tray.get(i).map(|t| t.1.clone()),
            Some(Part::Eyes) => Some([("Microphone", &s.mic), ("Camera", &s.cam)].iter().filter(|u| !u.1.is_empty()).map(|u| format!("{}: {}", u.0, u.1.join(", "))).collect::<Vec<_>>().join("   ")),
            Some(Part::Quiet) => Some("Do Not Disturb is on".into()),
            Some(Part::Awake) => Some("This computer is kept awake".into()),
            _ => None,
        };
        self.page.paint(ui.screen.w / ui.scale, TALL, ui.scale, |p| {
            let ink = pal.text;
            let mut put = |p: &Painter, r: Rect, part| {
                if hover == Some(part) {
                    p.fill(r.inset(1.0, 3.5), 6.0, ink.alpha(0.14));
                }
                hits.push((r, part));
            };
            let mid = |x, w| rect(x, 0.0, w, TALL);
            let mut x = 10.0;
            put(p, mid(x, 34.0), Part::Logo);
            p.icon('\u{E706}', mid(x, 34.0), 15.0, ink);
            x += 36.0;
            let name = if s.app.is_empty() { "Desktop" } else { &s.app };
            let w = p.measure(name, 13.5, 700).min(260.0) + 20.0;
            put(p, mid(x, w), Part::App);
            p.text(name, mid(x + 10.0, w - 18.0), ts(13.5, 700, ink));
            x += w + 4.0;
            let mut r = p.size.0 - 8.0;
            let w = p.measure(&s.clock, 13.0, 600) + 20.0;
            r -= w;
            put(p, mid(r, w), Part::Clock);
            p.text(&s.clock, mid(r, w), tc(13.0, 600, ink));
            r -= 32.0;
            put(p, mid(r, 32.0), Part::Controls);
            p.icon('\u{E9E9}', mid(r, 32.0), 15.0, ink);
            // Orange for the microphone, green for the camera.
            let eyes = [(!s.mic.is_empty(), 0xff9f0a), (!s.cam.is_empty(), 0x30d158)];
            let n = eyes.iter().filter(|e| e.0).count() as f32;
            if n > 0.0 {
                let w = n * 11.0 + 9.0;
                r -= w;
                put(p, mid(r, w), Part::Eyes);
                for (i, e) in eyes.iter().filter(|e| e.0).enumerate() {
                    p.circle(r + 10.0 + i as f32 * 11.0, TALL / 2.0, 3.6, smooth_shapes::color::rgb(e.1));
                }
            }
            if let Some((n, plugged)) = s.battery {
                let t = format!("{n}%");
                let w = p.measure(&t, 12.5, 500) + 44.0;
                r -= w;
                put(p, mid(r, w), Part::Battery);
                let k = (n as u32 + 5) / 10;
                let glyph = match (plugged, k) {
                    (false, 10) => 0xE83F,
                    (false, k) => 0xE850 + k,
                    (true, 10) => 0xEA93,
                    (true, 9) => 0xE83E,
                    (true, k) => 0xE85A + k,
                };
                p.text(&t, mid(r + 8.0, w - 38.0), tr(12.5, 500, ink));
                p.icon(char::from_u32(glyph).unwrap_or(' '), mid(r + w - 30.0, 24.0), 17.0, if n <= 15 && !plugged { pal.bad } else { ink });
            }
            r -= 32.0;
            put(p, mid(r, 32.0), Part::Net);
            p.icon(match s.net { None => '\u{F384}', Some(5) => '\u{E839}', Some(0 | 1) => '\u{E872}', Some(2) => '\u{E873}', Some(3) => '\u{E874}', _ => '\u{E701}' }, mid(r, 32.0), 15.0, ink);
            if let Some((v, mute)) = s.volume {
                r -= 32.0;
                put(p, mid(r, 32.0), Part::Volume);
                p.icon(match (mute, v) { (true, _) => '\u{E74F}', (_, 0) => '\u{E992}', (_, 1..=33) => '\u{E993}', (_, 34..=66) => '\u{E994}', _ => '\u{E995}' }, mid(r, 32.0), 15.0, ink);
            }
            if !s.keys.is_empty() {
                let w = p.measure(&s.keys, 12.0, 600) + 18.0;
                r -= w;
                put(p, mid(r, w), Part::Keys);
                p.text(&s.keys, mid(r, w), tc(12.0, 600, ink));
            }
            for (on, glyph, part) in [(s.quiet, '\u{E7ED}', Part::Quiet), (s.awake, '\u{EC32}', Part::Awake)] {
                if on {
                    r -= 28.0;
                    put(p, mid(r, 28.0), part);
                    p.icon(glyph, mid(r, 28.0), 14.0, ink);
                }
            }
            let t = format!("{}%", s.memory);
            let w = p.measure(&t, 12.5, 500) + 40.0;
            r -= w;
            put(p, mid(r, w), Part::Memory);
            let col = if s.memory >= 90 { pal.bad } else if s.memory >= 78 { pal.warn } else { ink };
            p.ring(r + 16.0, TALL / 2.0, 6.2, 2.4, s.memory as f32 / 100.0, col, ink.alpha(0.22));
            p.text(&t, mid(r + 28.0, w - 30.0), ts(12.5, 500, ink));
            r -= 32.0;
            put(p, mid(r, 32.0), Part::Search);
            p.icon('\u{E721}', mid(r, 32.0), 14.0, ink);
            if let Some(m) = &song {
                let t = p.measure(&m.title, 12.5, 500).min(130.0) + 2.0;
                r -= t + 38.0;
                put(p, mid(r, t + 38.0), Part::Song);
                let c = mid(r + 8.0, 18.0).center(18.0, 18.0);
                match (&m.cover, m.playing) {
                    (Some(b), true) => p.image(b, c, 4.0, 1.0),
                    (None, true) => p.icon('\u{E8D6}', c, 14.0, ink),
                    (_, false) => p.icon('\u{E769}', c, 12.0, pal.dim),
                }
                p.text(&m.title, mid(r + 32.0, t), ts(12.5, 500, if m.playing { ink } else { pal.dim }));
            }
            for (i, (b, _)) in tray.iter().enumerate().take(12) {
                r -= 28.0;
                put(p, mid(r, 28.0), Part::Tray(i));
                p.image_fit(b, mid(r, 28.0).center(16.0, 16.0), 1.0);
            }
            let room = ((p.size.0 * 0.46).min(r - 12.0) - x).max(0.0);
            if let Some(t) = &tip {
                p.text(t, mid(x + 6.0, room), ts(13.0, 500, ink));
            } else if s.title != s.app {
                p.text(&s.title, mid(x + 6.0, room), ts(13.0, 400, pal.dim));
            }
        })?;
        self.hits = hits;
        Ok(())
    }
    pub fn moved(&mut self, ui: &Ui, x: f32) -> Result<()> {
        let h = self.hits.iter().find(|h| h.0.contains(x, 5.0)).map(|h| h.1);
        self.hovered(ui, h)
    }
    pub fn hovered(&mut self, ui: &Ui, h: Option<Part>) -> Result<()> {
        if h != self.hover {
            self.hover = h;
            self.paint(ui)?;
        }
        Ok(())
    }
    pub fn part(&self) -> Option<(Part, Rect)> {
        self.hover.and_then(|h| self.hits.iter().find(|i| i.1 == h)).map(|i| (i.1, i.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comes_and_goes() {
        let (mut c, t) = (Call::default(), Instant::now());
        let ms = |n| t + Duration::from_millis(n);
        // Only passing by.
        assert!(!c.look(true, false, ms(0)) && !c.look(true, false, ms(200)) && !c.look(false, false, ms(220)));
        assert!(!c.look(true, false, ms(300)) && !c.look(true, false, ms(500)));
        assert!(c.look(true, false, ms(720)) && c.out);
        // A small slip off the bar.
        assert!(!c.look(false, false, ms(800)) && !c.look(false, false, ms(1100)) && !c.look(true, false, ms(1150)));
        assert!(!c.look(false, false, ms(1200)) && c.look(false, false, ms(1600)) && !c.out);
        // Launchpad does not wait.
        assert!(c.look(false, true, ms(1700)) && c.out && !c.look(false, true, ms(9000)));
    }
}
