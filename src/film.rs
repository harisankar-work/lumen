//! Videos, played by the player that is part of Windows.
use std::sync::mpsc::channel;
use std::time::Duration;
use windows::core::*;
use windows::Foundation::{Size, TimeSpan, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::*;
use windows::Storage::StorageFile;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::*;
use windows::UI::Composition::{Compositor, ICompositionSurface};

pub fn is(ext: &str) -> bool {
    matches!(ext, "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "mpg" | "mpeg" | "3gp" | "mts" | "m2ts")
}

pub struct Film {
    player: MediaPlayer,
    source: MediaSource,
    screen: Option<MediaPlayerSurface>,
    pub size: (u32, u32),
    /// In seconds; 0 when the file does not say.
    pub length: f64,
}
impl Film {
    /// Get a file ready to play. This takes a moment, so it has a thread of its own.
    pub fn open(path: String, done: fn(String, Option<Film>)) {
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let f = Film::ready(&path).ok();
            done(path, f);
        });
    }
    fn ready(path: &str) -> Result<Film> {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        let mut f = Film { player: MediaPlayer::new()?, source: MediaSource::CreateFromStorageFile(&file)?, screen: None, size: (0, 0), length: 0.0 };
        // Otherwise it shows up among the music that is playing.
        f.player.CommandManager()?.SetIsEnabled(false)?;
        f.player.SetAutoPlay(false)?;
        let (yes, r) = channel();
        let no = yes.clone();
        f.player.MediaOpened(&TypedEventHandler::new(move |_, _| {
            let _ = yes.send(true);
            Ok(())
        }))?;
        f.player.MediaFailed(&TypedEventHandler::new(move |_, _| {
            let _ = no.send(false);
            Ok(())
        }))?;
        f.player.SetSource(&f.source)?;
        if !r.recv_timeout(Duration::from_secs(8)).unwrap_or(false) {
            return Err(E_FAIL.into());
        }
        let s = f.player.PlaybackSession()?;
        f.size = (s.NaturalVideoWidth()?, s.NaturalVideoHeight()?);
        f.length = s.NaturalDuration()?.Duration as f64 / 1e7;
        // Only its sound can be played.
        if f.size.0 == 0 || f.size.1 == 0 {
            return Err(E_FAIL.into());
        }
        Ok(f)
    }
    /// Its picture, `w`×`h` pixels large.
    pub fn surface(&mut self, c: &Compositor, w: f32, h: f32) -> Result<ICompositionSurface> {
        self.player.SetSurfaceSize(Size { Width: w.round(), Height: h.round() })?;
        let s = self.player.GetSurface(c)?;
        let out = s.CompositionSurface();
        self.screen = Some(s);
        out
    }
    pub fn playing(&self) -> bool {
        // Loading more of it is still playing.
        self.player.PlaybackSession().and_then(|s| s.PlaybackState()).is_ok_and(|s| s != MediaPlaybackState::Paused && s != MediaPlaybackState::None)
    }
    pub fn at(&self) -> f64 {
        self.player.PlaybackSession().and_then(|s| s.Position()).map_or(0.0, |t| t.Duration as f64 / 1e7)
    }
    pub fn seek(&self, to: f64) -> Result<()> {
        self.player.PlaybackSession()?.SetPosition(TimeSpan { Duration: (to.clamp(0.0, self.length) * 1e7) as i64 })
    }
    pub fn play(&self) -> Result<()> {
        if self.length > 0.0 && self.at() >= self.length - 0.12 {
            self.seek(0.0)?;
        }
        self.player.Play()
    }
    pub fn pause(&self) -> Result<()> {
        self.player.Pause()
    }
    pub fn mute(&self, on: bool) -> Result<()> {
        self.player.SetIsMuted(on)
    }
}
impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        // Taking it all down can take a while.
        let (p, s, v) = (self.player.clone(), self.source.clone(), self.screen.take());
        std::thread::spawn(move || {
            if let Some(v) = v {
                let _ = v.Close();
            }
            let _ = p.Close();
            let _ = s.Close();
        });
    }
}

/// Seconds as a clock shows them.
pub fn clock(t: f64) -> String {
    let s = t.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clocks() {
        assert_eq!([0.0, 9.9, 75.0, 3725.0].map(clock), ["0:00", "0:09", "1:15", "1:02:05"]);
        assert!(is("mkv") && !is("ts") && !is("png"));
    }
    /// Every file under FILMS: whether it can be played, how large and long it is.
    #[test]
    #[ignore]
    fn opens() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for e in std::fs::read_dir(std::env::var("FILMS").unwrap()).unwrap().flatten() {
            let t = std::time::Instant::now();
            let f = Film::ready(&e.path().to_string_lossy());
            println!("{:?}: {:?} in {:?}", e.file_name(), f.as_ref().map(|f| (f.size, f.length)), t.elapsed());
        }
    }
    /// Memory and handles over a hundred openings of FILM.
    #[test]
    #[ignore]
    fn grows() {
        use windows::Win32::System::ProcessStatus::*;
        use windows::Win32::System::Threading::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let path = std::env::var("FILM").unwrap();
        for i in 0..=100 {
            let f = Film::ready(&path).unwrap();
            f.play().unwrap();
            std::thread::sleep(Duration::from_millis(300));
            drop(f);
            if i % 20 == 0 {
                std::thread::sleep(Duration::from_millis(1500));
                let (mut m, mut h) = (PROCESS_MEMORY_COUNTERS_EX::default(), 0);
                unsafe {
                    let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as _, size_of_val(&m) as u32);
                    let _ = GetProcessHandleCount(GetCurrentProcess(), &mut h);
                }
                println!("after {i}: {} MB, {h} handles", m.PrivateUsage / 1048576);
            }
        }
    }
}
