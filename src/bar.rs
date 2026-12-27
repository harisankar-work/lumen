//! The menu bar along the top.
use crate::sys;
use crate::win::*;
use smooth_compose::*;
use smooth_shapes::{rect, Rect};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TALL: f32 = 30.0;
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
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Logo,
    App,
    Search,
    Tray(usize),
    Memory,
    Volume,
    Net,
    Battery,
    Controls,
    Clock,
}

pub struct Bar {
    over: Overlay,
    glass: Glass,
    page: Layer,
    pub state: State,
    hover: Option<Part>,
    hits: Vec<(Rect, Part)>,
    on: bool,
    tray: Vec<(std::rc::Rc<Bitmap>, String)>,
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
    pub fn new(ui: &Ui) -> Result<Bar> {
        let r = rect(0.0, 0.0, ui.screen.w, (TALL * ui.scale).round());
        let over = Overlay::new(ui, create(APP, "Lumen Bar", LAYER, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        glass.style(&ui.style, &ui.pal)?;
        // The rim shows only along the lower edge.
        glass.move_to(Shape { rect: rect(-4.0, -4.0, r.w + 8.0, r.h + 4.0), radius: 0.0 }, None)?;
        glass.show()?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        let b = Bar { over, glass, page, state: State::default(), hover: None, hits: vec![], on: true, tray: vec![] };
        b.reserve(ui, true);
        place(b.over.hwnd, r, true);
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
            d.rc = RECT { left: 0, top: 0, right: ui.screen.w as i32, bottom: (TALL * ui.scale).round() as i32 };
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            d.rc.top = 0;
            d.rc.bottom = (TALL * ui.scale).round() as i32;
            SHAppBarMessage(ABM_SETPOS, &mut d);
        }
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        self.glass.style(&ui.style, &ui.pal)?;
        self.paint(ui)
    }
    pub fn fullscreen(&mut self, on: bool) {
        if self.on == on {
            self.on = !on;
            unsafe {
                let _ = ShowWindow(self.over.hwnd, if on { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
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
    fn paint(&mut self, ui: &Ui) -> Result<()> {
        let (pal, s, hover) = (ui.pal, self.state.clone(), self.hover);
        let mut hits = vec![];
        let tray = &self.tray;
        // What a small icon is called shows where the title is.
        let tip = if let Some(Part::Tray(i)) = hover { tray.get(i).map(|t| t.1.clone()) } else { None };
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
            if let Some(t) = &tip {
                p.text(t, mid(x + 6.0, (p.size.0 * 0.46 - x).max(0.0)), ts(13.0, 500, ink));
            } else if s.title != s.app {
                p.text(&s.title, mid(x + 6.0, (p.size.0 * 0.46 - x).max(0.0)), ts(13.0, 400, pal.dim));
            }
            let mut r = p.size.0 - 8.0;
            let w = p.measure(&s.clock, 13.0, 600) + 20.0;
            r -= w;
            put(p, mid(r, w), Part::Clock);
            p.text(&s.clock, mid(r, w), tc(13.0, 600, ink));
            r -= 32.0;
            put(p, mid(r, 32.0), Part::Controls);
            p.icon('\u{E9E9}', mid(r, 32.0), 15.0, ink);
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
            for (i, (b, _)) in tray.iter().enumerate().take(12) {
                r -= 28.0;
                put(p, mid(r, 28.0), Part::Tray(i));
                p.image_fit(b, mid(r, 28.0).center(16.0, 16.0), 1.0);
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
