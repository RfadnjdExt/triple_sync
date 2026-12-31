use std::ffi::c_void;
use std::ptr;
use std::sync::Mutex;
use windows::core::{interface, BOOL, GUID, HRESULT, IUnknown, PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, EDataFlow, WAVEFORMATEX,
};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
    STGM,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToStringAlloc,
};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;

const PKEY_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, device_id: PCWSTR, role: i32) -> HRESULT;
    fn set_endpoint_visibility(&self, device_id: PCWSTR, visible: i32) -> HRESULT;
}

fn wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

unsafe fn pwstr_to_string(p: PWSTR) -> String {
    unsafe {
        if p.0.is_null() {
            return String::new();
        }
        let mut n = 0usize;
        while *p.0.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p.0, n))
    }
}

fn err(what: &str, e: windows::core::Error) -> String {
    format!("{} gagal: {}", what, e)
}

pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn com_init_sta() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

pub fn com_uninit() {
    unsafe {
        CoUninitialize();
    }
}

pub fn timer_begin() {
    unsafe {
        let _ = timeBeginPeriod(1);
    }
}

pub fn timer_end() {
    unsafe {
        let _ = timeEndPeriod(1);
    }
}

pub fn pro_audio() {
    let name = wide("Pro Audio");
    let mut idx: u32 = 0;
    unsafe {
        let _ = AvSetMmThreadCharacteristicsW(PCWSTR(name.as_ptr()), &mut idx);
    }
}

pub fn qpc_100ns() -> i64 {
    let mut c: i64 = 0;
    let mut f: i64 = 0;
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    if f <= 0 {
        return 0;
    }
    ((c as i128) * 10_000_000 / (f as i128)) as i64
}

pub fn float_format(ch: u16, rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: ch,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * ch as u32 * 4,
        nBlockAlign: ch * 4,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

#[derive(Clone, Copy)]
pub struct Fmt {
    pub ch: usize,
    pub rate: u32,
    pub bits: usize,
    pub float: bool,
    pub block: usize,
}

pub struct MixFormat {
    pub fmt: Fmt,
    raw: *mut c_void,
}

impl MixFormat {
    pub fn ptr(&self) -> *const WAVEFORMATEX {
        self.raw as *const WAVEFORMATEX
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(Some(self.raw as *const c_void));
        }
    }
}

#[derive(Clone)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

pub fn clean_name(s: &str) -> String {
    let lower = s.to_lowercase();
    let cs: Vec<char> = lower.chars().collect();
    let mut out = String::with_capacity(lower.len());
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '(' {
            let mut j = i + 1;
            while j < cs.len() && cs[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < cs.len() && cs[j] == '-' {
                j += 1;
                while j < cs.len() && (cs[j] == ' ' || cs[j] == '-') {
                    j += 1;
                }
                out.push('(');
                i = j;
                continue;
            }
        }
        if cs[i].is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(cs[i]);
        }
        i += 1;
    }
    out.trim().to_string()
}

pub fn match_name<'a>(list: &'a [DeviceInfo], want: &str) -> Option<&'a DeviceInfo> {
    let w = clean_name(want);
    if w.is_empty() {
        return None;
    }
    list.iter()
        .find(|d| clean_name(&d.name) == w)
        .or_else(|| list.iter().find(|d| clean_name(&d.name).starts_with(&w)))
        .or_else(|| list.iter().find(|d| clean_name(&d.name).contains(&w)))
}

pub fn resolve_in(en: &Enumerator, id: &str, name: &str) -> Option<DeviceInfo> {
    if !id.is_empty() {
        if let Ok(d) = en.get(id) {
            if d.active() {
                let n = d.name();
                return Some(DeviceInfo {
                    id: id.to_string(),
                    name: if n == "?" { name.to_string() } else { n },
                });
            }
        }
    }
    if name.is_empty() {
        return None;
    }
    let list = en.list(0).ok()?;
    match_name(&list, name).cloned()
}

pub fn resolve_dev(id: &str, name: &str) -> Option<DeviceInfo> {
    let en = Enumerator::new().ok()?;
    resolve_in(&en, id, name)
}

pub fn list_devices(flow: u32) -> Result<Vec<DeviceInfo>, String> {
    Enumerator::new()?.list(flow)
}

pub fn set_default_render(id: &str) -> Result<(), String> {
    unsafe {
        let policy: IPolicyConfig =
            CoCreateInstance(&CLSID_POLICY_CONFIG, None::<&IUnknown>, CLSCTX_ALL)
                .map_err(|e| err("CoCreateInstance(PolicyConfig)", e))?;
        let w = wide(id);
        let mut first_err: Option<String> = None;
        for role in 0..3i32 {
            let hr = policy.set_default_endpoint(PCWSTR(w.as_ptr()), role);
            if hr.is_err() && first_err.is_none() {
                first_err = Some(format!("SetDefaultEndpoint gagal (0x{:08X})", hr.0 as u32));
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

static SAVED_DEFAULT: Mutex<Option<String>> = Mutex::new(None);

unsafe extern "system" fn ctrl_restore(_ctrl: u32) -> BOOL {
    let prev = SAVED_DEFAULT.lock().ok().and_then(|mut g| g.take());
    if let Some(prev) = prev {
        com_init();
        let _ = set_default_render(&prev);
        com_uninit();
    }
    BOOL(0)
}

pub fn capture_to_default(capture_id: &str, capture_name: &str) -> Option<String> {
    if !clean_name(capture_name).starts_with("cable input") {
        return None;
    }
    let en = Enumerator::new().ok()?;
    let prev = en.default_device(0).ok()?.id().ok()?;
    if prev.eq_ignore_ascii_case(capture_id) {
        return None;
    }
    if set_default_render(capture_id).is_err() {
        return None;
    }
    let prev_name = resolve_in(&en, &prev, "").map(|d| d.name).unwrap_or_else(|| prev.clone());
    if let Ok(mut g) = SAVED_DEFAULT.lock() {
        *g = Some(prev);
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(ctrl_restore), true);
    }
    Some(prev_name)
}

pub fn keep_default(capture_id: &str, capture_name: &str) -> bool {
    clean_name(capture_name).starts_with("cable input")
        && set_default_render(capture_id).is_ok()
}

pub fn ensure_input_volume(id: &str) -> bool {
    let Ok(en) = Enumerator::new() else { return false };
    let Ok(dev) = en.get(id) else { return false };
    let Ok(ev) = dev.endpoint_volume() else { return false };
    let muted = ev.muted().unwrap_or(false);
    let vol = ev.volume().unwrap_or(1.0);
    if muted || vol <= 0.001 {
        let _ = ev.set_mute(false);
        let _ = ev.set_volume(1.0);
        true
    } else {
        false
    }
}

pub fn restore_default(capture_id: &str) -> Option<String> {
    let prev = SAVED_DEFAULT.lock().ok()?.take()?;
    let en = Enumerator::new().ok();
    let cur = en.as_ref().and_then(|e| e.default_device(0).ok()).and_then(|d| d.id().ok());
    let still_capture = cur.as_deref().map(|c| c.eq_ignore_ascii_case(capture_id)).unwrap_or(false);
    if !still_capture {
        return None;
    }
    let name = en
        .as_ref()
        .and_then(|e| resolve_in(e, &prev, ""))
        .map(|d| d.name)
        .unwrap_or_else(|| prev.clone());
    if set_default_render(&prev).is_err() {
        if let Ok(mut g) = SAVED_DEFAULT.lock() {
            *g = Some(prev);
        }
        return None;
    }
    Some(name)
}

pub struct Enumerator(IMMDeviceEnumerator);
pub struct Device(IMMDevice);
pub struct AudioClient(IAudioClient);
pub struct RenderClient(IAudioRenderClient);
pub struct CaptureClient(IAudioCaptureClient);
pub struct EndpointVolume(IAudioEndpointVolume);

impl EndpointVolume {
    pub fn set_volume(&self, level: f32) -> Result<(), String> {
        unsafe {
            self.0
                .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), ptr::null())
                .map_err(|e| err("SetMasterVolumeLevelScalar", e))
        }
    }

    pub fn set_mute(&self, mute: bool) -> Result<(), String> {
        unsafe { self.0.SetMute(mute, ptr::null()).map_err(|e| err("SetMute", e)) }
    }

    pub fn volume(&self) -> Result<f32, String> {
        unsafe { self.0.GetMasterVolumeLevelScalar().map_err(|e| err("GetMasterVolumeLevelScalar", e)) }
    }

    pub fn muted(&self) -> Result<bool, String> {
        unsafe { self.0.GetMute().map(|b| b.as_bool()).map_err(|e| err("GetMute", e)) }
    }
}

pub struct Packet {
    pub data: Vec<u8>,
    pub frames: u32,
    pub silent: bool,
    pub qpc: i64,
}

impl Enumerator {
    pub fn new() -> Result<Enumerator, String> {
        unsafe {
            let e: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None::<&windows::core::IUnknown>, CLSCTX_ALL)
                    .map_err(|e| err("CoCreateInstance(MMDeviceEnumerator)", e))?;
            Ok(Enumerator(e))
        }
    }

    pub fn list(&self, flow: u32) -> Result<Vec<DeviceInfo>, String> {
        unsafe {
            let coll = self
                .0
                .EnumAudioEndpoints(EDataFlow(flow as i32), DEVICE_STATE_ACTIVE)
                .map_err(|e| err("EnumAudioEndpoints", e))?;
            let count = coll.GetCount().map_err(|e| err("GetCount", e))?;
            let mut out = Vec::new();
            for i in 0..count {
                let Ok(d) = coll.Item(i) else { continue };
                let dev = Device(d);
                if let Ok(id) = dev.id() {
                    out.push(DeviceInfo { id, name: dev.name() });
                }
            }
            Ok(out)
        }
    }

    pub fn default_device(&self, flow: u32) -> Result<Device, String> {
        unsafe {
            let d = self
                .0
                .GetDefaultAudioEndpoint(EDataFlow(flow as i32), eConsole)
                .map_err(|e| err("GetDefaultAudioEndpoint", e))?;
            Ok(Device(d))
        }
    }

    pub fn get(&self, id: &str) -> Result<Device, String> {
        unsafe {
            let w = wide(id);
            let d = self.0.GetDevice(PCWSTR(w.as_ptr())).map_err(|e| err("GetDevice", e))?;
            Ok(Device(d))
        }
    }
}

impl Device {
    pub fn active(&self) -> bool {
        unsafe {
            self.0
                .GetState()
                .map(|s| s == DEVICE_STATE_ACTIVE)
                .unwrap_or(false)
        }
    }

    pub fn id(&self) -> Result<String, String> {
        unsafe {
            let p = self.0.GetId().map_err(|e| err("GetId", e))?;
            let s = pwstr_to_string(p);
            CoTaskMemFree(Some(p.0 as *const c_void));
            Ok(s)
        }
    }

    pub fn name(&self) -> String {
        unsafe {
            let Ok(store) = self.0.OpenPropertyStore(STGM(0)) else { return String::from("?") };
            let Ok(mut pv) = store.GetValue(&PKEY_FRIENDLY_NAME) else { return String::from("?") };
            let mut s = String::from("?");
            if let Ok(p) = PropVariantToStringAlloc(&pv) {
                s = pwstr_to_string(p);
                CoTaskMemFree(Some(p.0 as *const c_void));
            }
            let _ = PropVariantClear(&mut pv);
            s
        }
    }

    pub fn client(&self) -> Result<AudioClient, String> {
        unsafe {
            let c: IAudioClient = self
                .0
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| err("Activate(IAudioClient)", e))?;
            Ok(AudioClient(c))
        }
    }

    pub fn endpoint_volume(&self) -> Result<EndpointVolume, String> {
        unsafe {
            let v: IAudioEndpointVolume = self
                .0
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| err("Activate(IAudioEndpointVolume)", e))?;
            Ok(EndpointVolume(v))
        }
    }
}

impl AudioClient {
    pub fn initialize(&self, flags: u32, duration: i64, fmt: *const WAVEFORMATEX) -> Result<(), String> {
        unsafe {
            self.0
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, duration, 0, fmt, None)
                .map_err(|e| err("Initialize", e))
        }
    }

    pub fn buffer_size(&self) -> Result<u32, String> {
        unsafe { self.0.GetBufferSize().map_err(|e| err("GetBufferSize", e)) }
    }

    pub fn stream_latency(&self) -> Result<i64, String> {
        unsafe { self.0.GetStreamLatency().map_err(|e| err("GetStreamLatency", e)) }
    }

    pub fn padding(&self) -> Result<u32, String> {
        unsafe { self.0.GetCurrentPadding().map_err(|e| err("GetCurrentPadding", e)) }
    }

    pub fn mix_format(&self) -> Result<MixFormat, String> {
        unsafe {
            let p = self.0.GetMixFormat().map_err(|e| err("GetMixFormat", e))?;
            let b = p as *const u8;
            let tag = ptr::read_unaligned(b as *const u16);
            let ch = ptr::read_unaligned(b.add(2) as *const u16) as usize;
            let rate = ptr::read_unaligned(b.add(4) as *const u32);
            let block = ptr::read_unaligned(b.add(12) as *const u16) as usize;
            let bits = ptr::read_unaligned(b.add(14) as *const u16) as usize;
            let cb = ptr::read_unaligned(b.add(16) as *const u16);
            let float = if tag == 3 {
                true
            } else if tag == 0xFFFE && cb >= 22 {
                ptr::read_unaligned(b.add(24) as *const u32) == 3
            } else {
                false
            };
            Ok(MixFormat {
                fmt: Fmt { ch, rate, bits, float, block },
                raw: p as *mut c_void,
            })
        }
    }

    pub fn start(&self) -> Result<(), String> {
        unsafe { self.0.Start().map_err(|e| err("Start", e)) }
    }

    pub fn stop(&self) -> Result<(), String> {
        unsafe { self.0.Stop().map_err(|e| err("Stop", e)) }
    }

    pub fn render_service(&self) -> Result<RenderClient, String> {
        unsafe {
            let c: IAudioRenderClient = self.0.GetService().map_err(|e| err("GetService(render)", e))?;
            Ok(RenderClient(c))
        }
    }

    pub fn capture_service(&self) -> Result<CaptureClient, String> {
        unsafe {
            let c: IAudioCaptureClient = self.0.GetService().map_err(|e| err("GetService(capture)", e))?;
            Ok(CaptureClient(c))
        }
    }
}

impl RenderClient {
    pub fn write(&self, frames: &[[f32; 2]]) -> Result<(), String> {
        if frames.is_empty() {
            return Ok(());
        }
        unsafe {
            let n = frames.len() as u32;
            let d = self.0.GetBuffer(n).map_err(|e| err("GetBuffer(render)", e))?;
            ptr::copy_nonoverlapping(frames.as_ptr() as *const u8, d, frames.len() * 8);
            self.0.ReleaseBuffer(n, 0).map_err(|e| err("ReleaseBuffer(render)", e))
        }
    }
}

impl CaptureClient {
    pub fn read(&self, block: usize) -> Result<Option<Packet>, String> {
        unsafe {
            let n = self.0.GetNextPacketSize().map_err(|e| err("GetNextPacketSize", e))?;
            if n == 0 {
                return Ok(None);
            }
            let mut d: *mut u8 = ptr::null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            let mut q: u64 = 0;
            self.0
                .GetBuffer(&mut d, &mut frames, &mut flags, None, Some(&mut q))
                .map_err(|e| err("GetBuffer(capture)", e))?;
            let silent = flags & 2 != 0;
            let mut data = Vec::new();
            if !silent && !d.is_null() {
                data = std::slice::from_raw_parts(d, frames as usize * block).to_vec();
            }
            self.0.ReleaseBuffer(frames).map_err(|e| err("ReleaseBuffer(capture)", e))?;
            Ok(Some(Packet { data, frames, silent, qpc: q as i64 }))
        }
    }
}
