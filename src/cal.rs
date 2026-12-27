//! A month at a glance, under the clock.
use crate::sys;
use crate::win::*;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

const CELL: f32 = 38.0;
const WIDE: f32 = CELL * 7.0 + 28.0;
const HIGH: f32 = 390.0;
const SIDE: f32 = 40.0;
const TOP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Before,
    After,
    Today,
    Notes,
}

pub struct Cal {
    over: Overlay,
    glass: Glass,
    page: Layer,
    pub shown: bool,
    /// Year, and month from 1.
    at: (i32, u32),
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    swipe: crate::swipe::Swipe,
}

/// Days since 1 January 1970, in the calendar used today.
fn day(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - (m <= 2) as i64;
    let (era, m) = (y.div_euclid(400), m as i64);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
/// 0 is Monday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}
fn step((y, m): (i32, u32), by: i32) -> (i32, u32) {
    let n = y * 12 + m as i32 - 1 + by;
    (n.div_euclid(12), n.rem_euclid(12) as u32 + 1)
}
fn length(at: (i32, u32)) -> u32 {
    let n = step(at, 1);
    (day(n.0, n.1, 1) - day(at.0, at.1, 1)) as u32
}
/// A date the way this person writes it.
pub fn date(y: i32, m: u32, d: u32, form: PCWSTR) -> String {
    let t = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, ..Default::default() };
    let mut b = [0u16; 80];
    unsafe {
        GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(&t), form, Some(&mut b), PCWSTR::null());
    }
    sys::from_wide(&b)
}
fn first_day() -> i64 {
    let mut b = [0u16; 4];
    unsafe {
        GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b));
    }
    sys::from_wide(&b).parse().unwrap_or(0)
}

impl Cal {
    pub fn new(ui: &Ui) -> Result<Cal> {
        let u = ui.scale;
        let (w, h) = (WIDE + SIDE * 2.0, HIGH + TOP + SIDE);
        let r = rect(ui.screen.right() - (w - SIDE + 10.0) * u, ui.screen.y + crate::bar::TALL * u, w * u, h * u);
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen Calendar", ex, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        Ok(Cal { over, glass, page, shown: false, at: (2026, 1), hits: vec![], hover: None, swipe: Default::default() })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        ui.dress(&self.glass)?;
        if self.shown { self.paint(ui, None) } else { Ok(()) }
    }
    pub fn open(&mut self, ui: &Ui) -> Result<()> {
        let t = unsafe { GetLocalTime() };
        self.at = (t.wYear as i32, t.wMonth as u32);
        self.hover = None;
        self.shown = true;
        self.paint(ui, None)?;
        unsafe {
            let _ = ShowWindow(self.over.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.over.hwnd);
        }
        self.glass.pop_in(((SIDE + WIDE - 40.0) * ui.scale, TOP * ui.scale), Duration::from_millis(170))
    }
    pub fn close(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.glass.hide()?;
            hide(self.over.hwnd);
        }
        Ok(())
    }
    fn paint(&mut self, ui: &Ui, on: Option<Spring>) -> Result<()> {
        let (pal, at, hover) = (ui.pal, self.at, self.hover);
        let t = unsafe { GetLocalTime() };
        let now = (t.wYear as i32, t.wMonth as u32, t.wDay as u32);
        let start = first_day();
        let first = day(at.0, at.1, 1);
        let lead = (weekday(first) - start).rem_euclid(7);
        let rows = (lead + length(at) as i64 + 6) / 7;
        let mut hits = vec![];
        let mut end = 0.0;
        self.page.paint(WIDE + SIDE * 2.0, HIGH + TOP + SIDE, ui.scale, |p| {
            let (x, y) = (SIDE + 14.0, TOP + 14.0);
            p.text(&date(now.0, now.1, now.2, w!("dddd")), rect(x + 4.0, y, 230.0, 18.0), ts(13.0, 600, pal.accent));
            p.text(&date(now.0, now.1, now.2, w!("d MMMM yyyy")), rect(x + 4.0, y + 18.0, 250.0, 28.0), ts(20.0, 600, pal.text));
            let y = y + 58.0;
            p.fill(rect(x, y, CELL * 7.0, 1.0), 0.0, pal.line);
            let y = y + 9.0;
            p.text(&date(at.0, at.1, 1, w!("MMMM yyyy")), rect(x + 6.0, y, 160.0, 30.0), ts(14.0, 600, pal.text));
            for (i, (g, h)) in [('\u{E76B}', Hit::Before), ('\u{E915}', Hit::Today), ('\u{E76C}', Hit::After)].into_iter().enumerate() {
                let b = rect(x + CELL * 7.0 - 96.0 + i as f32 * 32.0, y, 30.0, 30.0);
                if hover == Some(h) {
                    p.circle(b.cx(), b.cy(), 15.0, pal.track);
                }
                if h == Hit::Today {
                    p.circle(b.cx(), b.cy(), 3.5, pal.text);
                } else {
                    p.icon(g, b, 11.0, pal.text);
                }
                hits.push((b, h));
            }
            let y = y + 36.0;
            for c in 0..7 {
                // 5 January 1970 was a Monday.
                let name: String = date(1970, 1, 5 + ((start + c) % 7) as u32, w!("ddd")).chars().take(2).collect();
                p.text(&name, rect(x + c as f32 * CELL, y, CELL, 20.0), tc(11.0, 600, pal.faint));
            }
            let y = y + 22.0;
            for i in 0..rows * 7 {
                let r = rect(x + (i % 7) as f32 * CELL, y + (i / 7) as f32 * 34.0, CELL, 34.0);
                let n = i - lead + 1;
                let len = length(at) as i64;
                let (n, inside) = if n < 1 { (n + length(step(at, -1)) as i64, false) } else if n > len { (n - len, false) } else { (n, true) };
                let today = inside && (at.0, at.1, n as u32) == now;
                if today {
                    p.circle(r.cx(), r.cy(), 15.5, pal.accent);
                }
                let weekend = weekday(first - lead + i) >= 5;
                let ink = if today { Color::WHITE } else if !inside { pal.faint.alpha(0.45) } else if weekend { pal.dim } else { pal.text };
                p.text(&n.to_string(), r, tc(13.5, if today { 700 } else { 500 }, ink));
            }
            let y = y + rows as f32 * 34.0 + 8.0;
            let b = rect(x, y, CELL * 7.0, 34.0);
            p.fill(b, 12.0, if hover == Some(Hit::Notes) { pal.track } else { pal.card });
            p.text("Windows notifications", b, tc(12.5, 500, pal.accent));
            hits.push((b, Hit::Notes));
            end = b.bottom() + 14.0;
        })?;
        self.hits = hits;
        ui.lens(&self.glass, WIDE, HIGH)?;
        self.glass.move_to(Shape { rect: rect(SIDE, TOP, WIDE, end - TOP).scale(ui.scale), radius: 26.0 * ui.scale }, on)
    }
    fn go(&mut self, ui: &Ui, by: i32) -> Result<()> {
        let to = step(self.at, by);
        if (1700..=9000).contains(&to.0) {
            self.at = to;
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
    pub fn wheel(&mut self, ui: &Ui, by: i32) -> Result<()> {
        match self.swipe.take(by, std::time::Instant::now()) {
            0 => Ok(()),
            n => self.go(ui, -n),
        }
    }
    pub fn click(&mut self, ui: &Ui, x: f32, y: f32) -> Result<Do> {
        self.moved(ui, x, y)?;
        match self.hover {
            Some(Hit::Before) => self.go(ui, -1)?,
            Some(Hit::After) => self.go(ui, 1)?,
            Some(Hit::Today) => {
                let t = unsafe { GetLocalTime() };
                self.at = (t.wYear as i32, t.wMonth as u32);
                self.go(ui, 0)?;
            }
            Some(Hit::Notes) => {
                self.close()?;
                return Ok(Do::Keys(&[0x5B, 0x4E]));
            }
            None if !self.glass.target().rect.contains(x * ui.scale, y * ui.scale) => self.close()?,
            None => {}
        }
        Ok(Do::Nothing)
    }
    pub fn key(&mut self, ui: &Ui, k: u16) -> Result<()> {
        match k {
            0x1B => self.close(),
            0x25 | 0x21 => self.go(ui, -1),
            0x27 | 0x22 => self.go(ui, 1),
            0x26 => self.go(ui, -12),
            0x28 => self.go(ui, 12),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn days() {
        assert_eq!(day(1970, 1, 1), 0);
        assert_eq!(day(2000, 3, 1), 11017);
        // Known: 26 December 2026 is a Saturday, 29 February 2024 was a Thursday.
        assert_eq!(weekday(day(2026, 12, 26)), 5);
        assert_eq!(weekday(day(2024, 2, 29)), 3);
        assert_eq!([(2024, 2), (2026, 2), (1900, 2), (2000, 2), (2026, 12), (2026, 4)].map(length), [29, 28, 28, 29, 31, 30]);
        assert_eq!((step((2026, 12), 1), step((2026, 1), -1), step((2026, 5), -12)), ((2027, 1), (2025, 12), (2025, 5)));
    }
}
