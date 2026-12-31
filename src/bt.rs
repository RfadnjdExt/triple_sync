use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::GUID;
use windows::Devices::Bluetooth::BluetoothDevice;
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationPairing, DevicePairingKinds,
    DevicePairingRequestedEventArgs, DevicePairingResultStatus,
};
use windows::Foundation::TypedEventHandler;
use windows_future::{AsyncStatus, IAsyncOperation};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice,
    BluetoothFindFirstRadio, BluetoothFindNextDevice, BluetoothFindRadioClose, BluetoothRemoveDevice,
    BluetoothSetServiceState, BLUETOOTH_DEVICE_INFO, BLUETOOTH_SERVICE_DISABLE,
    BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS, BLUETOOTH_SERVICE_ENABLE,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};

const AUDIO_SINK: GUID = GUID::from_u128(0x0000_110b_0000_1000_8000_0080_5f9b_34fb);
const AVRCP_TARGET: GUID = GUID::from_u128(0x0000_110c_0000_1000_8000_0080_5f9b_34fb);
const AVRCP_CONTROLLER: GUID = GUID::from_u128(0x0000_110e_0000_1000_8000_0080_5f9b_34fb);

pub const ALWAYS_CONNECT: &str = "ca-6928v1.6";

pub struct Found {
    pub name: String,
    pub detail: String,
    pub ok: bool,
}

const ALREADY_ENABLED: u32 = 0x8007_0057;
const ALREADY_ENABLED_WIN32: u32 = 0x57;

unsafe fn enable_audio(radio: HANDLE, info: &BLUETOOTH_DEVICE_INFO) -> u32 {
    let set = |g: &GUID| unsafe { BluetoothSetServiceState(Some(radio), info, g, BLUETOOTH_SERVICE_ENABLE) };
    let a2dp = set(&AUDIO_SINK);
    let _ = set(&AVRCP_TARGET);
    let _ = set(&AVRCP_CONTROLLER);
    if a2dp == ALREADY_ENABLED || a2dp == ALREADY_ENABLED_WIN32 {
        0
    } else {
        a2dp
    }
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

fn new_info() -> BLUETOOTH_DEVICE_INFO {
    let mut info = BLUETOOTH_DEVICE_INFO::default();
    info.dwSize = size_of::<BLUETOOTH_DEVICE_INFO>() as u32;
    info
}

fn name_of(info: &BLUETOOTH_DEVICE_INFO) -> String {
    let mut n = 0usize;
    while n < info.szName.len() && info.szName[n] != 0 {
        n += 1;
    }
    String::from_utf16_lossy(&info.szName[..n]).trim().to_string()
}

unsafe fn cleanup_with_radio(radio: HANDLE, keyword: &str, stop: &AtomicBool) -> usize {
    unsafe {
        let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: true.into(),
            fReturnRemembered: true.into(),
            fReturnUnknown: false.into(),
            fReturnConnected: true.into(),
            fIssueInquiry: false.into(),
            cTimeoutMultiplier: 0,
            hRadio: radio,
        };
        let mut info = new_info();
        let Ok(h) = BluetoothFindFirstDevice(&search, &mut info) else {
            return 0;
        };
        let mut removed = 0usize;
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let low = lower(&name_of(&info));
            let ripe = !info.fConnected.as_bool();
            if ripe
                && (info.fRemembered.as_bool() || info.fAuthenticated.as_bool())
                && matches(&low, keyword)
            {
                if BluetoothRemoveDevice(&info.Address) == 0 {
                    removed += 1;
                }
            }
            info = new_info();
            if BluetoothFindNextDevice(h, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(h);
        removed
    }
}

fn radio() -> Option<(HANDLE, windows::Win32::Devices::Bluetooth::HBLUETOOTH_RADIO_FIND)> {
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut handle = HANDLE::default();
    let find = unsafe { BluetoothFindFirstRadio(&params, &mut handle) }.ok()?;
    Some((handle, find))
}

pub fn cleanup_stale(keywords: &[String], stop: &AtomicBool) -> usize {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return 0;
    }
    let Some((radio, find)) = radio() else {
        return 0;
    };
    let mut removed = 0usize;
    for k in &kw {
        removed += unsafe { cleanup_with_radio(radio, k, stop) };
    }
    unsafe {
        let _ = BluetoothFindRadioClose(find);
        let _ = CloseHandle(radio);
    }
    removed
}

pub fn ensure_audio(keywords: &[String]) -> Vec<Found> {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return Vec::new();
    }
    let Some((radio, find)) = radio() else {
        return Vec::new();
    };
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnUnknown: false.into(),
        fReturnConnected: true.into(),
        fIssueInquiry: false.into(),
        cTimeoutMultiplier: 0,
        hRadio: radio,
    };
    let mut info = new_info();
    let mut found = Vec::new();
    if let Ok(h) = unsafe { BluetoothFindFirstDevice(&search, &mut info) } {
        loop {
            let name = name_of(&info);
            let low = lower(&name);
            if info.fConnected.as_bool()
                && (info.fAuthenticated.as_bool() || info.fRemembered.as_bool())
                && kw.iter().any(|k| matches(&low, k))
            {
                let svc_err = unsafe { enable_audio(radio, &info) };
                let detail = if svc_err == 0 {
                    String::from("sudah tersambung, layanan audio aktif")
                } else {
                    format!("tersambung tetapi layanan audio gagal diaktifkan (kode 0x{:X})", svc_err)
                };
                found.push(Found { name, detail, ok: svc_err == 0 });
            }
            info = new_info();
            if unsafe { BluetoothFindNextDevice(h, &mut info) }.is_err() {
                break;
            }
        }
        let _ = unsafe { BluetoothFindDeviceClose(h) };
    }
    unsafe {
        let _ = BluetoothFindRadioClose(find);
        let _ = CloseHandle(radio);
    }
    found
}

pub fn reconnect(keyword: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let Some((radio, find)) = radio() else {
        return found;
    };
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: true.into(),
        fReturnRemembered: true.into(),
        fReturnUnknown: false.into(),
        fReturnConnected: true.into(),
        fIssueInquiry: false.into(),
        cTimeoutMultiplier: 0,
        hRadio: radio,
    };
    let mut info = new_info();
    if let Ok(h) = unsafe { BluetoothFindFirstDevice(&search, &mut info) } {
        loop {
            let name = name_of(&info);
            if !info.fConnected.as_bool() && matches(&lower(&name), keyword) {
                unsafe {
                    let _ = BluetoothSetServiceState(Some(radio), &info, &AUDIO_SINK, BLUETOOTH_SERVICE_DISABLE);
                }
                thread::sleep(Duration::from_secs(1));
                let rc = unsafe { enable_audio(radio, &info) };
                let detail = if rc == 0 {
                    String::from("mencoba menyambung ulang")
                } else {
                    format!("gagal menyambung ulang (kode 0x{:X})", rc)
                };
                found.push(Found { name, detail, ok: rc == 0 });
            }
            info = new_info();
            if unsafe { BluetoothFindNextDevice(h, &mut info) }.is_err() {
                break;
            }
        }
        let _ = unsafe { BluetoothFindDeviceClose(h) };
    }
    unsafe {
        let _ = BluetoothFindRadioClose(find);
        let _ = CloseHandle(radio);
    }
    found
}

fn pair_address(address: u64, stop: &AtomicBool) -> (String, bool) {
    let device = BluetoothDevice::FromBluetoothAddressAsync(address)
        .map_err(|e| e.to_string())
        .and_then(|op| wait(&op, stop));
    match device.and_then(|d| d.DeviceInformation().and_then(|i| i.Pairing()).map_err(|e| e.to_string())) {
        Ok(p) => {
            if p.IsPaired().unwrap_or(false) {
                (String::from("sudah dipasangkan"), true)
            } else {
                pair_one(&p, stop)
            }
        }
        Err(e) => (format!("pairing gagal: {}", e), false),
    }
}

pub fn scan_and_pair(keywords: &[String], stop: &AtomicBool) -> Result<Vec<Found>, String> {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return Ok(Vec::new());
    }
    let Some((radio, find)) = radio() else {
        return Err(String::from("radio Bluetooth tidak tersedia"));
    };
    let search = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: false.into(),
        fReturnRemembered: false.into(),
        fReturnUnknown: true.into(),
        fReturnConnected: false.into(),
        fIssueInquiry: true.into(),
        cTimeoutMultiplier: 8,
        hRadio: radio,
    };
    let mut info = new_info();
    let mut matches_new: Vec<(String, String, BLUETOOTH_DEVICE_INFO)> = Vec::new();
    if let Ok(h) = unsafe { BluetoothFindFirstDevice(&search, &mut info) } {
        loop {
            let name = name_of(&info);
            let low = lower(&name);
            if let Some(k) = kw.iter().find(|k| matches(&low, k)) {
                matches_new.push((name, k.clone(), info));
            }
            info = new_info();
            if unsafe { BluetoothFindNextDevice(h, &mut info) }.is_err() {
                break;
            }
        }
        let _ = unsafe { BluetoothFindDeviceClose(h) };
    }
    let mut found = Vec::new();
    let never = AtomicBool::new(false);
    for (name, k, info) in matches_new {
        let removed = unsafe { cleanup_with_radio(radio, &k, &never) };
        let (mut detail, paired) = pair_address(unsafe { info.Address.Anonymous.ullLong }, stop);
        let svc_err = if paired { unsafe { enable_audio(radio, &info) } } else { 0 };
        if paired && svc_err != 0 {
            detail = format!("{} (kode layanan 0x{:X})", detail, svc_err);
        }
        if removed > 0 {
            detail = format!("{} perangkat lama dihapus, {}", removed, detail);
        }
        found.push(Found { name, detail, ok: paired && svc_err == 0 });
    }
    unsafe {
        let _ = BluetoothFindRadioClose(find);
        let _ = CloseHandle(radio);
    }
    Ok(found)
}

fn wait<T: windows::core::RuntimeType + 'static>(op: &IAsyncOperation<T>, stop: &AtomicBool) -> Result<T, String> {
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut done = false;
    while Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        match op.Status() {
            Ok(s)
                if s == AsyncStatus::Completed
                    || s == AsyncStatus::Error
                    || s == AsyncStatus::Canceled =>
            {
                done = true;
                break;
            }
            _ => {}
        }
        thread::sleep(Duration::from_millis(200));
    }
    if !done {
        return Err(if stop.load(Ordering::Relaxed) {
            String::from("dibatalkan")
        } else {
            String::from("waktu habis menunggu jawaban perangkat")
        });
    }
    op.GetResults().map_err(|e| e.to_string())
}

fn pair_one(p: &DeviceInformationPairing, stop: &AtomicBool) -> (String, bool) {
    let Ok(custom) = p.Custom() else {
        return (String::from("pairing Windows tidak didukung"), false);
    };
    let handler = TypedEventHandler::new(
        |_s: windows::core::Ref<DeviceInformationCustomPairing>,
         args: windows::core::Ref<DevicePairingRequestedEventArgs>| {
            if let Some(a) = args.as_ref() {
                let _ = a.Accept();
            }
            Ok(())
        },
    );
    let token = custom.PairingRequested(&handler).ok();
    let outcome: Result<_, String> = match custom.PairAsync(DevicePairingKinds::ConfirmOnly) {
        Ok(op) => wait(&op, stop),
        Err(e) => Err(e.to_string()),
    };
    if let Some(t) = token {
        let _ = custom.RemovePairingRequested(t);
    }
    match outcome {
        Ok(r) => {
            let st = r.Status().unwrap_or(DevicePairingResultStatus::Failed);
            if st == DevicePairingResultStatus::Paired {
                (String::from("berhasil dipasangkan lewat Windows"), true)
            } else {
                (format!("pairing gagal (status {})", st.0), false)
            }
        }
        Err(e) => (format!("pairing gagal: {}", e), false),
    }
}

pub fn pair_unpaired(keywords: &[String], stop: &AtomicBool) -> Vec<Found> {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    let mut out = Vec::new();
    if kw.is_empty() {
        return out;
    }
    let Ok(sel) = BluetoothDevice::GetDeviceSelectorFromPairingState(false) else {
        return out;
    };
    let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&sel) else {
        return out;
    };
    let Ok(list) = wait(&op, stop) else {
        return out;
    };
    let count = list.Size().unwrap_or(0);
    for i in 0..count {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(d) = list.GetAt(i) else { continue };
        let name = d.Name().map(|h| h.to_string()).unwrap_or_default();
        let low = lower(&name);
        if !kw.iter().any(|k| matches(&low, k)) {
            continue;
        }
        let Ok(p) = d.Pairing() else { continue };
        if p.IsPaired().unwrap_or(true) {
            continue;
        }
        if !p.CanPair().unwrap_or(false) {
            continue;
        }
        let (detail, ok) = pair_one(&p, stop);
        out.push(Found { name, detail, ok });
    }
    out
}
