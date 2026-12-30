use std::ffi::c_void;
use std::ptr;
use std::sync::Mutex;

pub type Hr = i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

#[repr(C)]
pub struct PropertyKey {
    pub fmtid: Guid,
    pub pid: u32,
}

#[repr(C)]
pub struct PropVariant {
    pub vt: u16,
    pub r1: u16,
    pub r2: u16,
    pub r3: u16,
    pub p: *mut u16,
    pub pad: usize,
}

const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
    d1: 0xBCDE0395,
    d2: 0xE52F,
    d3: 0x467C,
    d4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};

const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
    d1: 0xA95664D2,
    d2: 0x9614,
    d3: 0x4F35,
    d4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};

const IID_IAUDIO_CLIENT: Guid = Guid {
    d1: 0x1CB9AD4C,
    d2: 0xDBFA,
    d3: 0x4C32,
    d4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
};

const IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
    d1: 0xF294ACFC,
    d2: 0x3146,
    d3: 0x4483,
    d4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
};

const IID_IAUDIO_CAPTURE_CLIENT: Guid = Guid {
    d1: 0xC8ADBD64,
    d2: 0xE71E,
    d3: 0x48A0,
    d4: [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17],
};

const IID_IAUDIO_ENDPOINT_VOLUME: Guid = Guid {
    d1: 0x5CDF2C82,
    d2: 0x841E,
    d3: 0x4546,
    d4: [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
};

const CLSID_POLICY_CONFIG_CLIENT: Guid = Guid {
    d1: 0x870af99c,
    d2: 0x171d,
    d3: 0x4f9e,
    d4: [0xaf, 0x0d, 0xe6, 0x3d, 0xf4, 0x0c, 0x2b, 0xc9],
};

const IID_IPOLICY_CONFIG: Guid = Guid {
    d1: 0xf8679f50,
    d2: 0x850a,
    d3: 0x41cf,
    d4: [0x9c, 0x72, 0x43, 0x0f, 0x29, 0x02, 0x90, 0xc8],
};

const PKEY_FRIENDLY_NAME: PropertyKey = PropertyKey {
    fmtid: Guid {
        d1: 0xA45C254E,
        d2: 0xDF1C,
        d3: 0x4EFD,
        d4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    },
    pid: 14,
};

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> Hr;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        ctx: u32,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> Hr;
    fn CoTaskMemFree(p: *mut c_void);
    fn PropVariantClear(pv: *mut PropVariant) -> Hr;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(v: *mut i64) -> i32;
    fn QueryPerformanceFrequency(v: *mut i64) -> i32;
    fn SetConsoleOutputCP(cp: u32) -> i32;
    fn SetConsoleCtrlHandler(handler: Option<extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
}

#[link(name = "avrt")]
unsafe extern "system" {
    fn AvSetMmThreadCharacteristicsW(task: *const u16, idx: *mut u32) -> *mut c_void;
}

unsafe fn vt(p: *mut c_void, i: usize) -> *const c_void {
    unsafe {
        let table = *(p as *const *const *const c_void);
        *table.add(i)
    }
}

macro_rules! call {
    ($p:expr, $i:expr, ($($t:ty),*) -> $r:ty, $($a:expr),*) => {{
        let p: *mut c_void = $p;
        let f: extern "system" fn(*mut c_void $(, $t)*) -> $r =
            std::mem::transmute(vt(p, $i));
        f(p $(, $a)*)
    }};
}

pub fn chk(hr: Hr, what: &str) -> Result<(), String> {
    if hr < 0 {
        Err(format!("{} gagal (0x{:08X})", what, hr as u32))
    } else {
        Ok(())
    }
}

pub struct Com(pub *mut c_void);

unsafe impl Send for Com {}

impl Drop for Com {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let f: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(vt(self.0, 2));
                f(self.0);
            }
        }
    }
}

unsafe fn wide_to_string(p: *const u16) -> String {
    unsafe {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0usize;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

pub fn com_init() {
    unsafe {
        CoInitializeEx(ptr::null_mut(), 0);
    }
}

pub fn com_uninit() {
    unsafe {
        CoUninitialize();
    }
}

pub fn set_utf8() {
    unsafe {
        SetConsoleOutputCP(65001);
    }
}

pub fn timer_begin() {
    unsafe {
        timeBeginPeriod(1);
    }
}

pub fn timer_end() {
    unsafe {
        timeEndPeriod(1);
    }
}

pub fn pro_audio() {
    let name = to_wide("Pro Audio");
    let mut idx: u32 = 0;
    unsafe {
        AvSetMmThreadCharacteristicsW(name.as_ptr(), &mut idx);
    }
}

pub fn qpc_100ns() -> i64 {
    let mut c: i64 = 0;
    let mut f: i64 = 0;
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    if f <= 0 {
        return 0;
    }
    ((c as i128) * 10_000_000 / (f as i128)) as i64
}

pub fn float_format(ch: u16, rate: u32) -> [u8; 18] {
    let mut b = [0u8; 18];
    b[0..2].copy_from_slice(&3u16.to_le_bytes());
    b[2..4].copy_from_slice(&ch.to_le_bytes());
    b[4..8].copy_from_slice(&rate.to_le_bytes());
    b[8..12].copy_from_slice(&(rate * ch as u32 * 4).to_le_bytes());
    b[12..14].copy_from_slice(&(ch * 4).to_le_bytes());
    b[14..16].copy_from_slice(&32u16.to_le_bytes());
    b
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
    pub fn ptr(&self) -> *const u8 {
        self.raw as *const u8
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(self.raw);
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
            let n = d.name();
            return Some(DeviceInfo {
                id: id.to_string(),
                name: if n == "?" { name.to_string() } else { n },
            });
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

pub fn set_default_render(id: &str) -> Result<(), String> {
    unsafe {
        let mut p: *mut c_void = ptr::null_mut();
        chk(
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, ptr::null_mut(), 23, &IID_IPOLICY_CONFIG, &mut p),
            "CoCreateInstance(PolicyConfig)",
        )?;
        let com = Com(p);
        let w = to_wide(id);
        let mut first_err: Option<String> = None;
        for role in 0..3i32 {
            let hr = call!(com.0, 13, (*const u16, i32) -> Hr, w.as_ptr(), role);
            if hr < 0 && first_err.is_none() {
                first_err = Some(format!("SetDefaultEndpoint gagal (0x{:08X})", hr as u32));
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

static SAVED_DEFAULT: Mutex<Option<String>> = Mutex::new(None);

extern "system" fn ctrl_restore(_ctrl: u32) -> i32 {
    let prev = SAVED_DEFAULT.lock().ok().and_then(|mut g| g.take());
    if let Some(prev) = prev {
        com_init();
        let _ = set_default_render(&prev);
        com_uninit();
    }
    0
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
        SetConsoleCtrlHandler(Some(ctrl_restore), 1);
    }
    Some(prev_name)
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

pub struct Enumerator(Com);
pub struct Device(Com);
pub struct AudioClient(Com);
pub struct RenderClient(Com);
pub struct CaptureClient(Com);
pub struct EndpointVolume(Com);

impl EndpointVolume {
    pub fn set_volume(&self, level: f32) -> Result<(), String> {
        unsafe {
            chk(
                call!((self.0).0, 7, (f32, *const Guid) -> Hr, level.clamp(0.0, 1.0), ptr::null()),
                "SetMasterVolumeLevelScalar",
            )
        }
    }

    pub fn set_mute(&self, mute: bool) -> Result<(), String> {
        unsafe {
            chk(
                call!((self.0).0, 14, (i32, *const Guid) -> Hr, if mute { 1 } else { 0 }, ptr::null()),
                "SetMute",
            )
        }
    }

    pub fn volume(&self) -> Result<f32, String> {
        unsafe {
            let mut v: f32 = 0.0;
            chk(call!((self.0).0, 9, (*mut f32) -> Hr, &mut v), "GetMasterVolumeLevelScalar")?;
            Ok(v)
        }
    }

    pub fn muted(&self) -> Result<bool, String> {
        unsafe {
            let mut m: i32 = 0;
            chk(call!((self.0).0, 15, (*mut i32) -> Hr, &mut m), "GetMute")?;
            Ok(m != 0)
        }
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
            let mut p: *mut c_void = ptr::null_mut();
            chk(
                CoCreateInstance(
                    &CLSID_MM_DEVICE_ENUMERATOR,
                    ptr::null_mut(),
                    23,
                    &IID_IMM_DEVICE_ENUMERATOR,
                    &mut p,
                ),
                "CoCreateInstance",
            )?;
            Ok(Enumerator(Com(p)))
        }
    }

    pub fn list(&self, flow: u32) -> Result<Vec<DeviceInfo>, String> {
        unsafe {
            let mut coll: *mut c_void = ptr::null_mut();
            chk(
                call!((self.0).0, 3, (u32, u32, *mut *mut c_void) -> Hr, flow, 1, &mut coll),
                "EnumAudioEndpoints",
            )?;
            let coll = Com(coll);
            let mut count: u32 = 0;
            chk(call!(coll.0, 3, (*mut u32) -> Hr, &mut count), "GetCount")?;
            let mut out = Vec::new();
            for i in 0..count {
                let mut d: *mut c_void = ptr::null_mut();
                if call!(coll.0, 4, (u32, *mut *mut c_void) -> Hr, i, &mut d) < 0 {
                    continue;
                }
                let dev = Device(Com(d));
                if let Ok(id) = dev.id() {
                    out.push(DeviceInfo { id, name: dev.name() });
                }
            }
            Ok(out)
        }
    }

    pub fn default_device(&self, flow: u32) -> Result<Device, String> {
        unsafe {
            let mut d: *mut c_void = ptr::null_mut();
            chk(
                call!((self.0).0, 4, (u32, u32, *mut *mut c_void) -> Hr, flow, 0, &mut d),
                "GetDefaultAudioEndpoint",
            )?;
            Ok(Device(Com(d)))
        }
    }

    pub fn get(&self, id: &str) -> Result<Device, String> {
        unsafe {
            let w = to_wide(id);
            let mut d: *mut c_void = ptr::null_mut();
            chk(
                call!((self.0).0, 5, (*const u16, *mut *mut c_void) -> Hr, w.as_ptr(), &mut d),
                "GetDevice",
            )?;
            Ok(Device(Com(d)))
        }
    }
}

impl Device {
    pub fn id(&self) -> Result<String, String> {
        unsafe {
            let mut p: *mut u16 = ptr::null_mut();
            chk(call!((self.0).0, 5, (*mut *mut u16) -> Hr, &mut p), "GetId")?;
            let s = wide_to_string(p);
            CoTaskMemFree(p as *mut c_void);
            Ok(s)
        }
    }

    pub fn name(&self) -> String {
        unsafe {
            let mut ps: *mut c_void = ptr::null_mut();
            if call!((self.0).0, 4, (u32, *mut *mut c_void) -> Hr, 0, &mut ps) < 0 {
                return String::from("?");
            }
            let ps = Com(ps);
            let mut pv = PropVariant {
                vt: 0,
                r1: 0,
                r2: 0,
                r3: 0,
                p: ptr::null_mut(),
                pad: 0,
            };
            let hr = call!(ps.0, 5, (*const PropertyKey, *mut PropVariant) -> Hr, &PKEY_FRIENDLY_NAME, &mut pv);
            let mut s = String::from("?");
            if hr >= 0 && pv.vt == 31 {
                s = wide_to_string(pv.p);
            }
            PropVariantClear(&mut pv);
            s
        }
    }

    pub fn client(&self) -> Result<AudioClient, String> {
        unsafe {
            let mut p: *mut c_void = ptr::null_mut();
            chk(
                call!(
                    (self.0).0,
                    3,
                    (*const Guid, u32, *mut c_void, *mut *mut c_void) -> Hr,
                    &IID_IAUDIO_CLIENT,
                    23,
                    ptr::null_mut(),
                    &mut p
                ),
                "Activate",
            )?;
            Ok(AudioClient(Com(p)))
        }
    }

    pub fn endpoint_volume(&self) -> Result<EndpointVolume, String> {
        unsafe {
            let mut p: *mut c_void = ptr::null_mut();
            chk(
                call!(
                    (self.0).0,
                    3,
                    (*const Guid, u32, *mut c_void, *mut *mut c_void) -> Hr,
                    &IID_IAUDIO_ENDPOINT_VOLUME,
                    23,
                    ptr::null_mut(),
                    &mut p
                ),
                "Activate(volume)",
            )?;
            Ok(EndpointVolume(Com(p)))
        }
    }
}

impl AudioClient {
    pub fn initialize(&self, flags: u32, duration: i64, fmt: *const u8) -> Result<(), String> {
        unsafe {
            chk(
                call!(
                    (self.0).0,
                    3,
                    (u32, u32, i64, i64, *const c_void, *const Guid) -> Hr,
                    0,
                    flags,
                    duration,
                    0,
                    fmt as *const c_void,
                    ptr::null()
                ),
                "Initialize",
            )
        }
    }

    pub fn buffer_size(&self) -> Result<u32, String> {
        unsafe {
            let mut n: u32 = 0;
            chk(call!((self.0).0, 4, (*mut u32) -> Hr, &mut n), "GetBufferSize")?;
            Ok(n)
        }
    }

    pub fn stream_latency(&self) -> Result<i64, String> {
        unsafe {
            let mut n: i64 = 0;
            chk(call!((self.0).0, 5, (*mut i64) -> Hr, &mut n), "GetStreamLatency")?;
            Ok(n)
        }
    }

    pub fn padding(&self) -> Result<u32, String> {
        unsafe {
            let mut n: u32 = 0;
            chk(call!((self.0).0, 6, (*mut u32) -> Hr, &mut n), "GetCurrentPadding")?;
            Ok(n)
        }
    }

    pub fn mix_format(&self) -> Result<MixFormat, String> {
        unsafe {
            let mut p: *mut c_void = ptr::null_mut();
            chk(call!((self.0).0, 8, (*mut *mut c_void) -> Hr, &mut p), "GetMixFormat")?;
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
                fmt: Fmt {
                    ch,
                    rate,
                    bits,
                    float,
                    block,
                },
                raw: p,
            })
        }
    }

    pub fn start(&self) -> Result<(), String> {
        unsafe { chk(call!((self.0).0, 10, () -> Hr,), "Start") }
    }

    pub fn stop(&self) -> Result<(), String> {
        unsafe { chk(call!((self.0).0, 11, () -> Hr,), "Stop") }
    }

    pub fn render_service(&self) -> Result<RenderClient, String> {
        unsafe {
            let mut p: *mut c_void = ptr::null_mut();
            chk(
                call!((self.0).0, 14, (*const Guid, *mut *mut c_void) -> Hr, &IID_IAUDIO_RENDER_CLIENT, &mut p),
                "GetService(render)",
            )?;
            Ok(RenderClient(Com(p)))
        }
    }

    pub fn capture_service(&self) -> Result<CaptureClient, String> {
        unsafe {
            let mut p: *mut c_void = ptr::null_mut();
            chk(
                call!((self.0).0, 14, (*const Guid, *mut *mut c_void) -> Hr, &IID_IAUDIO_CAPTURE_CLIENT, &mut p),
                "GetService(capture)",
            )?;
            Ok(CaptureClient(Com(p)))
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
            let mut d: *mut u8 = ptr::null_mut();
            chk(call!((self.0).0, 3, (u32, *mut *mut u8) -> Hr, n, &mut d), "GetBuffer")?;
            ptr::copy_nonoverlapping(frames.as_ptr() as *const u8, d, frames.len() * 8);
            chk(call!((self.0).0, 4, (u32, u32) -> Hr, n, 0), "ReleaseBuffer")
        }
    }
}

impl CaptureClient {
    pub fn read(&self, block: usize) -> Result<Option<Packet>, String> {
        unsafe {
            let mut n: u32 = 0;
            chk(call!((self.0).0, 5, (*mut u32) -> Hr, &mut n), "GetNextPacketSize")?;
            if n == 0 {
                return Ok(None);
            }
            let mut d: *mut u8 = ptr::null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            let mut dev: u64 = 0;
            let mut q: u64 = 0;
            chk(
                call!(
                    (self.0).0,
                    3,
                    (*mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> Hr,
                    &mut d,
                    &mut frames,
                    &mut flags,
                    &mut dev,
                    &mut q
                ),
                "GetBuffer",
            )?;
            let silent = flags & 2 != 0;
            let mut data = Vec::new();
            if !silent && !d.is_null() {
                data = std::slice::from_raw_parts(d, frames as usize * block).to_vec();
            }
            chk(call!((self.0).0, 4, (u32) -> Hr, frames), "ReleaseBuffer")?;
            Ok(Some(Packet {
                data,
                frames,
                silent,
                qpc: q as i64,
            }))
        }
    }
}
