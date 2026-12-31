use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows::Devices::Bluetooth::BluetoothDevice;
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationPairing, DevicePairingKinds,
    DevicePairingRequestedEventArgs, DevicePairingResultStatus,
};
use windows::Foundation::TypedEventHandler;
use windows_future::{AsyncStatus, IAsyncOperation};
use windows::Win32::Devices::Bluetooth::{
    BluetoothAuthenticateDeviceEx, BluetoothFindDeviceClose, BluetoothFindFirstDevice,
    BluetoothFindFirstRadio, BluetoothFindNextDevice, BluetoothFindRadioClose, BluetoothRemoveDevice,
    BluetoothSetServiceState, AUTHENTICATION_REQUIREMENTS, BLUETOOTH_DEVICE_INFO,
    BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS, BLUETOOTH_SERVICE_ENABLE,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};

const AUDIO_SINK: GUID = GUID::from_u128(0x0000_110b_0000_1000_8000_0080_5f9b_34fb);
const AVRCP_TARGET: GUID = GUID::from_u128(0x0000_110c_0000_1000_8000_0080_5f9b_34fb);
const AVRCP_CONTROLLER: GUID = GUID::from_u128(0x0000_110e_0000_1000_8000_0080_5f9b_34fb);

pub struct Found {
    pub name: String,
    pub detail: String,
    pub ok: bool,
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
    unsafe { cleanup_impl(radio, keyword, stop, false) }
}

unsafe fn cleanup_impl(radio: HANDLE, keyword: &str, stop: &AtomicBool, force: bool) -> usize {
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
            let ripe = force || !info.fConnected.as_bool();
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

fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

fn audio_node(address: u64) -> bool {
    let key = to_wide(&format!(
        "SYSTEM\\CurrentControlSet\\Enum\\BTHENUM\\Dev_{:012X}",
        address
    ));
    unsafe {
        let mut h = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            None,
            KEY_READ,
            &mut h,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let mut found = false;
        let mut i = 0u32;
        loop {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            if RegEnumKeyExW(h, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
                != ERROR_SUCCESS
            {
                break;
            }
            let name = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            if name.contains("_c00000000") {
                found = true;
                break;
            }
            i += 1;
        }
        let _ = RegCloseKey(h);
        found
    }
}

pub fn broken_records(keywords: &[String]) -> Vec<String> {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    let mut out = Vec::new();
    if kw.is_empty() {
        return out;
    }
    let Some((radio, find)) = radio() else {
        return out;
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
            let low = lower(&name);
            if (info.fRemembered.as_bool() || info.fAuthenticated.as_bool())
                && kw.iter().any(|k| matches(&low, k))
            {
                let address = unsafe { info.Address.Anonymous.ullLong };
                if !audio_node(address) {
                    out.push(name);
                }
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
    out
}

pub fn forget(keywords: &[String]) -> usize {
    let kw: Vec<String> = keywords.iter().map(|k| lower(k)).filter(|k| !k.is_empty()).collect();
    if kw.is_empty() {
        return 0;
    }
    let Some((radio, find)) = radio() else {
        return 0;
    };
    let never = AtomicBool::new(false);
    let mut removed = 0usize;
    for k in &kw {
        removed += unsafe { cleanup_impl(radio, k, &never, true) };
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
                let mut svc_err = 0u32;
                for g in [&AUDIO_SINK, &AVRCP_TARGET, &AVRCP_CONTROLLER] {
                    let rc = unsafe { BluetoothSetServiceState(Some(radio), &info, g, BLUETOOTH_SERVICE_ENABLE) };
                    if rc != 0 && svc_err == 0 {
                        svc_err = rc;
                    }
                }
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

pub fn scan_and_pair(keywords: &[String]) -> Result<Vec<Found>, String> {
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
    for (name, k, mut info) in matches_new {
        let removed = unsafe { cleanup_with_radio(radio, &k, &never) };
        let hr = unsafe {
            BluetoothAuthenticateDeviceEx(None, Some(radio), &mut info, None, AUTHENTICATION_REQUIREMENTS(0)) as i32
        };
        let mut svc_err = 0u32;
        if hr >= 0 {
            for g in [&AUDIO_SINK, &AVRCP_TARGET, &AVRCP_CONTROLLER] {
                let rc = unsafe { BluetoothSetServiceState(Some(radio), &info, g, BLUETOOTH_SERVICE_ENABLE) };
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
        found.push(Found { name, detail, ok: hr >= 0 && svc_err == 0 });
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
    let Ok(sel) = BluetoothDevice::GetDeviceSelector() else {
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
