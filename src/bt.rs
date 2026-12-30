use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

type Handle = *mut c_void;
type Hr = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const AUDIO_SINK: Guid = Guid { d1: 0x110b, d2: 0, d3: 0x1000, d4: [0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb] };
const AVRCP_TARGET: Guid = Guid { d1: 0x110c, d2: 0, d3: 0x1000, d4: [0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb] };
const AVRCP_CONTROLLER: Guid = Guid { d1: 0x110e, d2: 0, d3: 0x1000, d4: [0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb] };

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
union BluetoothAddress {
    ull_long: u64,
    rg_bytes: [u8; 6],
}

const MAX_NAME: usize = 248;

#[repr(C)]
struct BluetoothDeviceInfo {
    dw_size: u32,
    address: BluetoothAddress,
    ul_class_of_device: u32,
    f_connected: i32,
    f_remembered: i32,
    f_authenticated: i32,
    st_last_seen: SystemTime,
    st_last_used: SystemTime,
    sz_name: [u16; MAX_NAME],
}

impl BluetoothDeviceInfo {
    fn new() -> BluetoothDeviceInfo {
        let st = SystemTime { year: 0, month: 0, day_of_week: 0, day: 0, hour: 0, minute: 0, second: 0, milliseconds: 0 };
        BluetoothDeviceInfo {
            dw_size: std::mem::size_of::<BluetoothDeviceInfo>() as u32,
            address: BluetoothAddress { ull_long: 0 },
            ul_class_of_device: 0,
            f_connected: 0,
            f_remembered: 0,
            f_authenticated: 0,
            st_last_seen: st,
            st_last_used: st,
            sz_name: [0; MAX_NAME],
        }
    }

    fn name(&self) -> String {
        let mut n = 0usize;
        while n < self.sz_name.len() && self.sz_name[n] != 0 {
            n += 1;
        }
        String::from_utf16_lossy(&self.sz_name[..n]).trim().to_string()
    }
}

#[repr(C)]
struct BluetoothFindRadioParams {
    dw_size: u32,
}

#[repr(C)]
struct BluetoothDeviceSearchParams {
    dw_size: u32,
    f_return_authenticated: i32,
    f_return_remembered: i32,
    f_return_unknown: i32,
    f_return_connected: i32,
    f_issue_inquiry: i32,
    c_timeout_multiplier: u8,
    h_radio: Handle,
}

#[link(name = "bthprops")]
unsafe extern "system" {
    fn BluetoothFindFirstRadio(pbtfrp: *const BluetoothFindRadioParams, ph_radio: *mut Handle) -> Handle;
    fn BluetoothFindRadioClose(h_find: Handle) -> i32;
    fn BluetoothFindFirstDevice(pbtsp: *const BluetoothDeviceSearchParams, pbtbi: *mut BluetoothDeviceInfo) -> Handle;
    fn BluetoothFindNextDevice(h_find: Handle, pbtbi: *mut BluetoothDeviceInfo) -> i32;
    fn BluetoothFindDeviceClose(h_find: Handle) -> i32;
    fn BluetoothAuthenticateDeviceEx(
        hwnd_parent: *mut c_void,
        h_radio: Handle,
        pbtbi: *mut BluetoothDeviceInfo,
        pbt_oob_data: *mut c_void,
        authentication_requirements: u32,
    ) -> Hr;
    fn BluetoothSetServiceState(h_radio: Handle, pbtbi: *mut BluetoothDeviceInfo, p_guid_service: *const Guid, dw_service_flags: u32) -> u32;
    fn BluetoothRemoveDevice(p_address: *const BluetoothAddress) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(h: Handle) -> i32;
}

pub struct Found {
    pub name: String,
    pub detail: String,
}

fn lower(s: &str) -> String {
    s.trim().to_lowercase()
}

fn matches(bt_name: &str, keyword: &str) -> bool {
    !bt_name.is_empty() && !keyword.is_empty() && (bt_name == keyword || bt_name.contains(keyword) || keyword.contains(bt_name))
}

pub fn keyword(endpoint_name: &str) -> String {
    let s = crate::win::clean_name(endpoint_name);
    if let Some(a) = s.find('(') {
        if let Some(b) = s.rfind(')') {
            if b > a + 1 {
                let inner = s[a + 1..b].trim();
                if !inner.is_empty() {
                    return inner.to_string();
                }
            }
        }
    }
    s
}

unsafe fn cleanup_with_radio(radio: Handle, keyword: &str, stop: &AtomicBool) -> usize {
    unsafe {
    let search = BluetoothDeviceSearchParams {
        dw_size: std::mem::size_of::<BluetoothDeviceSearchParams>() as u32,
        f_return_authenticated: 1,
        f_return_remembered: 1,
        f_return_unknown: 0,
        f_return_connected: 1,
        f_issue_inquiry: 0,
        c_timeout_multiplier: 0,
        h_radio: radio,
    };
    let mut info = BluetoothDeviceInfo::new();
    let h = BluetoothFindFirstDevice(&search, &mut info);
    if h.is_null() {
        return 0;
    }
    let mut removed = 0usize;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let low = lower(&info.name());
        if info.f_connected == 0
            && (info.f_remembered != 0 || info.f_authenticated != 0)
            && matches(&low, keyword)
        {
            if BluetoothRemoveDevice(&info.address) == 0 {
                removed += 1;
            }
        }
        info = BluetoothDeviceInfo::new();
        if BluetoothFindNextDevice(h, &mut info) == 0 {
            break;
        }
    }
    BluetoothFindDeviceClose(h);
    removed
    }
}

pub fn cleanup_stale(keywords: &[String], stop: &AtomicBool) -> usize {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return 0;
    }
    unsafe {
        let radio_params = BluetoothFindRadioParams { dw_size: std::mem::size_of::<BluetoothFindRadioParams>() as u32 };
        let mut radio: Handle = ptr::null_mut();
        let find = BluetoothFindFirstRadio(&radio_params, &mut radio);
        if find.is_null() {
            return 0;
        }
        let mut removed = 0usize;
        for k in &kw {
            removed += cleanup_with_radio(radio, k, stop);
        }
        BluetoothFindRadioClose(find);
        CloseHandle(radio);
        removed
    }
}

pub fn ensure_audio(keywords: &[String]) -> Vec<Found> {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return Vec::new();
    }
    unsafe {
        let radio_params = BluetoothFindRadioParams { dw_size: std::mem::size_of::<BluetoothFindRadioParams>() as u32 };
        let mut radio: Handle = ptr::null_mut();
        let find = BluetoothFindFirstRadio(&radio_params, &mut radio);
        if find.is_null() {
            return Vec::new();
        }
        let search = BluetoothDeviceSearchParams {
            dw_size: std::mem::size_of::<BluetoothDeviceSearchParams>() as u32,
            f_return_authenticated: 1,
            f_return_remembered: 1,
            f_return_unknown: 0,
            f_return_connected: 1,
            f_issue_inquiry: 0,
            c_timeout_multiplier: 0,
            h_radio: radio,
        };
        let mut info = BluetoothDeviceInfo::new();
        let h = BluetoothFindFirstDevice(&search, &mut info);
        let mut found = Vec::new();
        if !h.is_null() {
            loop {
                let name = info.name();
                let low = lower(&name);
                if info.f_connected != 0
                    && (info.f_authenticated != 0 || info.f_remembered != 0)
                    && kw.iter().any(|k| matches(&low, k))
                {
                    let mut svc_err = 0u32;
                    for g in [&AUDIO_SINK, &AVRCP_TARGET, &AVRCP_CONTROLLER] {
                        let rc = BluetoothSetServiceState(radio, &mut info, g, 1);
                        if rc != 0 && svc_err == 0 {
                            svc_err = rc;
                        }
                    }
                    let detail = if svc_err == 0 {
                        String::from("sudah tersambung, layanan audio aktif")
                    } else {
                        format!("sudah tersambung (kode layanan 0x{:X})", svc_err)
                    };
                    found.push(Found { name, detail });
                }
                info = BluetoothDeviceInfo::new();
                if BluetoothFindNextDevice(h, &mut info) == 0 {
                    break;
                }
            }
            BluetoothFindDeviceClose(h);
        }
        BluetoothFindRadioClose(find);
        CloseHandle(radio);
        found
    }
}

pub fn scan_and_pair(keywords: &[String]) -> Result<Vec<Found>, String> {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let radio_params = BluetoothFindRadioParams { dw_size: std::mem::size_of::<BluetoothFindRadioParams>() as u32 };
        let mut radio: Handle = ptr::null_mut();
        let find = BluetoothFindFirstRadio(&radio_params, &mut radio);
        if find.is_null() {
            return Err(String::from("radio Bluetooth tidak tersedia"));
        }
        let search = BluetoothDeviceSearchParams {
            dw_size: std::mem::size_of::<BluetoothDeviceSearchParams>() as u32,
            f_return_authenticated: 0,
            f_return_remembered: 0,
            f_return_unknown: 1,
            f_return_connected: 0,
            f_issue_inquiry: 1,
            c_timeout_multiplier: 8,
            h_radio: radio,
        };
        let mut info = BluetoothDeviceInfo::new();
        let h = BluetoothFindFirstDevice(&search, &mut info);
        let mut matches_new: Vec<(String, String, BluetoothDeviceInfo)> = Vec::new();
        if !h.is_null() {
            loop {
                let name = info.name();
                let low = lower(&name);
                if let Some(k) = kw.iter().find(|k| matches(&low, k)) {
                    matches_new.push((name, k.clone(), info));
                }
                info = BluetoothDeviceInfo::new();
                if BluetoothFindNextDevice(h, &mut info) == 0 {
                    break;
                }
            }
            BluetoothFindDeviceClose(h);
        }
        let mut found = Vec::new();
        let never = AtomicBool::new(false);
        for (name, k, mut info) in matches_new {
            let removed = cleanup_with_radio(radio, &k, &never);
            let hr = BluetoothAuthenticateDeviceEx(ptr::null_mut(), radio, &mut info, ptr::null_mut(), 0);
            let mut svc_err = 0u32;
            if hr >= 0 {
                for g in [&AUDIO_SINK, &AVRCP_TARGET, &AVRCP_CONTROLLER] {
                    let rc = BluetoothSetServiceState(radio, &mut info, g, 1);
                    if rc != 0 && svc_err == 0 {
                        svc_err = rc;
                    }
                }
            }
            let mut detail = if hr >= 0 {
                if svc_err == 0 {
                    String::from("terpasang, layanan audio aktif")
                } else {
                    format!("terpasang (kode layanan 0x{:X})", svc_err)
                }
            } else {
                format!("gagal dipasangkan (0x{:08X})", hr as u32)
            };
            if removed > 0 {
                detail = format!("{} perangkat lama dihapus, {}", removed, detail);
            }
            found.push(Found { name, detail });
        }
        BluetoothFindRadioClose(find);
        CloseHandle(radio);
        Ok(found)
    }
}
