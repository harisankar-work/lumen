//! The dock: icons on a strip of glass that swell under the pointer.
use crate::sys::{self, hw, App, Group, Win};
use crate::win::*;
use smooth_compose::glass::go;
use smooth_compose::play::hop;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const ICON: f32 = 48.0;
const PITCH: f32 = 58.0;
const PAD: f32 = 9.0;
const TALL: f32 = 68.0;
const FOOT: f32 = 7.0;
const GROW: f32 = 0.55;
const REACH: f32 = 138.0;
const VIEW: f32 = 190.0;
/// What comes before the programs: Search and Launchpad.
const LEAD: usize = 2;
const MOVE: Spring = Spring::new(19.0, 0.82);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    App,
    Search,
    Pad,
    Tasks,
    Trash,
    Gap,
}
struct Item {
    kind: Kind,
    app: App,
    pinned: bool,
    wins: Vec<isize>,
    /// Running, although it shows no window.
    ghost: bool,
    at: f32,
    props: CompositionPropertySet,
    holder: ContainerVisual,
    pic: Layer,
    dot: Layer,
    painted: (usize, bool, bool),
    tag: Layer,
    unread: u32,
}
/// An icon being carried about.
struct Drag {
    id: String,
    out: bool,
}

pub struct Dock {
    view: Overlay,
    pub input: HWND,
    glass: Glass,
    shine: Layer,
    shine_w: f32,
    lens: play_lens::Lens,
    items: Vec<Item>,
    label: Layer,
    labelled: Option<String>,
    /// A menu is where the name would be.
    hush: bool,
    hover: Option<usize>,
    inside: bool,
    down: Option<usize>,
    x: f32,
    pub hidden: bool,
    left_at: Option<Instant>,
    bottom: f32,
    front: isize,
    pub preview: Preview,
    hover_since: Instant,
    fullscreen: bool,
    drag: Option<Drag>,
    pressed_at: (f32, f32),
    /// Icons that keep hopping: until when, and whether for attention rather than for starting.
    hops: HashMap<String, (Instant, bool)>,
    called: Option<Instant>,
}

/// Where the pointer is and how much it matters, for expressions.
mod play_lens {
    use super::*;
    pub struct Lens {
        pub props: CompositionPropertySet,
        pub k: f32,
    }
    impl Lens {
        pub fn new(gfx: &Gfx) -> Result<Lens> {
            let props = gfx.compositor.CreatePropertySet()?;
            props.InsertScalar(h!("x"), 0.0)?;
            props.InsertScalar(h!("k"), 0.0)?;
            Ok(Lens { props, k: 0.0 })
        }
        pub fn on(&mut self, k: f32) -> Result<()> {
            self.k = k;
            go(&self.props, h!("k"), None, k, Some(Spring::new(22.0, 1.0)), Duration::ZERO)
        }
    }
}

/// How much wider everything gets in total while the pointer is over it, in DIPs.
const SPREAD: f32 = GROW * ICON / PITCH * REACH;

fn near(d: f32) -> (f32, f32) {
    let t = (1.0 - d.abs() / REACH).max(0.0);
    (GROW * t * t * (3.0 - 2.0 * t), SPREAD * d.signum() * (0.5 - t * t * t + t * t * t * t / 2.0))
}

impl Dock {
    pub fn new(ui: &Ui) -> Result<Dock> {
        let r = rect(ui.screen.x, ui.screen.bottom() - VIEW * ui.scale, ui.screen.w, VIEW * ui.scale);
        let view = Overlay::new(ui, create(APP, "Lumen Dock", THROUGH, WS_POPUP, r)?)?;
        let input = create(APP, "Lumen Dock input", LAYER, WS_POPUP, rect(0.0, 0.0, 10.0, 10.0))?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        glass.style(&ui.style, &ui.pal)?;
        view.root.Children()?.InsertAtTop(&glass.root)?;
        ui.edge(&glass, TALL)?;
        glass.set_anchor(0.5, 1.0)?;
        glass.move_to(Shape { rect: rect(r.w / 2.0, r.h - 100.0, 0.0, 10.0), radius: 22.0 * ui.scale }, None)?;
        glass.show()?;
        let shine = ui.gfx.layer()?;
        let box_ = ui.gfx.compositor.CreateContainerVisual()?;
        box_.Children()?.InsertAtTop(&shine.visual)?;
        glass.content.Children()?.InsertAtTop(&box_)?;
        shine.stretch()?;
        let label = ui.gfx.layer()?;
        label.visual.SetOpacity(0.0)?;
        view.root.Children()?.InsertAtTop(&label.visual)?;
        place(view.hwnd, r, true);
        Ok(Dock {
            view,
            input,
            glass,
            shine,
            shine_w: 0.0,
            lens: play_lens::Lens::new(&ui.gfx)?,
            items: vec![],
            label,
            labelled: None,
            hush: false,
            hover: None,
            inside: false,
            down: None,
            x: 0.0,
            hidden: false,
            left_at: None,
            bottom: ui.screen.bottom(),
            front: 0,
            preview: Preview::new(ui)?,
            hover_since: Instant::now(),
            fullscreen: false,
            drag: None,
            pressed_at: (0.0, 0.0),
            hops: HashMap::new(),
            called: None,
        })
    }
    /// Pictures have come in: draw the icons they are for.
    pub fn pictures(&mut self, ui: &mut Ui, which: &[String]) -> Result<()> {
        let fine = ui.scale * (1.0 + GROW);
        for i in self.items.iter().filter(|i| i.kind == Kind::App && which.contains(&i.app.launch)) {
            let img = ui.icon(&i.app.launch);
            i.pic.paint(ICON, ICON, fine, |p| draw(p, i.kind, &i.app, img.as_deref(), &ui.pal, ui.glass_icons))?;
            i.pic.stretch()?;
            i.pic.visual.SetSize(Vector2 { X: ICON * ui.scale, Y: ICON * ui.scale })?;
        }
        Ok(())
    }
    pub fn restyle(&mut self, ui: &mut Ui) -> Result<()> {
        self.glass.style(&ui.style, &ui.pal)?;
        ui.edge(&self.glass, TALL)?;
        ui.dress(&self.preview.glass)?;
        self.shine_w = 0.0;
        self.labelled = None;
        let old = std::mem::take(&mut self.items);
        for i in &old {
            self.view.root.Children()?.Remove(&i.holder)?;
        }
        Ok(())
    }
    fn width(&self) -> f32 {
        self.items.iter().map(|i| if i.kind == Kind::Gap { 18.0 } else { PITCH }).sum::<f32>() + PAD * 2.0 - (PITCH - ICON) + 2.0
    }
    /// Where the strip rests, in physical pixels of the screen.
    pub fn strip(&self, ui: &Ui) -> Rect {
        let (w, h) = (self.width() * ui.scale, TALL * ui.scale);
        rect(ui.screen.cx() - w / 2.0, self.bottom - (TALL + FOOT) * ui.scale, w, h)
    }

    /// Bring the icons up to date. `bottom`: the lower edge of the usable screen.
    pub fn update(&mut self, ui: &mut Ui, pins: &[App], wins: &[Win], alive: &[String], bottom: f32, front: isize) -> Result<()> {
        if bottom != self.bottom {
            self.bottom = bottom;
            place(self.view.hwnd, rect(ui.screen.x, bottom - VIEW * ui.scale, ui.screen.w, VIEW * ui.scale), true);
        }
        self.front = front;
        self.hops.retain(|id, (until, call)| *until > Instant::now() && !wins.iter().any(|w| w.app.id == *id && (!*call || w.hwnd == front)));
        if self.drag.is_some() {
            return Ok(());
        }
        let plain = |kind, name: &str| (kind, App { id: format!("lumen:{name}"), name: name.into(), launch: String::new() }, true);
        let mut want = vec![plain(Kind::Search, "Search"), plain(Kind::Pad, "Launchpad")];
        want.extend(pins.iter().map(|a| (Kind::App, a.clone(), true)));
        // Windows come front to back; new apps should join at the end and then stay where they are.
        let mut extra: Vec<&App> = vec![];
        for w in wins {
            if !pins.iter().any(|p| p.id == w.app.id) && !extra.iter().any(|a| a.id == w.app.id) {
                extra.push(&w.app);
            }
        }
        extra.sort_by_key(|a| self.items.iter().position(|i| i.app.id == a.id).unwrap_or(usize::MAX));
        want.extend(extra.into_iter().map(|a| (Kind::App, a.clone(), false)));
        want.push(plain(Kind::Gap, "gap"));
        want.push(plain(Kind::Tasks, "Task Manager"));
        want.push(plain(Kind::Trash, "Recycle Bin"));
        // More than fits: leave out the last of the unpinned ones.
        let room = ((ui.screen.w / ui.scale - 60.0) / PITCH) as usize;
        while want.len() > room.max(6) {
            let Some(i) = want.iter().rposition(|w| w.0 == Kind::App) else { break };
            want.remove(i);
        }
        let same = want.len() == self.items.len() && want.iter().zip(&self.items).all(|(a, b)| a.1.id == b.app.id && a.2 == b.pinned);
        if !same {
            let mut old: HashMap<String, Item> = self.items.drain(..).map(|i| (i.app.id.clone(), i)).collect();
            for (kind, app, pinned) in want {
                let item = match old.remove(&app.id) {
                    Some(i) => Item { pinned, ..i },
                    None => self.item(ui, kind, app, pinned)?,
                };
                self.items.push(item);
            }
            for i in old.values() {
                self.view.root.Children()?.Remove(&i.holder)?;
            }
            self.hover = None;
            self.down = None;
        }
        let u = ui.scale;
        self.arrange(ui)?;
        for i in &mut self.items {
            i.wins = wins.iter().filter(|w| w.app.id == i.app.id).map(|w| w.hwnd).collect();
            i.wins.sort();
            i.ghost = i.wins.is_empty() && alive.contains(&i.app.id);
            let state = (i.wins.len().min(3), i.ghost, i.wins.contains(&front));
            if i.painted != state && i.kind == Kind::App {
                i.painted = state;
                let (n, ghost, lit) = state;
                let pal = ui.pal;
                i.dot.paint(20.0, 6.0, u, |p| {
                    let col = if lit { pal.accent } else { pal.text.alpha(0.8) };
                    if ghost {
                        // A ring instead of a dot: there is something, but nothing to see.
                        p.arc(10.0, 3.0, 1.9, 1.1, 0.0, 1.0, pal.warn);
                    } else {
                        for k in 0..n {
                            p.circle(10.0 + (k as f32 - (n as f32 - 1.0) / 2.0) * 6.0, 3.0, 2.1, col);
                        }
                    }
                })?;
            }
        }
        if self.shine_w != self.width() {
            self.shine_w = self.width();
            self.fit(ui, true)?;
        }
        self.preview.refresh(wins);
        if self.hidden {
            // The taskbar likes to put itself on top of the sliver.
            self.touch(ui);
        }
        Ok(())
    }
    /// Everything to its place, except what is being carried.
    fn arrange(&mut self, ui: &Ui) -> Result<()> {
        let u = ui.scale;
        let mut x = ui.screen.w / u / 2.0 - self.width() / 2.0 + PAD;
        for i in &mut self.items {
            let at = if i.kind == Kind::Gap { x + (18.0 - (PITCH - ICON)) / 2.0 } else { x + ICON / 2.0 };
            x += if i.kind == Kind::Gap { 18.0 } else { PITCH };
            if i.at != at && self.drag.as_ref().is_none_or(|d| d.id != i.app.id) {
                let fresh = i.at < 0.0;
                i.at = at;
                go(&i.props, h!("b"), None, at * u, (!fresh).then_some(MOVE), Duration::ZERO)?;
            }
        }
        Ok(())
    }
    /// How much is unread, by the id of the program.
    pub fn badges(&mut self, ui: &Ui, of: &HashMap<String, u32>) -> Result<()> {
        for i in self.items.iter_mut().filter(|i| i.kind == Kind::App) {
            let n = of.get(&i.app.id).copied().unwrap_or(0);
            if n == i.unread {
                continue;
            }
            let fresh = i.unread == 0;
            i.unread = n;
            if n > 0 {
                let t = if n > 99 { "99+".to_string() } else { n.to_string() };
                let w = (ui.gfx.shared.measure(&t, 11.0, 700, None).0 + 10.0).max(18.0).ceil();
                i.tag.paint(w, 18.0, ui.scale * (1.0 + GROW), |p| {
                    p.fill(p.area(), 9.0, smooth_shapes::color::rgb(0xff3b30));
                    p.text(&t, p.area(), tc(11.0, 700, Color::WHITE));
                })?;
                i.tag.stretch()?;
                i.tag.visual.SetSize(Vector2 { X: w * ui.scale, Y: 18.0 * ui.scale })?;
                i.tag.visual.SetCenterPoint(Vector3 { X: w * ui.scale / 2.0, Y: 9.0 * ui.scale, Z: 0.0 })?;
                i.tag.visual.SetOffset(Vector3 { X: (ICON + 4.0 - w) * ui.scale, Y: -4.0 * ui.scale, Z: 0.0 })?;
            }
            if fresh || n == 0 {
                glass::scale(&i.tag.visual, Some(if n > 0 { 0.0 } else { 1.0 }), if n > 0 { 1.0 } else { 0.0 }, Some(Spring::new(24.0, 0.55)), Duration::ZERO)?;
            }
        }
        Ok(())
    }
    /// A window wants to be looked at.
    pub fn attention(&mut self, ui: &Ui, w: isize) -> Result<()> {
        if w != self.front {
            if let Some(i) = self.items.iter().find(|i| i.wins.contains(&w)) {
                self.hops.insert(i.app.id.clone(), (Instant::now() + Duration::from_millis(3600), true));
                self.called = Some(Instant::now());
                self.conceal(ui, false)?;
            }
        }
        Ok(())
    }
    /// One more hop for whoever is still at it. Returns whether anybody is.
    pub fn bounce(&self, ui: &Ui) -> Result<bool> {
        for i in self.items.iter().filter(|i| self.hops.contains_key(&i.app.id)) {
            hop(&i.pic.visual.cast()?, 22.0 * ui.scale, Duration::from_millis(720))?;
        }
        Ok(!self.hops.is_empty())
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    /// Carry the pressed icon to `x`, `y` (DIPs of the screen). Returns false when nothing is carried.
    pub fn carry(&mut self, ui: &Ui, x: f32, y: f32) -> Result<bool> {
        let u = ui.scale;
        if self.drag.is_none() {
            let Some(i) = self.down.filter(|i| self.items[*i].kind == Kind::App) else { return Ok(false) };
            if (x - self.pressed_at.0).hypot(y - self.pressed_at.1) < 8.0 {
                return Ok(true);
            }
            self.release()?;
            self.preview.hide()?;
            self.lens.on(0.0)?;
            self.hover = None;
            self.name(ui)?;
            self.drag = Some(Drag { id: self.items[i].app.id.clone(), out: false });
        }
        let id = self.drag.as_ref().unwrap().id.clone();
        let Some(i) = self.items.iter().position(|i| i.app.id == id) else {
            self.drag = None;
            return Ok(false);
        };
        let mut it = self.items.remove(i);
        let to = (LEAD + self.items.iter().filter(|o| o.kind == Kind::App && o.at < x).count()).min(self.items.len());
        // Pinned ones stay together, so that it lands where the gap is.
        let to = if it.pinned { to.min(LEAD + self.items.iter().filter(|o| o.kind == Kind::App && o.pinned).count()) } else { to };
        go(&it.props, h!("b"), None, x * u, None, Duration::ZERO)?;
        it.at = x;
        let rest = self.bottom / u - FOOT - TALL / 2.0;
        let up = (y - rest).clamp(8.0 - VIEW + FOOT + TALL, 0.0);
        go(&it.pic.visual, h!("Offset.Y"), None, up * u, None, Duration::ZERO)?;
        let out = it.pinned && up < -62.0;
        it.pic.visual.SetOpacity(if out { 0.5 } else { 1.0 })?;
        self.items.insert(to, it);
        self.drag.as_mut().unwrap().out = out;
        self.arrange(ui)?;
        Ok(true)
    }
    /// Let go. Gives the new row of pinned programs.
    pub fn put_down(&mut self, ui: &Ui) -> Result<Option<Vec<App>>> {
        let Some(d) = self.drag.take() else { return Ok(None) };
        let Some(at) = self.items.iter().position(|i| i.app.id == d.id) else { return Ok(None) };
        let it = &self.items[at];
        go(&it.pic.visual, h!("Offset.Y"), None, 0.0, Some(Spring::new(20.0, 0.6)), Duration::ZERO)?;
        it.pic.visual.SetOpacity(1.0)?;
        // Between pinned ones there are only pinned ones.
        let keep = self.items.iter().skip(at + 1).any(|i| i.pinned && i.kind == Kind::App);
        let pins = self.items.iter().enumerate().filter(|(n, i)| i.kind == Kind::App && if *n == at { !d.out && (i.pinned || keep) } else { i.pinned }).map(|(_, i)| i.app.clone()).collect();
        self.arrange(ui)?;
        if self.inside {
            self.lens.on(1.0)?;
        }
        Ok(Some(pins))
    }
    fn item(&self, ui: &mut Ui, kind: Kind, app: App, pinned: bool) -> Result<Item> {
        let c = ui.gfx.compositor.clone();
        let u = ui.scale;
        let props = c.CreatePropertySet()?;
        props.InsertScalar(h!("b"), 0.0)?;
        let holder = c.CreateContainerVisual()?;
        let swell = c.CreateContainerVisual()?;
        let (pic, dot, tag) = (ui.gfx.layer()?, ui.gfx.layer()?, ui.gfx.layer()?);
        let base = (VIEW - FOOT - TALL + 8.0) * u;
        let (r, k) = (REACH * u, ICON * u);
        let expr = |e: String| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
            x.SetReferenceParameter(h!("l"), &self.lens.props)?;
            x.SetReferenceParameter(h!("i"), &props)?;
            Ok(x)
        };
        let t = format!("Max(0, 1 - Abs(i.b - l.x) / {r})");
        holder.StartAnimation(h!("Offset"), &expr(format!("Vector3(i.b - {} + l.k * {} * Clamp((i.b - l.x) * 100, -1, 1) * (0.5 - {t} * {t} * {t} + {t} * {t} * {t} * {t} / 2), {base}, 0)", k / 2.0, SPREAD * u))?)?;
        let big = format!("1 + l.k * {GROW} * {t} * {t} * (3 - 2 * {t})");
        swell.SetSize(Vector2 { X: k, Y: k })?;
        swell.SetCenterPoint(Vector3 { X: k / 2.0, Y: k, Z: 0.0 })?;
        if kind != Kind::Gap {
            swell.StartAnimation(h!("Scale"), &expr(format!("Vector3({big}, {big}, 1)"))?)?;
        }
        let img = if kind == Kind::App { ui.icon(&app.launch) } else { None };
        let pal = ui.pal;
        let plate = ui.glass_icons;
        // Sharp even when it is at its largest.
        let fine = u * (1.0 + GROW);
        pic.paint(ICON, ICON, fine, |p| draw(p, kind, &app, img.as_deref(), &pal, plate))?;
        pic.stretch()?;
        pic.visual.SetSize(Vector2 { X: k, Y: k })?;
        pic.visual.SetCenterPoint(Vector3 { X: k / 2.0, Y: k, Z: 0.0 })?;
        dot.paint(20.0, 6.0, u, |_| {})?;
        dot.visual.SetOffset(Vector3 { X: (k - 20.0 * u) / 2.0, Y: k + 3.0 * u, Z: 0.0 })?;
        swell.Children()?.InsertAtTop(&pic.visual)?;
        tag.visual.SetScale(Vector3 { X: 0.0, Y: 0.0, Z: 1.0 })?;
        pic.visual.Children()?.InsertAtTop(&tag.visual)?;
        holder.Children()?.InsertAtTop(&swell)?;
        holder.Children()?.InsertAtTop(&dot.visual)?;
        self.view.root.Children()?.InsertBelow(&holder, &self.label.visual)?;
        Ok(Item { kind, app, pinned, wins: vec![], ghost: false, at: -1.0, props, holder, pic, dot, painted: (0, false, false), tag, unread: 0 })
    }
    /// Size the glass and the part that takes clicks to what is there.
    fn fit(&mut self, ui: &Ui, _anew: bool) -> Result<()> {
        let u = ui.scale;
        let extra = if self.inside { SPREAD } else { 0.0 };
        let w = self.width() + extra;
        let r = rect((ui.screen.w / u - w) / 2.0, VIEW - FOOT - TALL, w, TALL);
        self.glass.move_to(Shape { rect: r.scale(u), radius: 22.0 * u }, Some(Spring::new(24.0, 1.0)))?;
        // Two widths are enough: with and without the pointer.
        self.shine.paint(w, TALL, u, |p| ui.shine(p, p.area(), 22.0))?;
        let holder = self.shine.visual.Parent()?;
        self.glass.pin(&holder, w * u, TALL * u)?;
        self.touch(ui);
        Ok(())
    }
    fn touch(&self, ui: &Ui) {
        let u = ui.scale;
        let s = self.strip(ui);
        if self.fullscreen {
            return hide(self.input);
        }
        let r = if self.hidden {
            // A sliver at the very edge of the screen to call it back.
            rect(s.x, ui.screen.bottom() - 2.0, s.w, 2.0)
        } else if self.inside {
            let up = ICON * GROW * u;
            rect(s.x - SPREAD * u / 2.0, s.y - up, s.w + SPREAD * u, s.h + up + FOOT * u)
        } else {
            rect(s.x, s.y, s.w, s.h + FOOT * u)
        };
        place(self.input, r, true);
    }
    pub fn conceal(&mut self, ui: &Ui, away: bool) -> Result<()> {
        if self.hidden == away {
            return Ok(());
        }
        self.hidden = away;
        let to = if away { (TALL + FOOT + 40.0) * ui.scale } else { 0.0 };
        go(&self.view.root, h!("Offset.Y"), None, to, Some(if away { Spring::new(15.0, 1.0) } else { MOVE }), Duration::ZERO)?;
        self.touch(ui);
        Ok(())
    }
    /// Come up from below, on a screen it has just been brought to.
    pub fn rise(&self, ui: &Ui) -> Result<()> {
        go(&self.view.root, h!("Offset.Y"), Some((TALL + FOOT + 40.0) * ui.scale), 0.0, Some(MOVE), Duration::ZERO)
    }
    /// Nothing of ours over films and games.
    pub fn fullscreen(&mut self, ui: &Ui, on: bool) {
        if self.fullscreen != on {
            self.fullscreen = on;
            unsafe {
                let _ = ShowWindow(self.view.hwnd, if on { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
            self.touch(ui);
        }
    }
    /// Whether it should be in sight. Returns when to ask again.
    pub fn decide(&mut self, ui: &Ui, wins: &[Win], always_hide: bool) -> Result<()> {
        if self.inside || self.preview.shown || self.drag.is_some() || self.called.is_some_and(|t| t.elapsed() < Duration::from_millis(4200)) {
            return self.conceal(ui, false);
        }
        if self.left_at.is_some_and(|t| t.elapsed() < Duration::from_millis(450)) {
            return Ok(());
        }
        let s = self.strip(ui);
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
        }
        let (x, y) = (p.x as f32, p.y as f32);
        if !self.hidden && y >= s.y && x >= s.x && x < s.right() {
            return Ok(());
        }
        let covered = wins.iter().any(|w| !w.minimized && (w.rect.0 as f32) < s.right() && w.rect.2 as f32 > s.x && (w.rect.1 as f32) < s.bottom() && w.rect.3 as f32 > s.y + 2.0);
        self.conceal(ui, always_hide || covered)
    }

    fn at(&self, x: f32) -> Option<usize> {
        self.items.iter().position(|i| {
            let (g, m) = near(i.at - self.x);
            let (g, m) = (g * self.lens.k, m * self.lens.k);
            i.kind != Kind::Gap && (x - i.at - m).abs() <= ICON * (1.0 + g) / 2.0 + (PITCH - ICON) / 2.0
        })
    }
    fn middle(&self, i: usize) -> f32 {
        self.items[i].at + near(self.items[i].at - self.x).1 * self.lens.k
    }
    /// The pointer is at `x`, in DIPs of the screen.
    pub fn moved(&mut self, ui: &Ui, x: f32) -> Result<()> {
        if self.hidden {
            // Come up first; the pointer is still at the edge of the screen, below the icons.
            self.left_at = Some(Instant::now());
            return self.conceal(ui, false);
        }
        self.left_at = None;
        self.x = x;
        self.lens.props.InsertScalar(h!("x"), x * ui.scale)?;
        if !self.inside {
            self.inside = true;
            self.lens.on(1.0)?;
            self.fit(ui, false)?;
        }
        let h = self.at(x);
        if h != self.hover {
            self.hover = h;
            self.hover_since = Instant::now();
            if let Some(i) = h {
                if self.preview.shown && self.preview.app != self.items[i].app.id {
                    if self.items[i].wins.is_empty() {
                        self.preview.hide()?;
                    } else {
                        self.peek(ui, i)?;
                    }
                }
            }
        }
        self.name(ui)
    }
    pub fn hush(&mut self, ui: &Ui, on: bool) -> Result<()> {
        self.hush = on;
        self.name(ui)
    }
    fn name(&mut self, ui: &Ui) -> Result<()> {
        let want = self.hover.filter(|_| !self.preview.shown && !self.hush).map(|i| {
            let it = &self.items[i];
            if it.ghost {
                format!("{} · running with no window", it.app.name)
            } else {
                it.app.name.clone()
            }
        });
        let u = ui.scale;
        if want != self.labelled {
            if let Some(t) = &want {
                let w = ui.gfx.shared.measure(t, 13.0, 500, None).0.ceil() + 24.0;
                let pal = ui.pal;
                self.label.paint(w, 28.0, u, |p| {
                    p.fill(p.area(), 9.0, if pal.dark { smooth_shapes::color::rgb(0x26262c).alpha(0.94) } else { Color::WHITE.alpha(0.95) });
                    p.stroke(p.area(), 9.0, 1.0, pal.line);
                    p.text(t, p.area(), tc(13.0, 500, pal.text));
                })?;
            }
            go(&self.label.visual, h!("Opacity"), None, want.is_some() as u8 as f32, Some(Spring::new(30.0, 1.0)), Duration::ZERO)?;
            self.labelled = want;
        }
        if let Some(i) = self.hover {
            let w = self.label.visual.Size()?.X;
            let x = (self.middle(i) * u - w / 2.0).round();
            self.label.visual.SetOffset(Vector3 { X: x, Y: ((VIEW - FOOT - TALL + 8.0 - ICON * GROW - 38.0) * u).round(), Z: 0.0 })?;
        }
        Ok(())
    }
    pub fn left(&mut self, ui: &Ui) -> Result<()> {
        self.inside = false;
        self.left_at = Some(Instant::now());
        self.hover = None;
        self.release()?;
        self.lens.on(0.0)?;
        self.fit(ui, false)?;
        self.name(ui)
    }
    fn release(&mut self) -> Result<()> {
        if let Some(i) = self.down.take().and_then(|i| self.items.get(i)) {
            // Springs back past its size and settles.
            glass::scale(&i.pic.visual, None, 1.0, Some(Spring::new(24.0, 0.42)), Duration::ZERO)?;
        }
        Ok(())
    }
    pub fn press(&mut self, x: f32, y: f32) -> Result<()> {
        self.down = self.hover;
        self.pressed_at = (x, y);
        if let Some(i) = self.down {
            glass::scale(&self.items[i].pic.visual, None, 0.84, Some(Spring::new(34.0, 0.9)), Duration::ZERO)?;
        }
        Ok(())
    }
    pub fn click(&mut self, ui: &Ui, new: bool) -> Result<Do> {
        let was = self.down;
        self.release()?;
        let Some(i) = self.hover.filter(|h| new || was == Some(*h)) else { return Ok(Do::Nothing) };
        let it = &self.items[i];
        if it.kind == Kind::App && (it.wins.is_empty() || new) {
            // Goes on until a window appears.
            self.hops.insert(it.app.id.clone(), (Instant::now() + Duration::from_millis(if new { 100 } else { 6000 }), false));
            hop(&it.pic.visual.cast()?, 22.0 * ui.scale, Duration::from_millis(720))?;
        }
        Ok(match it.kind {
            Kind::Search => Do::Search,
            Kind::Pad => Do::Pad,
            Kind::Tasks => Do::Tasks(0),
            Kind::Trash => Do::Open("shell:RecycleBinFolder".into()),
            Kind::Gap => Do::Nothing,
            Kind::App if it.wins.is_empty() || new => Do::Launch(it.app.clone()),
            Kind::App if it.wins.len() == 1 => {
                let w = it.wins[0];
                self.preview.hide()?;
                if self.front == w && unsafe { !IsIconic(hw(w)).as_bool() } {
                    sys::minimize(w);
                    Do::Nothing
                } else {
                    Do::Activate(w)
                }
            }
            Kind::App => {
                self.peek(ui, i)?;
                Do::Nothing
            }
        })
    }
    pub fn menu(&mut self, groups: &[Group]) -> Vec<Entry> {
        let Some(it) = self.hover.map(|i| &self.items[i]) else { return vec![] };
        if it.kind != Kind::App {
            return vec![];
        }
        let mut m = vec![];
        for w in it.wins.iter().take(10) {
            let t = sys::title(hw(*w));
            m.push(entry(if t.chars().count() > 48 { t.chars().take(47).collect::<String>() + "…" } else { t }, Do::Activate(*w)));
        }
        if !m.is_empty() {
            m.push(line());
        }
        m.push(entry(if it.wins.is_empty() { "Open" } else { "New window" }, Do::Launch(it.app.clone())));
        m.push(Entry { ticked: it.pinned, ..entry("Keep in Dock", Do::Pin(it.app.clone(), !it.pinned)) });
        if let Some(g) = groups.iter().find(|g| g.app.id == it.app.id && !g.guarded) {
            m.push(line());
            m.push(entry(format!("Quit completely  ({})", bytes(g.mem)), Do::Quit(g.clone(), false)));
            m.push(entry("Force quit", Do::Quit(g.clone(), true)));
        }
        m
    }
    fn peek(&mut self, ui: &Ui, i: usize) -> Result<()> {
        let (wins, id) = (self.items[i].wins.clone(), self.items[i].app.id.clone());
        let x = self.middle(i) * ui.scale;
        let y = self.bottom - (TALL + FOOT + ICON * GROW - 6.0) * ui.scale;
        self.preview.show(ui, &id, &wins, x, y)?;
        self.name(ui)
    }
    /// Called a few times a second while the pointer is about.
    pub fn tick(&mut self, ui: &Ui) -> Result<()> {
        if let Some(i) = self.hover {
            if self.inside && !self.preview.shown && self.hover_since.elapsed() > Duration::from_millis(480) && !self.items[i].wins.is_empty() {
                self.peek(ui, i)?;
            }
        }
        self.preview.glass.tick(Instant::now())?;
        if self.preview.shown {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            let (x, y) = (p.x as f32, p.y as f32);
            let s = self.strip(ui);
            let near = self.preview.area.contains(x, y) || (x > s.x - 40.0 && x < s.right() + 40.0 && y > self.preview.area.bottom() - 30.0 * ui.scale);
            if near {
                self.preview.away = None;
            } else if self.preview.away.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(260) {
                self.preview.hide()?;
            }
        }
        Ok(())
    }
    pub fn busy(&self) -> bool {
        self.inside || self.preview.shown || self.left_at.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) || self.preview.glass.leaving()
    }
}

fn draw(p: &mut Painter, kind: Kind, app: &App, img: Option<&Bitmap>, pal: &smooth_shapes::color::Palette, plate: bool) {
    use smooth_shapes::color::rgb;
    let a = p.area();
    let tile = |p: &Painter, top: Color, low: Color, glyph: char| {
        let t = a.inset(3.5, 3.5);
        p.fill_gradient(t, 10.5, &[(0.0, top), (1.0, low)], false);
        p.fill_gradient(rect(t.x, t.y, t.w, t.h * 0.5), 10.5, &[(0.0, Color::WHITE.alpha(0.28)), (1.0, Color::WHITE.alpha(0.0))], false);
        p.stroke(t, 10.5, 0.8, Color::WHITE.alpha(0.35));
        p.icon(glyph, t, 21.0, Color::WHITE);
    };
    match kind {
        Kind::Search => tile(p, rgb(0x5ac8fa), rgb(0x0a6cff), '\u{E721}'),
        Kind::Pad => {
            tile(p, rgb(0xa9b2c3), rgb(0x59627a), ' ');
            for (i, c) in [0xff5f57, 0xfebc2e, 0x28c840, 0x0a84ff, 0xbf5af2, 0xff9f0a, 0x64d2ff, 0xffffff, 0xff375f].into_iter().enumerate() {
                p.fill(rect(a.cx() - 13.5 + (i % 3) as f32 * 9.7, a.cy() - 13.5 + (i / 3) as f32 * 9.7, 7.6, 7.6), 2.2, rgb(c));
            }
        }
        Kind::Tasks => tile(p, rgb(0x5a5a66), rgb(0x24242c), '\u{E9D9}'),
        Kind::Trash => tile(p, rgb(0xb8c0cc), rgb(0x6d7684), '\u{E74D}'),
        Kind::Gap => p.fill(rect(a.cx() - 0.5, 6.0, 1.0, a.h - 10.0), 0.5, pal.text.alpha(0.25)),
        Kind::App => match img {
            Some(b) if !plate => p.image_fit(b, a.inset(2.0, 2.0), 1.0),
            Some(b) => {
                let t = a.inset(2.0, 2.0);
                let w = Color::WHITE;
                // Icons that are a tile already only get the shine; the others get a pane to sit on.
                let solid = [(0.13, 0.13), (0.87, 0.13), (0.13, 0.87), (0.87, 0.87)].iter().all(|(x, y)| {
                    let at = ((b.h as f32 * y) as usize * b.w as usize + (b.w as f32 * x) as usize) * 4 + 3;
                    b.bgra.get(at).is_some_and(|v| *v > 200)
                });
                if solid {
                    p.image(b, t, 11.0, 1.0);
                } else {
                    let k = if pal.dark { 1.0 } else { 1.7 };
                    p.fill_gradient(t, 11.0, &[(0.0, w.alpha(0.30 * k)), (1.0, w.alpha(0.13 * k))], false);
                    p.image_fit(b, t.inset(6.0, 6.0), 1.0);
                }
                p.fill_gradient(rect(t.x, t.y, t.w, t.h * 0.48), 11.0, &[(0.0, w.alpha(0.26)), (1.0, w.alpha(0.02))], false);
                p.stroke(t.inset(0.5, 0.5), 10.5, 1.0, w.alpha(0.34));
                p.fill_gradient(rect(t.x + 9.0, t.y + 0.4, t.w - 18.0, 1.1), 0.5, &[(0.0, w.alpha(0.0)), (0.5, w.alpha(0.75)), (1.0, w.alpha(0.0))], true);
            }
            None => {
                tile(p, rgb(0x8e8e99), rgb(0x55555f), ' ');
                p.text(&app.name.chars().take(1).collect::<String>().to_uppercase(), a, tc(22.0, 600, Color::WHITE));
            }
        },
    }
}

/// Live pictures of a program's windows, above its icon.
pub struct Preview {
    over: Overlay,
    glass: Glass,
    page: Layer,
    thumbs: Thumbs,
    pub shown: bool,
    app: String,
    wins: Vec<isize>,
    area: Rect,
    away: Option<Instant>,
    cards: Vec<(Rect, Rect, isize)>,
    hover: Option<(usize, bool)>,
}
const EDGE: f32 = 40.0;
impl Preview {
    fn new(ui: &Ui) -> Result<Preview> {
        let over = Overlay::new(ui, create(APP, "Lumen Preview", LAYER, WS_POPUP, rect(0.0, 0.0, 10.0, 10.0))?)?;
        let glass = Glass::new(&ui.gfx, (10.0, 10.0))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let page = ui.gfx.layer()?;
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        let thumbs = Thumbs::new(over.hwnd.0 as isize);
        Ok(Preview { over, glass, page, thumbs, shown: false, app: String::new(), wins: vec![], area: Rect::default(), away: None, cards: vec![], hover: None })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    fn show(&mut self, ui: &Ui, app: &str, wins: &[isize], x: f32, y: f32) -> Result<()> {
        let u = ui.scale;
        let n = wins.len().clamp(1, 5);
        let (cw, ch) = (212.0, 158.0);
        let (w, h) = (n as f32 * cw + 12.0, ch + 12.0);
        let full = ((w + EDGE * 2.0) * u, (h + EDGE * 2.0) * u);
        let left = (x - full.0 / 2.0).clamp(-EDGE * u, (ui.screen.w - full.0 + EDGE * u).max(-EDGE * u));
        let r = rect((ui.screen.x + left).round(), (y - full.1 + EDGE * u).round(), full.0, full.1);
        self.wins = wins[..n.min(wins.len())].to_vec();
        self.app = app.into();
        self.cards = (0..n).map(|i| (rect(EDGE + 6.0 + i as f32 * cw, EDGE + 6.0, cw, ch), rect(EDGE + 6.0 + i as f32 * cw + cw - 30.0, EDGE + 11.0, 22.0, 22.0), self.wins[i])).collect();
        self.area = rect(r.x + EDGE * u, r.y + EDGE * u, w * u, h * u);
        self.hover = None;
        self.away = None;
        self.glass.resize_overlay(full.0, full.1)?;
        self.glass.move_to(Shape { rect: rect(EDGE, EDGE, w, h).scale(u), radius: 18.0 * u }, None)?;
        ui.lens(&self.glass, w, h)?;
        self.paint(ui)?;
        place(self.over.hwnd, r, true);
        if !self.shown {
            self.glass.pop_in((full.0 / 2.0, full.1 - EDGE * u), Duration::from_millis(170))?;
        }
        self.shown = true;
        let list: Vec<_> = self.cards.iter().map(|(c, _, w)| (*w, rect(c.x + 8.0, c.y + 34.0, c.w - 16.0, c.h - 42.0).scale(u))).collect();
        self.thumbs.show(&list, 8.0 * u);
        Ok(())
    }
    fn paint(&self, ui: &Ui) -> Result<()> {
        let Some(last) = self.cards.last() else { return Ok(()) };
        let pal = ui.pal;
        self.page.paint(last.0.right() + EDGE + 6.0, last.0.bottom() + EDGE + 6.0, ui.scale, |p| {
            for (i, (c, x, w)) in self.cards.iter().enumerate() {
                let on = self.hover.is_some_and(|h| h.0 == i);
                if on {
                    p.fill(c.inset(2.0, 2.0), 13.0, pal.text.alpha(0.12));
                }
                p.text(&sys::title(hw(*w)), rect(c.x + 11.0, c.y + 6.0, c.w - 44.0, 24.0), ts(12.5, 500, pal.text));
                if on {
                    p.circle(x.cx(), x.cy(), 9.0, if self.hover == Some((i, true)) { pal.bad } else { pal.text.alpha(0.18) });
                    p.icon('\u{E711}', *x, 8.5, pal.text);
                }
            }
        })
    }
    pub fn hide(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.thumbs.clear();
            self.glass.pop_out(Duration::from_millis(120))?;
            // The window goes at once: what is left of the glass is not worth a click that gets lost.
            hide(self.over.hwnd);
        }
        Ok(())
    }
    fn refresh(&mut self, all: &[Win]) {
        if self.shown && self.wins.iter().any(|w| !all.iter().any(|a| a.hwnd == *w)) {
            let _ = self.hide();
        }
    }
    pub fn moved(&mut self, ui: &Ui, x: f32, y: f32) -> Result<()> {
        let h = self.cards.iter().position(|c| c.0.contains(x, y)).map(|i| (i, self.cards[i].1.contains(x, y)));
        if h != self.hover {
            self.hover = h;
            self.paint(ui)?;
        }
        Ok(())
    }
    pub fn click(&mut self) -> Result<Do> {
        let Some((i, x)) = self.hover else { return Ok(Do::Nothing) };
        let w = self.cards[i].2;
        if x {
            return Ok(Do::Close(w));
        }
        self.hide()?;
        Ok(Do::Activate(w))
    }
}
