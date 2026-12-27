//! What is playing: a small button in the bar and a card with the cover, where the song is and what
//! else plays. Windows collects this from the players and says when something changes, so nothing is
//! asked over and over.
use crate::film::clock;
use crate::sys::{self, App, Pixels};
use crate::win::*;
use smooth_compose::*;
use smooth_motion::Spring;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::GlobalSystemMediaTransportControlsSession as Session;
use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Where a song is. Players tell only now and then, so in between it is worked out.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// What the player last said, and when; to notice when it says something new.
    said: (i64, f64),
    pos: f64,
    at: Instant,
    /// 0 while it does not play.
    rate: f64,
}
impl Clock {
    fn now(&self, now: Instant) -> f64 {
        self.pos + now.saturating_duration_since(self.at).as_secs_f64() * self.rate
    }
    /// `age`: how long ago, in seconds, the player said so.
    fn next(old: Option<Clock>, said: (i64, f64), age: f64, len: f64, rate: f64, other: bool, now: Instant) -> Clock {
        let pos = match old {
            // Paused or resumed, but where it is was not said again.
            Some(o) if o.said == said => if other { 0.0 } else { o.now(now) },
            _ if rate > 0.0 && age > 0.0 && said.1 + age * rate <= len => said.1 + age * rate,
            _ => said.1,
        };
        Clock { said, pos, at: now, rate }
    }
}
#[derive(Clone)]
pub struct Song {
    /// The player, told apart from others of the same program.
    key: String,
    app: App,
    title: String,
    artist: String,
    album: String,
    cover: Option<Arc<Pixels>>,
    playing: bool,
    /// The one Windows' own media keys go to.
    first: bool,
    back: bool,
    next: bool,
    seek: bool,
    /// 0 for a live stream.
    len: f64,
    clock: Clock,
}
impl Song {
    fn title(&self) -> &str {
        if self.title.is_empty() { &self.app.name } else { &self.title }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    Toggle,
    Next,
    Back,
    Seek(f64),
}
enum Word {
    /// Players came or went.
    List,
    /// Of the player with this number: another song, or only its state.
    Song(u32),
    State(u32),
    Do(String, Cmd),
}

/// A player that hangs must not hold up the others.
macro_rules! wait {
    ($op:expr) => {{
        let (to, r) = channel();
        let op = $op;
        op.when(move |x| drop(to.send(x.map(drop))))?;
        r.recv_timeout(Duration::from_millis(1500)).map_err(|_| Error::from(E_FAIL))??;
        op.GetResults()?
    }};
}

struct Player {
    n: u32,
    s: Session,
    heard: (i64, i64, i64),
    start: f64,
    song: Song,
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.s.RemoveMediaPropertiesChanged(self.heard.0);
        let _ = self.s.RemovePlaybackInfoChanged(self.heard.1);
        let _ = self.s.RemoveTimelinePropertiesChanged(self.heard.2);
    }
}
fn secs(t: windows::Foundation::TimeSpan) -> f64 {
    t.Duration as f64 / 1e7
}
fn apple(key: &str) -> bool {
    key.starts_with("AppleInc.AppleMusic")
}
/// Apple Music says yes when asked to go somewhere in a song and stays where it is. Its own slider
/// works, also while the window is minimized, in the way screen readers use it.
fn slide(to: f64, len: f64) -> Result<()> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Accessibility::*;
    unsafe {
        let a: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        a.SetConnectionTimeout(1500)?;
        a.SetTransactionTimeout(1500)?;
        let is = a.CreatePropertyCondition(UIA_AutomationIdPropertyId, &windows::Win32::System::Variant::VARIANT::from("LCDScrubber"))?;
        let mut h = None;
        // Its small player is a window of its own.
        while let Ok(w) = FindWindowExW(None, h, w!("WinUIDesktopWin32WindowClass"), None) {
            h = Some(w);
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if !sys::exe_path(pid).is_some_and(|p| p.to_lowercase().ends_with("\\applemusic.exe")) {
                continue;
            }
            let Ok(bar) = a.ElementFromHandle(w).and_then(|e| e.FindFirst(TreeScope_Descendants, &is)) else { continue };
            let bar: IUIAutomationRangeValuePattern = bar.GetCurrentPatternAs(UIA_RangeValuePatternId)?;
            let most = bar.CurrentMaximum()?;
            return bar.SetValue((to / len.max(1.0) * most).clamp(0.0, most));
        }
        Err(E_FAIL.into())
    }
}
/// Apple Music puts the album behind the artist.
fn apart(artist: &mut String, album: &mut String) {
    if let (true, Some((a, b))) = (album.is_empty(), artist.split_once(" \u{2014} ")) {
        (*artist, *album) = (a.into(), b.into());
    }
}
/// The middle of a picture as a square.
fn square(p: Pixels) -> Pixels {
    let n = p.w.min(p.h);
    if p.w == p.h {
        return p;
    }
    let (x, y) = ((p.w - n) / 2, (p.h - n) / 2);
    let bgra = (y..y + n).flat_map(|r| &p.bgra[((r * p.w + x) * 4) as usize..((r * p.w + x + n) * 4) as usize]).copied().collect();
    Pixels { w: n, h: n, bgra }
}
impl Player {
    fn new(n: u32, s: Session, key: String, app: App, to: &Sender<Word>) -> Result<Player> {
        let (a, b, c) = (to.clone(), to.clone(), to.clone());
        let heard = (
            s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = a.send(Word::Song(n)); Ok(()) }))?,
            s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| { let _ = b.send(Word::State(n)); Ok(()) }))?,
            s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = c.send(Word::State(n)); Ok(()) }))?,
        );
        let clock = Clock { said: (i64::MIN, 0.0), pos: 0.0, at: Instant::now(), rate: 0.0 };
        let song = Song { key, app, title: String::new(), artist: String::new(), album: String::new(), cover: None, playing: false, first: false, back: false, next: false, seek: false, len: 0.0, clock };
        Ok(Player { n, s, heard, start: 0.0, song })
    }
    /// What the song is; true if it is another one.
    fn read_song(&mut self) -> Result<bool> {
        let m = wait!(self.s.TryGetMediaPropertiesAsync()?);
        let mut new = (m.Title()?.to_string(), m.Artist()?.to_string(), m.AlbumTitle()?.to_string());
        let g = &mut self.song;
        if apple(&g.key) {
            apart(&mut new.1, &mut new.2);
        }
        let other = (&new.0, &new.1) != (&g.title, &g.artist);
        (g.title, g.artist, g.album) = new;
        let cover = (|| -> Result<Pixels> {
            let s = wait!(m.Thumbnail()?.OpenReadAsync()?);
            Ok(square(crate::look::decode(&s.cast()?, 360)?.0))
        })().ok();
        // The same picture is told several times.
        if !matches!((&cover, &g.cover), (Some(a), Some(b)) if (a.w, &a.bgra) == (b.w, &b.bgra)) {
            g.cover = cover.map(Arc::new);
        }
        Ok(other)
    }
    /// Whether it plays, and where it is.
    fn read_state(&mut self, other: bool) -> Result<()> {
        let g = &mut self.song;
        let i = self.s.GetPlaybackInfo()?;
        g.playing = match i.PlaybackStatus()? {
            Status::Playing => true,
            // Between two songs.
            Status::Changing => g.playing,
            _ => false,
        };
        let c = i.Controls()?;
        (g.back, g.next, g.seek) = (c.IsPreviousEnabled()?, c.IsNextEnabled()?, c.IsPlaybackPositionEnabled()?);
        g.seek |= apple(&g.key);
        let speed = i.PlaybackRate().and_then(|r| r.Value()).ok().filter(|r| *r > 0.0).unwrap_or(1.0);
        let t = self.s.GetTimelineProperties()?;
        self.start = secs(t.StartTime()?);
        g.len = (secs(t.EndTime()?) - self.start).max(0.0);
        let said = (t.LastUpdatedTime()?.UniversalTime, secs(t.Position()?) - self.start);
        // Counted from 1601.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() + 11_644_473_600.0;
        g.clock = Clock::next(Some(g.clock), said, now - said.0 as f64 / 1e7, g.len, if g.playing { speed } else { 0.0 }, other, Instant::now());
        Ok(())
    }
    fn act(&mut self, c: Cmd) -> Result<()> {
        // Whether it worked shows in what the player says next.
        match c {
            Cmd::Toggle => drop(self.s.TryTogglePlayPauseAsync()?),
            Cmd::Next => drop(self.s.TrySkipNextAsync()?),
            Cmd::Back => drop(self.s.TrySkipPreviousAsync()?),
            Cmd::Seek(t) => {
                let moved = if apple(&self.song.key) {
                    slide(t, self.song.len).is_ok()
                } else {
                    wait!(self.s.TryChangePlaybackPositionAsync(((t + self.start) * 1e7) as i64)?)
                };
                // Some say only seconds later where they are now.
                if moved {
                    self.song.clock = Clock { pos: t, at: Instant::now(), ..self.song.clock };
                }
            }
        }
        Ok(())
    }
}
struct Watch {
    to: Sender<Word>,
    all: Vec<Player>,
    apps: HashMap<String, App>,
    n: u32,
}
impl Watch {
    fn list(&mut self, m: &Manager) -> Result<()> {
        let mut old = std::mem::take(&mut self.all);
        for s in m.GetSessions()? {
            let id = s.SourceAppUserModelId()?.to_string();
            let same = self.all.iter().filter(|p| p.song.key.split('\n').next() == Some(&id)).count();
            let key = format!("{id}\n{same}");
            let app = self.apps.entry(id.clone()).or_insert_with(|| sys::app_called(&id)).clone();
            self.n += 1;
            let Ok(mut p) = Player::new(self.n, s, key, app, &self.to) else { continue };
            // What was worked out so far stays.
            if let Some(i) = old.iter().position(|o| o.song.key == p.song.key) {
                p.song = old.remove(i).song.clone();
            }
            let other = p.read_song().unwrap_or(false);
            if p.read_state(other).is_ok() {
                self.all.push(p);
            }
        }
        Ok(())
    }
    fn tell(&mut self, m: &Manager) -> Vec<Song> {
        let first = m.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).map(|s| s.to_string()).unwrap_or_default();
        let mut one = false;
        for p in &mut self.all {
            p.song.first = !one && p.song.key.split('\n').next() == Some(&first);
            one |= p.song.first;
        }
        // A tab that could play something but never did is of no interest.
        self.all.iter().map(|p| &p.song).filter(|s| s.playing || !s.title.is_empty()).cloned().collect()
    }
}
static ASK: OnceLock<Sender<Word>> = OnceLock::new();
fn ask(w: Word) {
    if let Some(a) = ASK.get() {
        let _ = a.send(w);
    }
}
pub fn start(tell: fn(Vec<Song>)) {
    let (to, r) = channel();
    let _ = ASK.set(to.clone());
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        if let Err(e) = work(to, r, tell) {
            crate::say(&e);
        }
    });
}
fn work(to: Sender<Word>, r: Receiver<Word>, tell: fn(Vec<Song>)) -> Result<()> {
    let m = Manager::RequestAsync()?.join()?;
    let (a, b) = (to.clone(), to.clone());
    m.SessionsChanged(&TypedEventHandler::new(move |_, _| { let _ = a.send(Word::List); Ok(()) }))?;
    m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| { let _ = b.send(Word::List); Ok(()) }))?;
    let mut w = Watch { to, all: vec![], apps: HashMap::new(), n: 0 };
    let mut told = false;
    let mut first = Some(Word::List);
    // After a button was pressed, look again in case the player did not follow.
    let mut check: Option<Instant> = None;
    loop {
        let got = match (first.take(), check) {
            (Some(f), _) => Some(f),
            (None, Some(t)) => match r.recv_timeout(t.saturating_duration_since(Instant::now())) {
                Ok(f) => Some(f),
                Err(RecvTimeoutError::Timeout) => None,
                Err(_) => return Ok(()),
            },
            (None, None) => match r.recv() {
                Ok(f) => Some(f),
                Err(_) => return Ok(()),
            },
        };
        let (mut list, mut songs, mut states) = (false, vec![], vec![]);
        if got.is_none() {
            check = None;
            states.extend(w.all.iter().map(|p| p.n));
        }
        let mut next = got;
        // Players say several things at once; one look answers them all.
        let until = Instant::now() + Duration::from_millis(30);
        while let Some(x) = next {
            match x {
                Word::List => list = true,
                Word::Song(n) => songs.push(n),
                Word::State(n) => states.push(n),
                Word::Do(k, c) => {
                    if let Some(p) = w.all.iter_mut().find(|p| p.song.key == k) {
                        let _ = p.act(c);
                        check = Some(Instant::now() + Duration::from_millis(900));
                    }
                }
            }
            next = r.recv_timeout(until.saturating_duration_since(Instant::now())).ok();
        }
        if list {
            w.list(&m)?;
        } else {
            for p in &mut w.all {
                let (s, t) = (songs.contains(&p.n), states.contains(&p.n));
                if s || t {
                    let other = s && p.read_song().unwrap_or(false);
                    let _ = p.read_state(other);
                }
            }
        }
        let all = w.tell(&m);
        if told || !all.is_empty() {
            told = !all.is_empty();
            tell(all);
        }
    }
}

const WIDE: f32 = 330.0;
const SIDE: f32 = 40.0;
const TOP: f32 = 8.0;
const HIGH: f32 = 420.0;
const LINE: f32 = 40.0;
const MOST: usize = 4;
/// How long the button stays after a pause.
const STAY: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Back,
    Toggle,
    Next,
    Line,
    App,
    Other(usize),
}
/// What the button in the bar shows.
#[derive(Clone)]
pub struct Tag {
    pub title: String,
    pub playing: bool,
    pub cover: Option<Rc<Bitmap>>,
}
impl PartialEq for Tag {
    fn eq(&self, o: &Tag) -> bool {
        self.title == o.title && self.playing == o.playing && match (&self.cover, &o.cover) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}
pub struct Play {
    over: Overlay,
    glass: Glass,
    page: Layer,
    /// Where the song is moves on its own, so that the rest need not be drawn again.
    line: Layer,
    pub shown: bool,
    pub songs: Vec<Song>,
    pub chosen: String,
    art: HashMap<String, (Arc<Pixels>, Rc<Bitmap>)>,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    drag: Option<f64>,
    /// Where it was put by hand; the player needs a moment to follow.
    held: Option<(String, f64, Instant)>,
    /// Apple Music comes to the front when it is told to move; it may do so once.
    grabs: Option<Instant>,
    heard: Option<Instant>,
    drawn: Option<(i32, u64, u64, bool)>,
}
/// Which one to show: the one chosen, else what plays, and of those the one Windows prefers.
fn pick(all: &[Song], chosen: &str, stay: bool) -> Option<usize> {
    let c = all.iter().position(|s| s.key == chosen);
    c.filter(|i| stay || all[*i].playing).or_else(|| (0..all.len()).max_by_key(|i| (all[*i].playing, all[*i].first, std::cmp::Reverse(*i))))
}
impl Play {
    pub fn new(ui: &Ui) -> Result<Play> {
        let u = ui.scale;
        let (w, h) = (WIDE + SIDE * 2.0, HIGH + TOP + SIDE);
        let r = rect(ui.screen.right() - (w - SIDE + 10.0) * u, ui.screen.y + crate::bar::TALL * u, w * u, h * u);
        let ex = WINDOW_EX_STYLE(LAYER.0 & !WS_EX_NOACTIVATE.0);
        let over = Overlay::new(ui, create(APP, "Lumen Player", ex, WS_POPUP, r)?)?;
        let glass = Glass::new(&ui.gfx, (r.w, r.h))?;
        ui.dress(&glass)?;
        over.root.Children()?.InsertAtTop(&glass.root)?;
        let (page, line) = (ui.gfx.layer()?, ui.gfx.layer()?);
        glass.content.Children()?.InsertAtTop(&page.visual)?;
        glass.content.Children()?.InsertAtTop(&line.visual)?;
        Ok(Play { over, glass, page, line, shown: false, songs: vec![], chosen: String::new(), art: HashMap::new(), hits: vec![], hover: None, drag: None, held: None, grabs: None, heard: None, drawn: None })
    }
    pub fn hwnd(&self) -> HWND {
        self.over.hwnd
    }
    pub fn restyle(&mut self, ui: &mut Ui) -> Result<()> {
        ui.dress(&self.glass)?;
        self.redraw(ui)
    }
    pub fn redraw(&mut self, ui: &mut Ui) -> Result<()> {
        if self.shown { self.paint(ui, None) } else { Ok(()) }
    }
    fn at(&self) -> Option<usize> {
        pick(&self.songs, &self.chosen, self.shown)
    }
    fn song(&self) -> Option<&Song> {
        self.at().map(|i| &self.songs[i])
    }
    /// For the bar: while something plays, and a while after.
    pub fn tag(&mut self) -> Option<Tag> {
        let s = self.at().map(|i| self.songs[i].clone())?;
        if s.playing {
            self.heard = Some(Instant::now());
        }
        (self.shown || self.heard.is_some_and(|t| t.elapsed() < STAY)).then(|| Tag { title: s.title().into(), playing: s.playing, cover: self.art.get(&s.key).map(|a| a.1.clone()) })
    }
    /// For Control Centre.
    pub fn brief(&self) -> Option<crate::ctl::Song> {
        self.song().map(|s| crate::ctl::Song { title: s.title().into(), artist: s.artist.clone(), playing: s.playing })
    }
    /// `middle`: of the button it belongs to, from the left of the screen in DIPs.
    pub fn open(&mut self, ui: &mut Ui, middle: f32) -> Result<()> {
        let Some(k) = self.song().map(|s| s.key.clone()) else { return Ok(()) };
        self.chosen = k;
        (self.hover, self.drag) = (None, None);
        self.shown = true;
        self.paint(ui, None)?;
        let u = ui.scale;
        let (w, h) = (WIDE + SIDE * 2.0, HIGH + TOP + SIDE);
        let x = (middle - w / 2.0).clamp(10.0 - SIDE, ui.screen.w / u - WIDE - SIDE - 10.0);
        place(self.over.hwnd, rect(ui.screen.x + (x * u).round(), ui.screen.y + crate::bar::TALL * u, w * u, h * u), false);
        unsafe {
            let _ = ShowWindow(self.over.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.over.hwnd);
        }
        self.glass.pop_in(((middle - x) * u, TOP * u), Duration::from_millis(170))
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
    /// Something else came to the front. True if the card should come back rather than close.
    pub fn left(&mut self) -> Result<bool> {
        if self.shown && self.grabs.take().is_some_and(|t| t.elapsed() < Duration::from_millis(1000)) {
            return Ok(true);
        }
        self.close().map(|_| false)
    }
    pub fn back(&self) {
        if self.shown {
            unsafe {
                let _ = SetForegroundWindow(self.over.hwnd);
            }
        }
    }
    pub fn feed(&mut self, ui: &mut Ui, songs: Vec<Song>) -> Result<()> {
        self.songs = songs;
        let songs = &self.songs;
        self.art.retain(|k, a| songs.iter().any(|s| s.key == *k && s.cover.as_ref().is_some_and(|c| Arc::ptr_eq(c, &a.0))));
        for s in songs {
            if let (Some(c), false) = (&s.cover, self.art.contains_key(&s.key)) {
                self.art.insert(s.key.clone(), (c.clone(), Bitmap::new(c.w, c.h, c.bgra.clone())));
            }
        }
        if !self.shown {
            return Ok(());
        }
        if self.songs.is_empty() {
            return self.close();
        }
        self.paint(ui, Some(Spring::new(26.0, 0.95)))
    }
    fn paint(&mut self, ui: &mut Ui, on: Option<Spring>) -> Result<()> {
        let Some(at) = self.at() else { return Ok(()) };
        let (pal, hover) = (ui.pal, self.hover);
        let icons: Vec<_> = self.songs.iter().map(|s| if s.app.launch.is_empty() { None } else { ui.icon(&s.app.launch) }).collect();
        let (songs, art) = (&self.songs, &self.art);
        let s = &songs[at];
        let (mut hits, mut end, mut line) = (vec![], 0.0, None);
        self.page.paint(WIDE + SIDE * 2.0, HIGH + TOP + SIDE, ui.scale, |p| {
            let (x, w) = (SIDE + 16.0, WIDE - 32.0);
            let mut y = TOP + 16.0;
            let c = rect(x, y, 92.0, 92.0);
            match art.get(&s.key) {
                Some((_, b)) => p.image(b, c, 14.0, 1.0),
                None => {
                    p.fill(c, 14.0, pal.track);
                    p.icon('\u{E8D6}', c, 34.0, pal.dim);
                }
            }
            p.stroke(c, 14.0, 0.8, pal.line);
            let (tx, tw) = (c.right() + 14.0, w - c.w - 14.0);
            p.text(s.title(), rect(tx, y + 4.0, tw, 21.0), ts(15.0, 600, pal.text));
            p.text(&s.artist, rect(tx, y + 26.0, tw, 18.0), ts(12.5, 400, pal.dim));
            p.text(&s.album, rect(tx, y + 44.0, tw, 17.0), ts(11.5, 400, pal.faint));
            let n = p.measure(&s.app.name, 11.5, 500).min(tw - 34.0) + 34.0;
            let r = rect(tx - 6.0, y + 67.0, n, 24.0);
            if hover == Some(Hit::App) {
                p.fill(r, 12.0, pal.track);
            }
            if let Some(b) = &icons[at] {
                p.image_fit(b, rect(tx, r.y + 4.0, 16.0, 16.0), 1.0);
            }
            p.text(&s.app.name, rect(tx + 21.0, r.y, n - 28.0, r.h), ts(11.5, 500, pal.dim));
            hits.push((c, Hit::App));
            hits.push((r, Hit::App));
            y += 106.0;
            if s.len > 0.0 {
                line = Some(y);
                if s.seek {
                    hits.push((rect(x - 6.0, y - 4.0, w + 12.0, 24.0), Hit::Line));
                }
                y += LINE;
            }
            for (i, (g, h, can)) in [('\u{E892}', Hit::Back, s.back), (if s.playing { '\u{E769}' } else { '\u{E768}' }, Hit::Toggle, true), ('\u{E893}', Hit::Next, s.next)].into_iter().enumerate() {
                let big = if i == 1 { 46.0 } else { 40.0 };
                let b = rect(x + w / 2.0 + (i as f32 - 1.0) * 66.0 - big / 2.0, y + 23.0 - big / 2.0, big, big);
                if i == 1 {
                    p.circle(b.cx(), b.cy(), 23.0, if hover == Some(h) { pal.raised } else { pal.track });
                } else if can && hover == Some(h) {
                    p.circle(b.cx(), b.cy(), 20.0, pal.track);
                }
                p.icon(g, b, if i == 1 { 19.0 } else { 17.0 }, if can { pal.text } else { pal.faint.alpha(0.4) });
                if can {
                    hits.push((b, h));
                }
            }
            y += 58.0;
            if songs.len() > 1 {
                p.fill(rect(x, y, w, 1.0), 0.0, pal.line);
                y += 7.0;
                for (i, o) in songs.iter().enumerate().take(MOST) {
                    let r = rect(x - 6.0, y, w + 12.0, 38.0);
                    if i == at || hover == Some(Hit::Other(i)) {
                        p.fill(r, 12.0, if i == at { pal.track } else { pal.card });
                    }
                    if let Some(b) = &icons[i] {
                        p.image_fit(b, rect(r.x + 9.0, r.cy() - 10.0, 20.0, 20.0), 1.0);
                    }
                    p.text(o.title(), rect(r.x + 40.0, r.y, r.w - 120.0, r.h), ts(12.5, 500, pal.text));
                    p.text(if o.playing { "Playing" } else { "Paused" }, rect(r.right() - 74.0, r.y, 64.0, r.h), tr(11.5, 400, if o.playing { pal.accent } else { pal.faint }));
                    hits.push((r, Hit::Other(i)));
                    y += 40.0;
                }
                y += 4.0;
            }
            end = y + 6.0;
        })?;
        self.hits = hits;
        let u = ui.scale;
        self.line.visual.SetIsVisible(line.is_some())?;
        if let Some(y) = line {
            self.line.visual.SetOffset(windows_numerics::Vector3 { X: (SIDE * u).round(), Y: ((y - 6.0) * u).round(), Z: 0.0 })?;
        }
        self.drawn = None;
        self.tick(ui)?;
        ui.lens(&self.glass, WIDE, HIGH)?;
        self.glass.move_to(Shape { rect: rect(SIDE, TOP, WIDE, end - TOP).scale(u), radius: 26.0 * u }, on)
    }
    /// Where the song is, or was put a moment ago.
    fn place_of(&self, s: &Song) -> f64 {
        let t = match &self.held {
            _ if self.drag.is_some() => self.drag.unwrap_or(0.0),
            Some((k, to, at)) if *k == s.key && at.elapsed() < Duration::from_millis(1500) => to + if s.playing { at.elapsed().as_secs_f64() } else { 0.0 },
            _ => s.clock.now(Instant::now()),
        };
        t.clamp(0.0, s.len)
    }
    /// Move the line along; false once there is no need to.
    pub fn tick(&mut self, ui: &Ui) -> Result<bool> {
        let Some(s) = self.song().filter(|s| self.shown && s.len > 0.0) else { return Ok(self.shown) };
        let (t, len, w) = (self.place_of(s), s.len, WIDE - 32.0);
        let part = (t / len) as f32;
        let big = s.seek && (self.hover == Some(Hit::Line) || self.drag.is_some());
        let now = Some(((part * w * ui.scale) as i32, t as u64, len as u64, big));
        if now == self.drawn && !self.line.stale() {
            return Ok(true);
        }
        self.drawn = now;
        let pal = ui.pal;
        self.line.paint(WIDE, LINE, ui.scale, |p| {
            let h = if big { 7.0 } else { 5.0 };
            let l = rect(16.0, 13.0 - h / 2.0, w, h);
            p.fill(l, h / 2.0, pal.track);
            p.fill(rect(l.x, l.y, (w * part).max(h), h), h / 2.0, pal.text.alpha(0.9));
            if big {
                p.circle(l.x + (w * part).clamp(6.0, w - 6.0), l.cy(), 7.0, pal.text);
            }
            p.text(&clock(t), rect(l.x, 21.0, 80.0, 16.0), ts(11.0, 400, pal.dim));
            p.text(&format!("-{}", clock((len - t).ceil())), rect(l.right() - 80.0, 21.0, 80.0, 16.0), tr(11.0, 400, pal.dim));
        })?;
        Ok(true)
    }
    /// Show at once what was asked for; if the player does not follow, it says so soon.
    pub fn ask(&mut self, ui: &mut Ui, c: Cmd) -> Result<()> {
        let Some(i) = self.at() else { return Ok(()) };
        let s = &mut self.songs[i];
        self.chosen = s.key.clone();
        match c {
            Cmd::Toggle => {
                s.playing = !s.playing;
                s.clock = Clock { pos: s.clock.now(Instant::now()), at: Instant::now(), rate: if s.playing { 1.0 } else { 0.0 }, ..s.clock };
            }
            Cmd::Seek(t) => {
                self.held = Some((s.key.clone(), t, Instant::now()));
                self.grabs = apple(&s.key).then(Instant::now);
            }
            _ => {}
        }
        ask(Word::Do(self.chosen.clone(), c));
        self.redraw(ui)
    }
    fn jump(&mut self, ui: &mut Ui, by: f64) -> Result<()> {
        match self.song().filter(|s| s.seek && s.len > 0.0).map(|s| (self.place_of(s) + by).clamp(0.0, s.len)) {
            Some(t) => self.ask(ui, Cmd::Seek(t)),
            None => Ok(()),
        }
    }
    fn drag_to(&mut self, ui: &Ui, x: f32) -> Result<()> {
        let len = self.song().map_or(0.0, |s| s.len);
        self.drag = Some(((x - SIDE - 16.0) / (WIDE - 32.0)).clamp(0.0, 1.0) as f64 * len);
        self.tick(ui).map(|_| ())
    }
    pub fn press(&mut self, ui: &mut Ui, x: f32, y: f32) -> Result<()> {
        self.moved(ui, x, y)?;
        if self.hover == Some(Hit::Line) {
            self.drag_to(ui, x)?;
            unsafe {
                SetCapture(self.over.hwnd);
            }
        }
        Ok(())
    }
    /// The end of a drag, also when something else ends it.
    pub fn let_go(&mut self, ui: &mut Ui) -> Result<()> {
        if let Some(t) = self.drag.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.ask(ui, Cmd::Seek(t))?;
        }
        Ok(())
    }
    pub fn moved(&mut self, ui: &mut Ui, x: f32, y: f32) -> Result<()> {
        if self.drag.is_some() {
            return if x >= 0.0 || y >= 0.0 { self.drag_to(ui, x) } else { Ok(()) };
        }
        let h = self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1);
        if h != self.hover {
            self.hover = h;
            self.redraw(ui)?;
        }
        Ok(())
    }
    pub fn click(&mut self, ui: &mut Ui, x: f32, y: f32) -> Result<Do> {
        if self.drag.is_some() {
            self.let_go(ui)?;
            return Ok(Do::Nothing);
        }
        self.moved(ui, x, y)?;
        match self.hover {
            Some(Hit::Back) => self.ask(ui, Cmd::Back)?,
            Some(Hit::Toggle) => self.ask(ui, Cmd::Toggle)?,
            Some(Hit::Next) => self.ask(ui, Cmd::Next)?,
            Some(Hit::Other(i)) => self.choose(ui, i)?,
            Some(Hit::App) => {
                let s = self.song().map(|s| Do::Player(s.app.clone(), s.title.clone()));
                self.close()?;
                return Ok(s.unwrap_or(Do::Nothing));
            }
            None if !self.glass.target().rect.contains(x * ui.scale, y * ui.scale) => self.close()?,
            _ => {}
        }
        Ok(Do::Nothing)
    }
    fn choose(&mut self, ui: &mut Ui, i: usize) -> Result<()> {
        if let Some(s) = self.songs.get(i).filter(|_| i < MOST) {
            self.chosen = s.key.clone();
            self.paint(ui, Some(Spring::new(26.0, 0.95)))?;
        }
        Ok(())
    }
    pub fn key(&mut self, ui: &mut Ui, k: u16) -> Result<()> {
        let at = self.at().unwrap_or(0);
        match k {
            0x1B => self.close(),
            0x20 => self.ask(ui, Cmd::Toggle),
            0x25 => self.jump(ui, -10.0),
            0x27 => self.jump(ui, 10.0),
            0x26 if at > 0 => self.choose(ui, at - 1),
            0x28 => self.choose(ui, at + 1),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clocks() {
        let t = Instant::now();
        let later = |s| t + Duration::from_secs(s);
        // Said 5 s ago that it was at 10 s.
        let a = Clock::next(None, (1, 10.0), 5.0, 200.0, 1.0, false, t);
        assert_eq!(a.now(later(3)), 18.0);
        // Paused, without saying where: it stays where it was, and goes on from there.
        let b = Clock::next(Some(a), (1, 10.0), 8.0, 200.0, 0.0, false, later(3));
        assert_eq!(b.now(later(60)), 18.0);
        let c = Clock::next(Some(b), (1, 10.0), 65.0, 200.0, 1.0, false, later(60));
        assert_eq!(c.now(later(62)), 20.0);
        // Another song before the player says where it is, and an age that cannot be.
        assert_eq!(Clock::next(Some(c), (1, 10.0), 70.0, 90.0, 1.0, true, later(65)).now(later(66)), 1.0);
        assert_eq!(Clock::next(None, (0, 4.0), 1e10, 200.0, 1.0, false, t).now(t), 4.0);
    }
    fn song(key: &str, playing: bool, first: bool) -> Song {
        let clock = Clock { said: (0, 0.0), pos: 0.0, at: Instant::now(), rate: 0.0 };
        Song { key: key.into(), app: App::default(), title: String::new(), artist: String::new(), album: String::new(), cover: None, playing, first, back: true, next: true, seek: true, len: 1.0, clock }
    }
    #[test]
    fn picks() {
        let all = [song("a", false, true), song("b", true, false), song("c", true, false)];
        assert_eq!(pick(&all, "", false), Some(1));
        assert_eq!(pick(&all, "c", false), Some(2));
        // One that was paused stays only while its card is open.
        assert_eq!((pick(&all, "a", true), pick(&all, "a", false)), (Some(0), Some(1)));
        assert_eq!(pick(&all[..1], "gone", false), Some(0));
        assert_eq!(pick(&[], "", true), None);
    }
    #[test]
    fn apple() {
        let split = |a: &str, b: &str| {
            let (mut a, mut b) = (a.to_string(), b.to_string());
            apart(&mut a, &mut b);
            (a, b)
        };
        assert_eq!(split("Someone \u{2014} Album \u{2014} Live", ""), ("Someone".into(), "Album \u{2014} Live".into()));
        assert_eq!(split("Someone", ""), ("Someone".into(), "".into()));
        assert_eq!(split("A \u{2014} B", "C"), ("A \u{2014} B".into(), "C".into()));
    }
    #[test]
    fn squares() {
        let p = square(Pixels { w: 4, h: 2, bgra: (0..32).collect() });
        assert_eq!((p.w, p.h, p.bgra), (2, 2, [4, 5, 6, 7, 8, 9, 10, 11, 20, 21, 22, 23, 24, 25, 26, 27].to_vec()));
    }
    /// A player for tests: plays the file SONG, called NAME, for SECS seconds, without a sound.
    #[test]
    #[ignore]
    fn band() {
        use windows::Media::Playback::*;
        let v = |k: &str| std::env::var(k).unwrap();
        let file = |p: &str| windows::Storage::StorageFile::GetFileFromPathAsync(&HSTRING::from(p)).unwrap().join().unwrap();
        let p = MediaPlayer::new().unwrap();
        p.SetIsMuted(true).unwrap();
        let i = MediaPlaybackItem::Create(&windows::Media::Core::MediaSource::CreateFromStorageFile(&file(&v("SONG"))).unwrap()).unwrap();
        let d = i.GetDisplayProperties().unwrap();
        d.SetType(windows::Media::MediaPlaybackType::Music).unwrap();
        let m = d.MusicProperties().unwrap();
        m.SetTitle(&HSTRING::from(v("NAME"))).unwrap();
        m.SetArtist(&HSTRING::from("Sample artist")).unwrap();
        m.SetAlbumTitle(&HSTRING::from("Sample album")).unwrap();
        d.SetThumbnail(&windows::Storage::Streams::RandomAccessStreamReference::CreateFromFile(&file(&v("COVER"))).unwrap()).unwrap();
        i.ApplyDisplayProperties(&d).unwrap();
        let c = p.CommandManager().unwrap();
        c.NextBehavior().unwrap().SetEnablingRule(MediaCommandEnablingRule::Always).unwrap();
        c.PreviousBehavior().unwrap().SetEnablingRule(MediaCommandEnablingRule::Always).unwrap();
        c.NextReceived(&TypedEventHandler::new(|_, _| { println!("next"); Ok(()) })).unwrap();
        c.PreviousReceived(&TypedEventHandler::new(|_, _| { println!("back"); Ok(()) })).unwrap();
        p.SetSource(&i).unwrap();
        p.Play().unwrap();
        let s = p.PlaybackSession().unwrap();
        for _ in 0..v("SECS").parse::<u32>().unwrap() * 2 {
            std::thread::sleep(Duration::from_millis(500));
            println!("{:?} {:.1}", s.PlaybackState().unwrap().0, secs(s.Position().unwrap()));
        }
    }
    /// What plays on this computer; to be looked at. No names are shown.
    #[test]
    #[ignore]
    fn here() {
        for id in ["Chrome", "Chrome.UserData.Profile1", "MSEdge", "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "explorer.exe", "gone.exe"] {
            println!("{id}: {}", sys::app_called(id).name);
        }
        start(|all| {
            for s in all {
                println!("{}", s.key.trim());
                println!("{} playing {} first {} title {} cover {:?} at {:.1} of {:.1} seek {} back {} next {}", s.app.name, s.playing, s.first, s.title.len(), s.cover.as_ref().map(|c| (c.w, c.h)), s.clock.now(Instant::now()), s.len, s.seek, s.back, s.next);
            }
            println!("--");
        });
        std::thread::sleep(Duration::from_secs(6));
    }
}
