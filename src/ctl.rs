//! The basic controls of the computer: sound, brightness, radios, networks and music.
use crate::sys;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::*;
use windows::Devices::Radios::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Look,
    /// 0–100
    Volume(u8),
    Mute,
    Bright(u8),
    Wifi(bool),
    Bluetooth(bool),
    Plane(bool),
    Night(bool),
    Saver(bool),
    /// Do not disturb.
    Quiet(bool),
    /// Neither sleep nor turn the screen off.
    Awake(bool),
    Networks,
    Join(String),
    Output(String),
    Devices,
    /// Name, and whether to connect.
    Device(String, bool),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    pub name: String,
    pub bars: u8,
    pub saved: bool,
    pub locked: bool,
    pub on: bool,
}
/// Something to play sound on.
#[derive(Clone, Debug, PartialEq)]
pub struct Out {
    pub id: String,
    pub name: String,
    pub on: bool,
}
/// Something paired over Bluetooth. `sound`: we can connect it from here.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub on: bool,
    pub sound: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub volume: Option<(u8, bool)>,
    pub bright: Option<u8>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// `None`: this computer or Windows has no such switch.
    pub plane: Option<bool>,
    pub night: Option<bool>,
    pub saver: Option<bool>,
    pub quiet: Option<bool>,
    pub awake: bool,
    pub network: Option<String>,
    pub bars: Option<u8>,
    /// `None` until asked for, or when Windows will not tell.
    pub nets: Option<Vec<Net>>,
    /// Known elsewhere, see `play`.
    pub song: Option<Song>,
    pub outs: Vec<Out>,
    pub devices: Option<Vec<Device>>,
}

static HANDS: Mutex<Option<Sender<Cmd>>> = Mutex::new(None);
pub fn ask(c: Cmd) {
    if let Some(s) = HANDS.lock().unwrap().as_ref() {
        let _ = s.send(c);
    }
}
/// A thread that does what is asked, as some of it takes a while, and reports each time.
pub fn start(tell: impl Fn(State) + Send + 'static) {
    let (s, r) = std::sync::mpsc::channel();
    *HANDS.lock().unwrap() = Some(s);
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        work(r, tell);
    });
}
fn work(r: Receiver<Cmd>, tell: impl Fn(State)) {
    let mut nets = None;
    let mut devices: Option<Vec<Device>> = None;
    let mut next = None;
    loop {
        let Some(mut c) = next.take().or_else(|| r.recv().ok()) else { return };
        // While a slider is dragged only the latest position counts.
        while matches!(c, Cmd::Volume(_) | Cmd::Bright(_)) {
            match r.recv_timeout(Duration::ZERO) {
                Ok(n) if std::mem::discriminant(&n) == std::mem::discriminant(&c) => c = n,
                Ok(n) => {
                    next = Some(n);
                    break;
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(_) => return,
            }
        }
        let slow = matches!(c, Cmd::Wifi(_) | Cmd::Bluetooth(_) | Cmd::Plane(_) | Cmd::Join(_) | Cmd::Device(..));
        match c {
            Cmd::Look => {}
            Cmd::Volume(v) => {
                sys::set_volume(v as f32 / 100.0);
                continue;
            }
            Cmd::Bright(v) => {
                set_bright(v);
                continue;
            }
            Cmd::Mute => sys::toggle_mute(),
            Cmd::Wifi(on) => drop(set_radio(RadioKind::WiFi, on)),
            Cmd::Bluetooth(on) => drop(set_radio(RadioKind::Bluetooth, on)),
            Cmd::Plane(on) => drop(set_plane(on)),
            Cmd::Night(on) => drop(set_night(on)),
            Cmd::Saver(on) => set_saver(on),
            Cmd::Quiet(on) => drop(set_quiet(on)),
            Cmd::Awake(on) => set_awake(on),
            Cmd::Networks => nets = networks(),
            Cmd::Join(n) => join(&n),
            Cmd::Output(id) => drop(use_output(&id)),
            Cmd::Devices => devices = paired().ok(),
            Cmd::Device(n, on) => drop(link(&n, on)),
        }
        let look = |nets: &Option<Vec<Net>>, d: &Option<Vec<Device>>| State { nets: nets.clone(), devices: d.clone(), ..read() };
        tell(look(&nets, &devices));
        if slow {
            std::thread::sleep(Duration::from_millis(900));
            if nets.is_some() {
                nets = networks();
            }
            if devices.is_some() {
                std::thread::sleep(Duration::from_millis(1500));
                devices = paired().ok();
            }
            tell(look(&nets, &devices));
        }
    }
}
pub fn read() -> State {
    let (wifi, bluetooth) = (radio(RadioKind::WiFi), radio(RadioKind::Bluetooth));
    let on = |r: Result<Radio>| r.ok().and_then(|r| r.State().ok()).map(|s| s == RadioState::On);
    State {
        volume: sys::volume().map(|(v, m)| ((v * 100.0).round() as u8, m)),
        bright: bright(),
        wifi: on(wifi),
        bluetooth: on(bluetooth),
        plane: plane().ok(),
        night: night(),
        saver: saver(),
        quiet: quiet(),
        awake: awake(),
        network: name(),
        bars: sys::network(),
        nets: None,
        song: None,
        outs: outputs().unwrap_or_default(),
        devices: None,
    }
}

fn radio(kind: RadioKind) -> Result<Radio> {
    for r in Radio::GetRadiosAsync()?.join()? {
        if r.Kind()? == kind {
            return Ok(r);
        }
    }
    Err(ERROR_NOT_FOUND.into())
}
fn set_radio(kind: RadioKind, on: bool) -> Result<()> {
    let _ = Radio::RequestAccessAsync()?.join()?;
    radio(kind)?.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?.join()?;
    Ok(())
}
/// What the aeroplane switch of Windows itself uses. Not documented, like the two below.
fn radios() -> Result<IUnknown> {
    unsafe {
        let o: IUnknown = CoCreateInstance(&GUID::from_u128(0x581333f6_28db_41be_bc7a_ff201f12f3f6), None, CLSCTX_ALL)?;
        let mut p = std::ptr::null_mut();
        o.query(&GUID::from_u128(0xdb3afbfb_08e6_46c6_aa70_bf9a34c30ab7), &mut p).ok()?;
        Ok(IUnknown::from_raw(p))
    }
}
fn plane() -> Result<bool> {
    unsafe {
        let r = radios()?;
        let table = *(r.as_raw() as *const *const usize);
        let get: unsafe extern "system" fn(*mut std::ffi::c_void, *mut i32, *mut i32, *mut i32) -> HRESULT = std::mem::transmute(*table.add(5));
        let (mut on, mut a, mut b) = (1, 0, 0);
        get(r.as_raw(), &mut on, &mut a, &mut b).ok()?;
        Ok(on == 0)
    }
}
fn set_plane(on: bool) -> Result<()> {
    unsafe {
        let r = radios()?;
        let table = *(r.as_raw() as *const *const usize);
        let set: unsafe extern "system" fn(*mut std::ffi::c_void, i32) -> HRESULT = std::mem::transmute(*table.add(6));
        set(r.as_raw(), !on as i32).ok()
    }
}

#[link(name = "ntdll")]
extern "system" {
    fn RtlPublishWnfStateData(name: u64, tag: *const u8, data: *const u32, len: u32, scope: *const u8) -> i32;
    fn NtQueryWnfStateData(name: *const u64, tag: *const u8, scope: *const u8, stamp: *mut u32, data: *mut u32, len: *mut u32) -> i32;
}
fn saver() -> Option<bool> {
    sys::battery()?;
    let (mut d, mut len, mut stamp) = ([0u32; 16], 64, 0);
    let r = unsafe { NtQueryWnfStateData(&0x41c6013da3bc2875, std::ptr::null(), std::ptr::null(), &mut stamp, d.as_mut_ptr(), &mut len) };
    match d[0] {
        1 if r == 0 => Some(true),
        2 if r == 0 => Some(false),
        _ => None,
    }
}
fn set_saver(on: bool) {
    unsafe {
        RtlPublishWnfStateData(0x41c6013da3bc3075, std::ptr::null(), &if on { 1 } else { 2 }, 4, std::ptr::null());
    }
    // It takes Windows a moment to follow.
    for _ in 0..20 {
        if saver() == Some(on) {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Whether notifications are held back.
pub fn quiet() -> Option<bool> {
    let (mut d, mut len, mut stamp) = ([0u32; 16], 64, 0);
    let r = unsafe { NtQueryWnfStateData(&0x0d83063ea3bf1c75, std::ptr::null(), std::ptr::null(), &mut stamp, d.as_mut_ptr(), &mut len) };
    (r == 0 && len >= 4).then(|| d[0] != 0)
}
/// What the bell in Windows' own calendar uses. Not documented either.
fn set_quiet(on: bool) -> Result<()> {
    unsafe {
        let o: IUnknown = CoCreateInstance(&GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf), None, CLSCTX_ALL)?;
        let mut p = std::ptr::null_mut();
        o.query(&GUID::from_u128(0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f), &mut p).ok()?;
        let q = IUnknown::from_raw(p);
        let table = *(q.as_raw() as *const *const usize);
        let set: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR) -> HRESULT = std::mem::transmute(*table.add(4));
        set(q.as_raw(), if on { w!("Microsoft.QuietHoursProfile.PriorityOnly") } else { w!("Microsoft.QuietHoursProfile.Unrestricted") }).ok()?;
    }
    for _ in 0..20 {
        if quiet() == Some(on) {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}

static AWAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn awake() -> bool {
    AWAKE.load(std::sync::atomic::Ordering::Relaxed)
}
/// Holds for as long as the thread that asked is there, so it ends with Lumen at the latest.
fn set_awake(on: bool) {
    use windows::Win32::System::Power::*;
    let how = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
    if unsafe { SetThreadExecutionState(how) }.0 != 0 {
        AWAKE.store(on, std::sync::atomic::Ordering::Relaxed);
    }
}

const NIGHT: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate");
fn night_data() -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::*;
    let mut b = vec![0u8; 512];
    let mut n = b.len() as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, NIGHT, w!("Data"), RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()? };
    b.truncate(n as usize);
    Some(b)
}
/// The record holds a time, its length, and two more bytes while the light is on.
fn night_of(d: &[u8]) -> Option<bool> {
    let known = d.len() > 30 && d[..10] == [0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 6] && d[15..18] == [0x2A, 0x2B, 0x0E] && d[19..23] == [0x43, 0x42, 1, 0];
    known.then(|| d[23..25] == [0x10, 0])
}
fn night_with(d: &[u8], on: bool, now: u64) -> Option<Vec<u8>> {
    let mut d = d.to_vec();
    if night_of(&d)? != on {
        if on {
            d[18] = d[18].checked_add(2).filter(|n| *n < 128)?;
            d.splice(23..23, [0x10, 0]);
        } else {
            d[18] = d[18].checked_sub(2)?;
            d.drain(23..25);
        }
    }
    for i in 0..5 {
        d[10 + i] = (now >> (7 * i)) as u8 & 0x7F | if i < 4 { 0x80 } else { 0 };
    }
    Some(d)
}
fn night() -> Option<bool> {
    night_of(&night_data()?)
}
fn set_night(on: bool) -> Option<()> {
    use windows::Win32::System::Registry::*;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let d = night_with(&night_data()?, on, now)?;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, NIGHT, w!("Data"), REG_BINARY.0, Some(d.as_ptr() as _), d.len() as u32).ok().ok() }
}
fn name() -> Option<String> {
    let p = windows::Networking::Connectivity::NetworkInformation::GetInternetConnectionProfile().ok()?;
    Some(p.ProfileName().ok()?.to_string()).filter(|n| !n.is_empty())
}

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
fn sounds() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
unsafe fn text(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    s
}
/// Who records sound at the moment. Windows' own list of who uses the microphone leaves some out.
pub fn recorders() -> Result<Vec<String>> {
    let mut out = vec![];
    unsafe {
        let all = sounds()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let Ok(m) = all.Item(i)?.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let s = m.GetSessionEnumerator()?;
            for i in 0..s.GetCount()? {
                let one = s.GetSession(i)?;
                if one.GetState()? == AudioSessionStateActive {
                    let pid = one.cast::<IAudioSessionControl2>()?.GetProcessId().unwrap_or(0);
                    out.extend((pid > 4).then(|| sys::called(pid)).flatten());
                }
            }
        }
    }
    Ok(out)
}
fn ends(state: DEVICE_STATE) -> Result<Vec<(String, String, IMMDevice)>> {
    unsafe {
        let all = sounds()?.EnumAudioEndpoints(eRender, state)?;
        (0..all.GetCount()?).map(|i| {
            let d = all.Item(i)?;
            Ok((text(d.GetId()?), d.OpenPropertyStore(STGM_READ)?.GetValue(&NAME)?.to_string(), d))
        }).collect()
    }
}
fn outputs() -> Result<Vec<Out>> {
    let now = unsafe { text(sounds()?.GetDefaultAudioEndpoint(eRender, eMultimedia)?.GetId()?) };
    Ok(ends(DEVICE_STATE_ACTIVE)?.into_iter().map(|(id, name, _)| Out { on: id == now, id, name }).collect())
}
/// Windows has no official way to change this; it is the one every sound switcher uses.
fn use_output(id: &str) -> Result<()> {
    unsafe {
        let o: IUnknown = CoCreateInstance(&GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9), None, CLSCTX_ALL)?;
        let mut p = std::ptr::null_mut();
        o.query(&GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8), &mut p).ok()?;
        let config = IUnknown::from_raw(p);
        let id = HSTRING::from(id);
        let table = *(config.as_raw() as *const *const usize);
        // SetDefaultEndpoint is the eleventh after the three of IUnknown.
        let set: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, i32) -> HRESULT = std::mem::transmute(*table.add(13));
        for role in 0..3 {
            set(config.as_raw(), PCWSTR(id.as_ptr()), role).ok()?;
        }
        Ok(())
    }
}
fn paired() -> Result<Vec<Device>> {
    use windows::Devices::{Bluetooth::*, Enumeration::DeviceInformation};
    let sound = ends(DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0)).unwrap_or_default();
    let mut out: Vec<Device> = vec![];
    for d in DeviceInformation::FindAllAsyncAqsFilter(&BluetoothDevice::GetDeviceSelectorFromPairingState(true)?)?.join()? {
        let name = d.Name()?.to_string();
        let on = BluetoothDevice::FromIdAsync(&d.Id()?)?.join().and_then(|b| b.ConnectionStatus()).is_ok_and(|s| s == BluetoothConnectionStatus::Connected);
        out.push(Device { on, sound: sound.iter().any(|s| s.1.contains(&name)), name });
    }
    for d in DeviceInformation::FindAllAsyncAqsFilter(&BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?)?.join()? {
        let name = d.Name()?.to_string();
        if out.iter().all(|o| o.name != name) {
            let on = BluetoothLEDevice::FromIdAsync(&d.Id()?)?.join().and_then(|b| b.ConnectionStatus()).is_ok_and(|s| s == BluetoothConnectionStatus::Connected);
            out.push(Device { name, on, sound: false });
        }
    }
    out.sort_by_key(|d| (!d.on, !d.sound, d.name.to_lowercase()));
    Ok(out)
}
/// Headphones and speakers can be called or sent away through their sound driver.
fn link(name: &str, on: bool) -> Result<()> {
    use windows::Win32::Media::KernelStreaming::*;
    #[repr(C)]
    struct Ask(GUID, u32, u32);
    for (_, n, d) in ends(DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))? {
        if n.contains(name) {
            unsafe {
                let t: IDeviceTopology = d.Activate(CLSCTX_ALL, None)?;
                let to = t.GetConnector(0)?.GetDeviceIdConnectedTo()?;
                let far = sounds()?.GetDevice(PCWSTR(to.0));
                CoTaskMemFree(Some(to.0 as _));
                let ks: IKsControl = far?.Activate(CLSCTX_ALL, None)?;
                // KSPROPSETID_BtAudio: 0 connects, 1 disconnects.
                let ask = Ask(GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d), if on { 0 } else { 1 }, 1);
                let mut got = 0;
                ks.KsProperty(&ask as *const _ as _, size_of::<Ask>() as u32, std::ptr::null_mut(), 0, &mut got)?;
            }
        }
    }
    Ok(())
}

/// Talk to the built-in screen. Other monitors do not answer.
fn screen(code: u32, give: &[u8], get: &mut [u8]) -> Option<u32> {
    unsafe {
        let h = CreateFileW(w!(r"\\.\LCD"), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let mut n = 0;
        let r = DeviceIoControl(h, code, (!give.is_empty()).then_some(give.as_ptr() as _), give.len() as u32, (!get.is_empty()).then_some(get.as_mut_ptr() as _), get.len() as u32, Some(&mut n), None);
        let _ = CloseHandle(h);
        r.ok().map(|_| n)
    }
}
pub fn bright() -> Option<u8> {
    let mut b = [0u8; 3];
    screen(0x230498, &[], &mut b)?;
    // Which of the two counts depends on whether it is plugged in.
    Some(if b[0] & 1 != 0 { b[1] } else { b[2] }.min(100))
}
pub fn set_bright(v: u8) {
    let mut all = [0u8; 256];
    let Some(n) = screen(0x230494, &[], &mut all) else { return };
    // The screen knows only certain steps; never go fully dark.
    let v = v.clamp(1, 100);
    let v = all[..n as usize].iter().copied().min_by_key(|s| s.abs_diff(v)).unwrap_or(v);
    screen(0x23049C, &[3, v, v], &mut []);
}

struct Wlan(HANDLE);
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, None);
        }
    }
}
fn wlan() -> Option<(Wlan, GUID)> {
    unsafe {
        let (mut v, mut h) = (0, HANDLE::default());
        if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
            return None;
        }
        let h = Wlan(h);
        let mut l = std::ptr::null_mut();
        if WlanEnumInterfaces(h.0, None, &mut l) != 0 || l.is_null() {
            return None;
        }
        let g = ((*l).dwNumberOfItems > 0).then(|| (*l).InterfaceInfo[0].InterfaceGuid);
        WlanFreeMemory(l as _);
        Some((h, g?))
    }
}
/// The networks in reach, the one in use first, then the strongest.
fn networks() -> Option<Vec<Net>> {
    unsafe {
        let (h, g) = wlan()?;
        WlanScan(h.0, &g, None, None, None);
        let mut l = std::ptr::null_mut();
        if WlanGetAvailableNetworkList(h.0, &g, 0, None, &mut l) != 0 || l.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts((*l).Network.as_ptr(), (*l).dwNumberOfItems as usize);
        let mut out: Vec<Net> = vec![];
        for n in all {
            let len = (n.dot11Ssid.uSSIDLength as usize).min(32);
            let name = String::from_utf8_lossy(&n.dot11Ssid.ucSSID[..len]).into_owned();
            if name.is_empty() {
                continue;
            }
            let new = Net { name, bars: (n.wlanSignalQuality / 25).min(4) as u8, saved: n.dwFlags & 2 != 0, locked: n.bSecurityEnabled.as_bool(), on: n.dwFlags & 1 != 0 };
            match out.iter_mut().find(|o| o.name == new.name) {
                Some(o) => {
                    o.on |= new.on;
                    o.saved |= new.saved;
                    o.bars = o.bars.max(new.bars);
                }
                None => out.push(new),
            }
        }
        WlanFreeMemory(l as _);
        out.sort_by_key(|n| (!n.on, !n.saved, 4 - n.bars));
        Some(out)
    }
}
/// Only for networks Windows already has the password of.
fn join(name: &str) {
    unsafe {
        if let Some((h, g)) = wlan() {
            let p = HSTRING::from(name);
            WlanConnect(h.0, &g, &WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(p.as_ptr()), dot11BssType: dot11_BSS_type_any, ..Default::default() }, None);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn night_record() {
        let off: Vec<u8> = "43420100 0A020100 2A06 B8808CD006 2A2B0E 13 43420100 D00A02 C614 B0D9ACCF9BBFB8EE01 00000000".split(' ').flat_map(|w| (0..w.len() / 2).map(move |i| u8::from_str_radix(&w[i * 2..i * 2 + 2], 16).unwrap())).collect();
        assert_eq!(super::night_of(&off), Some(false));
        let on = super::night_with(&off, true, 1_782_775_864).unwrap();
        assert_eq!((super::night_of(&on), on[18], on.len()), (Some(true), 0x15, off.len() + 2));
        let time = |d: &[u8]| d[10..15].iter().enumerate().map(|(i, b)| ((b & 0x7F) as u64) << (7 * i)).sum::<u64>();
        assert_eq!(time(&on), 1_782_775_864);
        assert_eq!(super::night_with(&on, false, time(&off)).unwrap(), off);
        assert_eq!(super::night_of(b"something else entirely, of enough length"), None);
    }
    /// Turns night light and battery saver over and back. Aeroplane mode is only read and set to what it was.
    #[test]
    #[ignore]
    fn switches() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let wait = || std::thread::sleep(std::time::Duration::from_millis(1500));
        let (n, s, p) = (super::night(), super::saver(), super::plane());
        println!("night {n:?} saver {s:?} plane {p:?}");
        if let Some(n) = n {
            super::set_night(!n);
            wait();
            println!("night now {:?}", super::night());
            super::set_night(n);
            wait();
            println!("night back {:?}", super::night());
        }
        if let Some(s) = s {
            super::set_saver(!s);
            println!("saver now {:?}", super::saver());
            super::set_saver(s);
            println!("saver back {:?}", super::saver());
        }
        if let Ok(p) = p {
            println!("plane same again {:?} {:?}", super::set_plane(p), super::plane());
        }
    }
    /// Reads the real computer, and moves sound and brightness a little and back.
    #[test]
    #[ignore]
    fn real() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let s = super::read();
        println!("volume {:?} bright {:?} wifi {:?} bluetooth {:?} network known {}", s.volume, s.bright, s.wifi, s.bluetooth, s.network.is_some());
        println!("outputs {} using {} devices {:?} notes allowed {}", s.outs.len(), s.outs.iter().filter(|o| o.on).count(), super::paired().map(|d| (d.len(), d.iter().filter(|d| d.on).count(), d.iter().filter(|d| d.sound).count())), crate::sys::notes().is_some());
        if let Some(o) = s.outs.iter().find(|o| o.on) {
            println!("output again {:?}", super::use_output(&o.id));
        }
        let n = super::networks();
        println!("networks {:?}", n.map(|n| (n.len(), n.iter().filter(|n| n.on).count(), n.iter().filter(|n| n.saved).count())));
        if let Some(b) = s.bright {
            let to = if b > 50 { b - 10 } else { b + 10 };
            super::set_bright(to);
            std::thread::sleep(std::time::Duration::from_millis(400));
            println!("bright asked {to} got {:?}", super::bright());
            super::set_bright(b);
        }
        if let Some((v, _)) = s.volume {
            let to = if v > 50 { v - 10 } else { v + 10 };
            crate::sys::set_volume(to as f32 / 100.0);
            println!("volume asked {to} got {:?}", crate::sys::volume());
            crate::sys::set_volume(v as f32 / 100.0);
        }
    }
}
