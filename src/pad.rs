//! All apps: every app on pages of glass over the whole screen.
use crate::sys::App;
use crate::win::*;
use smooth_compose::glass::ui_color;
use smooth_compose::parts::glide;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::Vector2;

const ICON: f32 = 72.0;
const HEAD: f32 = 96.0;
const FOOT: f32 = 60.0;
const SLIDE: Spring = Spring::new(15.0, 0.95);

pub struct Pad {
    over: Overlay,
    glass: Glass,
    shade: SpriteVisual,
    strip: ContainerVisual,
    /// Drawn row by row when they come near; a bit for each row that is as it should be.
    pages: Vec<Option<(Layer, u32)>>,
    /// Icons came in just now, more may follow.
    fed: Option<Instant>,
    mark: Layer,
    field: Layer,
    dots: Layer,
    /// What was on the screen, blurred once. Blurring it live would cost every frame of a slide.
    behind: Layer,
    pub shown: bool,
    text: String,
    all: Vec<App>,
    list: Vec<App>,
    page: usize,
    pick: Option<usize>,
    size: (f32, f32),
    grid: (usize, usize),
    turned: Instant,
    swipe: crate::swipe::Swipe,
}

/// How much smaller the picture behind the glass is.
const SMALL: i32 = 8;
/// Blur a small picture thoroughly and put some life back into its colours.
fn soften(p: &mut crate::sys::Pixels) {
    let (w, h) = (p.w as usize, p.h as usize);
    let mut to = p.bgra.clone();
    let run = |from: &[u8], to: &mut [u8], lines: usize, len: usize, next: usize, line: usize| {
        const R: usize = 5;
        for l in 0..lines {
            for c in 0..3 {
                let at = |i: usize| (l * line + i.min(len - 1) * next) * 4 + c;
                let mut sum = from[at(0)] as u32 * (R as u32 + 1) + (1..=R).map(|i| from[at(i)] as u32).sum::<u32>();
                for i in 0..len {
                    to[at(i)] = (sum / (2 * R as u32 + 1)) as u8;
                    sum = sum + from[at(i + R + 1)] as u32 - from[at(i.saturating_sub(R))] as u32;
                }
            }
        }
    };
    for _ in 0..3 {
        run(&p.bgra, &mut to, h, w, 1, w);
        run(&to, &mut p.bgra, w, h, w, 1);
    }
    for q in p.bgra.chunks_exact_mut(4) {
        let l = (q[0] as f32 + q[1] as f32 * 4.0 + q[2] as f32 * 2.0) / 7.0;
        for v in &mut q[..3] {
            *v = (l + (*v as f32 - l) * 1.4).clamp(0.0, 255.0) as u8;
        }
        q[3] = 255;
    }
}

/// How many columns and rows fit.
fn grid(w: f32, h: f32) -> (usize, usize) {
    ((((w - 120.0) / 176.0) as usize).clamp(3, 10), (((h - HEAD - FOOT) / 134.0) as usize).clamp(2, 7))
}

impl Pad {
    pub fn new(ui: &Ui) -> Result<Pad> {
        let u = ui.scale;
        let top = (crate::bar::TALL * u).round();
        let r = rect(ui.screen.x, ui.screen.y + top, ui.screen.w, ui.screen.h - top);
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen All apps", ex, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        glass.move_to(Shape { rect: rect(-2.0, -2.0, r.w + 4.0, r.h + 4.0), radius: 0.0 }, None)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let c = &ui.gfx.compositor;
        let (shade, strip) = (c.CreateSpriteVisual()?, c.CreateContainerVisual()?);
        shade.SetSize(Vector2 { X: r.w, Y: r.h })?;
        let (mark, field, dots, behind) = (ui.gfx.layer()?, ui.gfx.layer()?, ui.gfx.layer()?, ui.gfx.layer()?);
        let kids = glass.content.Children()?;
        kids.InsertAtTop(&shade)?;
        kids.InsertAtTop(&strip)?;
        kids.InsertAtTop(&field.visual)?;
        kids.InsertAtTop(&dots.visual)?;
        strip.Children()?.InsertAtTop(&mark.visual)?;
        let size = (r.w / u, r.h / u);
        let mut p = Pad { over, glass, shade, strip, pages: vec![], fed: None, mark, field, dots, behind, shown: false, text: String::new(), all: vec![], list: vec![], page: 0, pick: None, grid: grid(size.0, size.1), size, turned: Instant::now(), swipe: Default::default() };
        p.restyle(ui)?;
        Ok(p)
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    fn per(&self) -> usize {
        self.grid.0 * self.grid.1
    }
    /// How many apps are on the first page.
    pub fn first(&self) -> usize {
        self.per()
    }
    pub fn restyle(&mut self, ui: &Ui) -> Result<()> {
        let backdrop = match ui.style.backdrop {
            Backdrop::Live => Backdrop::Wallpaper(self.behind.brush().cast()?),
            _ => Backdrop::Solid,
        };
        self.glass.style(&GlassStyle { backdrop, shadow: ui.style.shadow.clone(), shadow_reach: ui.style.shadow_reach }, &ui.pal)?;
        let c = if ui.pal.dark { Color::BLACK.alpha(0.28) } else { Color::WHITE.alpha(0.22) };
        self.shade.SetBrush(&ui.gfx.compositor.CreateColorBrushWithColor(ui_color(c))?)?;
        let (w, h) = self.cell();
        self.mark.paint(w, h, ui.scale, |p| p.fill(p.area().inset(8.0, 2.0), 20.0, ui.pal.text.alpha(0.12)))?;
        self.stale();
        Ok(())
    }
    fn cell(&self) -> (f32, f32) {
        (((self.size.0 - 120.0) / self.grid.0 as f32).min(190.0), ((self.size.1 - HEAD - FOOT) / self.grid.1 as f32).min(160.0))
    }
    /// Where the `i`th of a page goes.
    fn spot(&self, i: usize) -> Rect {
        let (w, h) = self.cell();
        let x = (self.size.0 - w * self.grid.0 as f32) / 2.0;
        rect(x + (i % self.grid.0) as f32 * w, HEAD + (i / self.grid.0) as f32 * h, w, h)
    }
    fn stale(&mut self) {
        self.pages.iter_mut().flatten().for_each(|p| p.1 = 0);
    }
    pub fn open(&mut self, ui: &mut Ui, apps: &[App]) -> Result<()> {
        self.all = apps.to_vec();
        self.text.clear();
        self.shown = true;
        self.fill(ui)?;
        if matches!(ui.style.backdrop, Backdrop::Live) {
            let (w, h) = ((self.size.0 * ui.scale) as i32, (self.size.1 * ui.scale) as i32);
            if let Some(mut p) = crate::sys::screen(ui.screen.x as i32, ui.screen.bottom() as i32 - h, w, h, SMALL) {
                soften(&mut p);
                self.behind.paint(p.w as f32, p.h as f32, 1.0, |q| q.raw(p.w, p.h, &p.bgra))?;
                self.behind.stretch()?;
            }
        }
        unsafe {
            let _ = ShowWindow(self.over.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.over.hwnd);
        }
        self.glass.fade_in(Duration::from_millis(170))
    }
    pub fn close(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.glass.hide()?;
            hide(self.over.hwnd);
            // Each page is as big as the screen.
            self.drop_pages()?;
            (self.all, self.list) = Default::default();
        }
        Ok(())
    }
    fn drop_pages(&mut self) -> Result<()> {
        for (l, _) in self.pages.drain(..).flatten() {
            self.strip.Children()?.Remove(&l.visual)?;
        }
        Ok(())
    }
    /// The apps that fit what was typed, from the first page on.
    fn fill(&mut self, ui: &mut Ui) -> Result<()> {
        let q = self.text.trim().to_lowercase();
        self.list = if q.is_empty() {
            self.all.clone()
        } else {
            let mut v: Vec<(i32, &App)> = self.all.iter().map(|a| (crate::spot::score(&a.name.to_lowercase(), &q), a)).filter(|a| a.0 > 0).collect();
            v.sort_by_key(|a| -a.0);
            v.into_iter().map(|a| a.1.clone()).collect()
        };
        self.page = 0;
        self.pick = (!q.is_empty() && !self.list.is_empty()).then_some(0);
        let n = self.list.len().div_ceil(self.per()).max(1);
        for (l, _) in self.pages.drain(n.min(self.pages.len())..).flatten() {
            self.strip.Children()?.Remove(&l.visual)?;
        }
        self.pages.resize_with(n, || None);
        self.stale();
        glide(&self.strip, 0.0, 0.0, None)?;
        while self.row(ui, 0)? {}
        self.marked(ui, None)?;
        self.head(ui)
    }
    fn due(&self, n: usize) -> Option<usize> {
        let done = self.pages[n].as_ref().map_or(0, |p| p.1);
        (0..self.grid.1).find(|r| done & 1 << r == 0)
    }
    /// Draw the next row of a page that needs it, if there is one.
    fn row(&mut self, ui: &mut Ui, n: usize) -> Result<bool> {
        let Some(r) = self.due(n) else { return Ok(false) };
        let (cols, w) = (self.grid.0, self.size.0);
        let first = self.spot(r * cols);
        if self.pages[n].is_none() {
            let l = ui.gfx.layer()?;
            // As large as the screen: Windows puts that together much faster than anything smaller.
            l.paint(w, self.size.1, ui.scale, |_| {})?;
            glide(&l.visual, n as f32 * w * ui.scale, 0.0, None)?;
            self.strip.Children()?.InsertAtTop(&l.visual)?;
            self.pages[n] = Some((l, 0));
        }
        let of: Vec<App> = self.list.iter().skip(n * self.per() + r * cols).take(cols).cloned().collect();
        let pics: Vec<_> = of.iter().map(|a| ui.icon(&a.launch)).collect();
        let pal = ui.pal;
        let Some((layer, _)) = &self.pages[n] else { return Ok(false) };
        layer.paint_strip(first.y, first.h, ui.scale, |p| {
            if self.list.is_empty() && r == 0 {
                p.text("No app with that name", p.area(), tc(18.0, 500, pal.dim));
            }
            for (i, (a, b)) in of.iter().zip(&pics).enumerate() {
                let c = self.spot(i);
                let r = rect(c.cx() - ICON / 2.0, (c.h - ICON) / 2.0 - 13.0, ICON, ICON);
                match b {
                    Some(b) => p.image_quick(b, r),
                    None => p.fill(r.inset(6.0, 6.0), 14.0, pal.text.alpha(0.10)),
                }
                p.text(&a.name, rect(c.x + 10.0, r.bottom() + 6.0, c.w - 20.0, 20.0), tc(13.0, 500, pal.text));
            }
        })?;
        self.pages[n].as_mut().unwrap().1 |= 1 << r;
        Ok(true)
    }
    /// The search field above and the dots below.
    fn head(&mut self, ui: &Ui) -> Result<()> {
        let pal = ui.pal;
        let u = ui.scale;
        glide(&self.field.visual, ((self.size.0 / 2.0 - 150.0) * u).round(), 30.0 * u, None)?;
        self.field.paint(300.0, 38.0, u, |p| {
            let f = p.area();
            p.fill(f, 14.0, pal.text.alpha(0.10));
            p.stroke(f.inset(0.5, 0.5), 13.5, 0.8, pal.line);
            p.icon('\u{E721}', rect(8.0, 0.0, 28.0, f.h), 14.0, pal.dim);
            let t = rect(40.0, 0.0, f.w - 54.0, f.h);
            if self.text.is_empty() {
                p.text("Search", t, ts(15.0, 400, pal.dim));
            } else {
                p.text(&self.text, t, ts(15.0, 500, pal.text));
                let x = t.x + p.measure(&self.text, 15.0, 500).min(t.w) + 1.5;
                p.fill(rect(x, 10.0, 1.6, 18.0), 0.8, pal.accent);
            }
        })?;
        self.point(ui)
    }
    fn point(&self, ui: &Ui) -> Result<()> {
        let (n, a) = (self.pages.len(), self.dot(0));
        glide(&self.dots.visual, (a.x * ui.scale).round(), a.y * ui.scale, None)?;
        self.dots.paint(a.w * n as f32, a.h, ui.scale, |p| {
            for i in (0..n).filter(|_| n > 1) {
                p.circle((i as f32 + 0.5) * a.w, a.h / 2.0, 4.0, ui.pal.text.alpha(if i == self.page { 0.95 } else { 0.32 }));
            }
        })
    }
    fn dot(&self, i: usize) -> Rect {
        let n = self.pages.len() as f32;
        rect(self.size.0 / 2.0 - n * 10.0 + i as f32 * 20.0, self.size.1 - 44.0, 20.0, 24.0)
    }
    fn marked(&self, ui: &Ui, on: Option<Spring>) -> Result<()> {
        match self.pick {
            Some(i) => {
                let r = self.spot(i % self.per());
                glide(&self.mark.visual, ((i / self.per()) as f32 * self.size.0 + r.x) * ui.scale, r.y * ui.scale, on)?;
                self.mark.visual.SetOpacity(1.0)
            }
            None => self.mark.visual.SetOpacity(0.0),
        }
    }
    fn turn(&mut self, ui: &mut Ui, to: usize) -> Result<()> {
        let to = to.min(self.pages.len() - 1);
        if to != self.page {
            self.page = to;
            self.turned = Instant::now();
            while self.row(ui, to)? {}
            glide(&self.strip, -(to as f32) * self.size.0 * ui.scale, 0.0, Some(SLIDE))?;
            self.point(ui)?;
        }
        Ok(())
    }
    /// Pictures have come in for these.
    pub fn pictures(&mut self, which: &[String]) {
        let (per, cols) = (self.per(), self.grid.0);
        self.fed = Some(Instant::now());
        for (i, a) in self.list.iter().enumerate() {
            if which.contains(&a.launch) {
                if let Some(Some(p)) = self.pages.get_mut(i / per) {
                    p.1 &= !(1 << (i % per / cols));
                }
            }
        }
    }
    /// Draw one row that is due: of this page, then of its neighbours. Returns whether that was all.
    pub fn tick(&mut self, ui: &mut Ui) -> Result<bool> {
        if !self.shown {
            return Ok(true);
        }
        // Draw a row once with all its icons, not once for each.
        if self.fed.is_some_and(|t| t.elapsed() < Duration::from_millis(70)) {
            return Ok(false);
        }
        let near = [Some(self.page), Some(self.page + 1), self.page.checked_sub(1)];
        match near.into_iter().flatten().find(|n| *n < self.pages.len() && self.due(*n).is_some()) {
            // A neighbour can wait until the sliding is over.
            Some(n) if n == self.page || self.turned.elapsed() > Duration::from_millis(450) => self.row(ui, n).map(|_| false),
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }
    pub fn typed(&mut self, ui: &mut Ui, c: char) -> Result<()> {
        if c == '\u{8}' {
            if self.text.pop().is_none() {
                return Ok(());
            }
        } else if c.is_control() || self.text.len() > 60 || (c == ' ' && self.text.is_empty()) {
            return Ok(());
        } else {
            self.text.push(c);
        }
        self.fill(ui)
    }
    pub fn key(&mut self, ui: &mut Ui, k: u16) -> Result<Do> {
        let (cols, per, n) = (self.grid.0 as isize, self.per(), self.list.len());
        let by = match k {
            0x1B if !self.text.is_empty() => {
                self.text.clear();
                self.fill(ui)?;
                return Ok(Do::Nothing);
            }
            0x1B => {
                self.close()?;
                return Ok(Do::Nothing);
            }
            0x0D => return self.start(self.pick),
            0x21 => {
                self.turn(ui, self.page.saturating_sub(1))?;
                return Ok(Do::Nothing);
            }
            0x22 => {
                self.turn(ui, self.page + 1)?;
                return Ok(Do::Nothing);
            }
            0x25 => -1,
            0x27 => 1,
            0x26 => -cols,
            0x28 => cols,
            _ => return Ok(Do::Nothing),
        };
        if n > 0 {
            let to = match self.pick.filter(|p| p / per == self.page) {
                None => (self.page * per) as isize,
                Some(p) => p as isize + by,
            };
            self.pick = Some(to.clamp(0, n as isize - 1) as usize);
            self.turn(ui, self.pick.unwrap() / per)?;
            self.marked(ui, None)?;
        }
        Ok(Do::Nothing)
    }
    fn start(&mut self, i: Option<usize>) -> Result<Do> {
        let Some(a) = i.and_then(|i| self.list.get(i)).cloned() else { return Ok(Do::Nothing) };
        self.close()?;
        Ok(Do::Launch(a))
    }
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        let i = (0..self.per()).find(|i| self.spot(*i).inset(8.0, 2.0).contains(x, y))? + self.page * self.per();
        (i < self.list.len()).then_some(i)
    }
    pub fn moved(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        let i = self.at(x, y);
        if i.is_some() && i != self.pick {
            self.pick = i;
            self.marked(ui, None)?;
        }
        Ok(())
    }
    pub fn app_at(&self, x: f32, y: f32) -> Option<App> {
        self.at(x, y).and_then(|i| self.list.get(i)).cloned()
    }
    pub fn click(&mut self, ui: &mut Ui, x: f32, y: f32) -> Result<Do> {
        if let Some(i) = (0..self.pages.len()).find(|i| self.pages.len() > 1 && self.dot(*i).contains(x, y)) {
            self.turn(ui, i)?;
        } else if let Some(i) = self.at(x, y) {
            return self.start(Some(i));
        } else if y > HEAD {
            self.close()?;
        }
        Ok(Do::Nothing)
    }
    pub fn wheel(&mut self, ui: &mut Ui, by: i32) -> Result<()> {
        match self.swipe.take(by, Instant::now()) {
            0 => Ok(()),
            n => self.turn(ui, if n > 0 { self.page.saturating_sub(1) } else { self.page + 1 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn softens() {
        let px = |v: u8| [v, v, v, 0];
        let mut flat = crate::sys::Pixels { w: 20, h: 12, bgra: px(90).repeat(240) };
        soften(&mut flat);
        assert!(flat.bgra.chunks(4).all(|p| p == [90, 90, 90, 255]));
        let mut half = crate::sys::Pixels { w: 40, h: 4, bgra: [px(0).repeat(20), px(200).repeat(20)].concat().repeat(4) };
        soften(&mut half);
        let row: Vec<u8> = half.bgra[..160].chunks(4).map(|p| p[0]).collect();
        assert!(row.windows(2).all(|w| w[0] <= w[1]) && row[0] < 10 && row[39] > 190 && (80..120).contains(&row[20]));
    }
}
