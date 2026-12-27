//! Menus made of the same glass as everything else.
use crate::win::*;
use smooth_compose::*;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Room for the shadow.
const EDGE: f32 = 40.0;
const PAD: f32 = 6.0;
const ROW: f32 = 28.0;
const GAP: f32 = 11.0;

pub struct Menu {
    over: Overlay,
    glass: Glass,
    page: Layer,
    mark: Layer,
    pub shown: bool,
    items: Vec<Entry>,
    rows: Vec<Rect>,
    pick: Option<usize>,
    size: (f32, f32),
    /// Who had the keyboard before.
    before: HWND,
    /// Where it was opened, and when it closed: a click on what opened it only closes it.
    from: (i32, i32),
    gone: Option<Instant>,
}

/// Where the rows go, from the top of the menu down, and how high they make it. They get closer
/// together when there is not enough `room`.
fn stack(items: &[Entry], w: f32, room: f32) -> (Vec<Rect>, f32) {
    let all: f32 = items.iter().map(|e| if e.text.is_empty() { GAP } else { ROW }).sum();
    let k = ((room - PAD * 2.0) / all.max(1.0)).min(1.0);
    let mut y = PAD;
    let rows = items.iter().map(|e| {
        let h = if e.text.is_empty() { GAP } else { ROW } * k;
        y += h;
        rect(PAD, y - h, w - PAD * 2.0, h)
    });
    (rows.collect(), y + PAD)
}
/// The next row that can be chosen, round and round.
fn next(items: &[Entry], from: Option<usize>, by: i32) -> Option<usize> {
    let n = items.len() as i32;
    let start = from.map_or(if by > 0 { -1 } else { n }, |i| i as i32);
    (1..=n).map(|i| (start + by * i).rem_euclid(n) as usize).find(|i| items[*i].on && !items[*i].text.is_empty())
}

fn row(p: &Painter, e: &Entry, r: Rect, ink: Color, soft: Color) {
    if e.ticked {
        p.icon('\u{E73E}', rect(r.x + 4.0, r.y, 22.0, r.h), 11.0, ink);
    }
    let (a, b) = e.text.split_once('\t').unwrap_or((&e.text, ""));
    p.text(a, rect(r.x + 28.0, r.y, r.w - 38.0, r.h), ts(13.0, 400, ink));
    p.text(b, rect(r.x + 28.0, r.y, r.w - 40.0, r.h), tr(12.0, 400, soft));
}

impl Menu {
    pub fn new(ui: &Ui) -> Result<Menu> {
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen Menu", ex, WS_POPUP, rect(0.0, 0.0, 10.0, 10.0))?)?;
        let glass = Glass::new(&ui.gfx, (10.0, 10.0))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        let mark = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&mark.visual)?;
        Ok(Menu { over, glass, page, mark, shown: false, items: vec![], rows: vec![], pick: None, size: (0.0, 0.0), before: HWND::default(), from: (0, 0), gone: None })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        ui.dress(&self.glass)
    }
    /// Below `x`, `y`, or above it and centred. Physical pixels.
    pub fn open(&mut self, ui: &Ui, items: Vec<Entry>, x: i32, y: i32, up: bool) -> Result<()> {
        if items.is_empty() || self.from == (x, y) && self.gone.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            return Ok(());
        }
        let u = ui.scale;
        let (px, py) = ((x as f32 - ui.screen.x) / u, (y as f32 - ui.screen.y) / u);
        let (sw, sh) = (ui.screen.w / u, ui.screen.h / u);
        let mut w = 0f32;
        for e in &items {
            let (a, b) = e.text.split_once('\t').unwrap_or((&e.text, ""));
            w = w.max(ui.gfx.width(a, 13.0, 400) + if b.is_empty() { 0.0 } else { ui.gfx.width(b, 12.0, 400) + 28.0 });
        }
        let w = (w + PAD * 2.0 + 28.0 + 16.0).clamp(170.0, 460.0).ceil();
        let room = if up { py - 34.0 } else { sh - py - 12.0 };
        let (rows, h) = stack(&items, w, room);
        let left = if up { px - w / 2.0 } else { px }.clamp(8.0, (sw - w - 8.0).max(8.0));
        let top = if up { py - h } else { py + 4.0 };
        (self.items, self.rows, self.size, self.pick, self.from) = (items, rows.into_iter().map(|r| rect(r.x + EDGE, r.y + EDGE, r.w, r.h)).collect(), (w, h), None, (x, y));
        let r = rect(ui.screen.x + (left - EDGE) * u, ui.screen.y + (top - EDGE) * u, (w + EDGE * 2.0) * u, (h + EDGE * 2.0) * u);
        self.glass.resize_overlay(r.w, r.h)?;
        self.glass.move_to(Shape { rect: rect(EDGE, EDGE, w, h).scale(u), radius: 14.0 * u }, None)?;
        ui.lens(&self.glass, 460.0, ui.screen.h / u)?;
        self.paint(ui)?;
        unsafe {
            if !self.shown {
                self.before = GetForegroundWindow();
            }
            self.shown = true;
            place(self.over.hwnd, r, true);
            let _ = SetForegroundWindow(self.over.hwnd);
        }
        self.glass.pop_in(((px - left + EDGE).clamp(EDGE, EDGE + w) * u, if up { EDGE + h } else { EDGE } * u), Duration::from_millis(120))
    }
    /// `back`: give the keyboard to whoever had it.
    pub fn close(&mut self, back: bool) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.gone = Some(Instant::now());
            self.items.clear();
            self.glass.hide()?;
            if back {
                unsafe {
                    let _ = SetForegroundWindow(self.before);
                }
            }
            hide(self.over.hwnd);
        }
        Ok(())
    }
    fn paint(&self, ui: &Ui) -> Result<()> {
        let pal = ui.pal;
        self.mark.visual.SetIsVisible(false)?;
        self.page.paint(self.size.0 + EDGE * 2.0, self.size.1 + EDGE * 2.0, ui.scale, |p| {
            for (e, r) in self.items.iter().zip(&self.rows) {
                if e.text.is_empty() {
                    p.fill(rect(r.x + 10.0, r.cy() - 0.5, r.w - 20.0, 1.0), 0.0, pal.line);
                } else {
                    row(p, e, *r, if e.on { pal.text } else { pal.faint }, pal.dim);
                }
            }
        })
    }
    /// The chosen row lies on top of the others, so that only this one is drawn when it changes.
    fn choose(&mut self, ui: &Ui, i: Option<usize>) -> Result<()> {
        if i == self.pick {
            return Ok(());
        }
        self.pick = i;
        let Some((e, r)) = i.and_then(|i| self.items.get(i).zip(self.rows.get(i))) else { return self.mark.visual.SetIsVisible(false) };
        let u = ui.scale;
        self.mark.paint(r.w, r.h, u, |p| {
            let a = rect(0.0, 0.0, r.w, r.h);
            p.fill(a, 9.0, ui.pal.accent);
            row(p, e, a, Color::WHITE, Color::WHITE.alpha(0.8));
        })?;
        self.mark.visual.SetOffset(windows_numerics::Vector3 { X: r.x * u, Y: (r.y * u).round(), Z: 0.0 })?;
        self.mark.visual.SetIsVisible(true)
    }
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows.iter().position(|r| r.contains(x, y)).filter(|i| self.items.get(*i).is_some_and(|e| e.on && !e.text.is_empty()))
    }
    pub fn moved(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        self.choose(ui, self.at(x, y))
    }
    fn take(&mut self) -> Result<Do> {
        let Some(d) = self.pick.and_then(|i| self.items.get(i)).map(|e| e.does.clone()) else { return Ok(Do::Nothing) };
        self.close(true)?;
        Ok(d)
    }
    pub fn click(&mut self, ui: &Ui, x: f32, y: f32) -> Result<Do> {
        self.moved(ui, x, y)?;
        if !rect(EDGE, EDGE, self.size.0, self.size.1).contains(x, y) {
            self.close(true)?;
        }
        self.take()
    }
    pub fn key(&mut self, ui: &Ui, k: u16) -> Result<Do> {
        match VIRTUAL_KEY(k) {
            VK_ESCAPE => self.close(true)?,
            VK_DOWN => self.choose(ui, next(&self.items, self.pick, 1))?,
            VK_UP => self.choose(ui, next(&self.items, self.pick, -1))?,
            VK_RETURN | VK_SPACE => return self.take(),
            // The next one that begins with this letter.
            _ if (0x30..=0x5A).contains(&k) => {
                let n = self.items.len();
                let from = self.pick.map_or(0, |i| i + 1);
                let is = |i: &usize| self.items[*i].on && self.items[*i].text.to_uppercase().starts_with(k as u8 as char);
                if let Some(i) = (0..n).map(|i| (from + i) % n).find(is) {
                    self.choose(ui, Some(i))?;
                }
            }
            _ => {}
        }
        Ok(Do::Nothing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rows() {
        let items = [entry("a", Do::Nothing), line(), Entry { on: false, ..entry("b", Do::Nothing) }, entry("c", Do::Nothing)];
        assert_eq!((next(&items, None, 1), next(&items, Some(0), 1), next(&items, Some(3), 1), next(&items, None, -1), next(&items, Some(0), -1)), (Some(0), Some(3), Some(0), Some(3), Some(3)));
        assert_eq!(next(&items[1..3], None, 1), None);
        let (r, h) = stack(&items, 200.0, 900.0);
        assert_eq!((h, r[3].bottom(), r[0].w), (ROW * 3.0 + GAP + PAD * 2.0, h - PAD, 188.0));
        assert!((stack(&items, 200.0, 60.0).1 - 60.0).abs() < 0.01);
    }
}
