use crate::window::SharedState;
use serde::Serialize;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    REG_QWORD, REG_VALUE_TYPE,
};

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyState {
    pub mic_active: bool,
    pub cam_active: bool,
    pub mic_app: String,
    pub cam_app: String,
    pub mic_muted: bool,
    pub has_mic: bool,
}

pub fn is_capability_active(start: u64, stop: u64) -> bool {
    start > 0 && stop == 0
}

pub fn normalize_capability_app(subkey: &str) -> String {
    let lower = subkey.to_ascii_lowercase();
    if lower.contains("chrome") {
        "Chrome".to_string()
    } else if lower.contains("msedge") {
        "Edge".to_string()
    } else if lower.contains("firefox") {
        "Firefox".to_string()
    } else if lower.contains("teams") {
        "Teams".to_string()
    } else if lower.contains("zoom") {
        "Zoom".to_string()
    } else if lower.contains("discord") {
        "Discord".to_string()
    } else if lower.contains("obs") {
        "OBS".to_string()
    } else if lower.contains('#') {
        subkey
            .split('#')
            .next_back()
            .unwrap_or(subkey)
            .trim_end_matches(".exe")
            .to_string()
    } else {
        subkey
            .split('_')
            .next()
            .unwrap_or(subkey)
            .split('.')
            .next_back()
            .unwrap_or("App")
            .to_string()
    }
}

fn read_reg_qword(hkey: HKEY, name: PCWSTR) -> Option<u64> {
    let mut val_type = REG_VALUE_TYPE(0);
    let mut buf = [0u8; 8];
    let mut len = 8u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
    };
    if status == ERROR_SUCCESS && val_type == REG_QWORD && len == 8 {
        Some(u64::from_le_bytes(buf))
    } else {
        None
    }
}

fn check_subkeys_for_active(parent_path: &str) -> Option<String> {
    let wide_path: Vec<u16> = parent_path
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hparent = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_path.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hparent,
        )
    } != ERROR_SUCCESS
    {
        return None;
    }

    let mut idx = 0u32;
    let mut found = None;
    let mut name_buf = [0u16; 260];

    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hparent,
                idx,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            )
        };
        idx += 1;
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != ERROR_SUCCESS {
            continue;
        }

        let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        if sub_name.eq_ignore_ascii_case("NonPackaged") {
            continue;
        }

        let mut hsub = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                hparent,
                PCWSTR(name_buf.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hsub,
            )
        } == ERROR_SUCCESS
        {
            let start = read_reg_qword(hsub, w!("LastUsedTimeStart")).unwrap_or(0);
            let stop = read_reg_qword(hsub, w!("LastUsedTimeStop")).unwrap_or(0);
            unsafe {
                let _ = RegCloseKey(hsub);
            }
            if is_capability_active(start, stop) {
                found = Some(normalize_capability_app(&sub_name));
                break;
            }
        }
    }

    unsafe {
        let _ = RegCloseKey(hparent);
    }
    found
}

fn detect_capability_in_use(capability: &str) -> (bool, String) {
    let base = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{capability}"
    );
    let non_packaged = format!("{base}\\NonPackaged");
    if let Some(app) =
        check_subkeys_for_active(&non_packaged).or_else(|| check_subkeys_for_active(&base))
    {
        (true, app)
    } else {
        (false, String::new())
    }
}

fn with_capture_endpoint<T, F: FnOnce(&IAudioEndpointVolume) -> T>(f: F) -> Option<T> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        let res = (|| {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eCapture, eCommunications)
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eConsole))
                .ok()?;
            let vol: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            Some(f(&vol))
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

fn read_mic_mute() -> (bool, bool) {
    with_capture_endpoint(|vol| {
        let muted = unsafe { vol.GetMute() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        (true, muted)
    })
    .unwrap_or((false, false))
}

fn read_mic_mute_with(enumerator: Option<&IMMDeviceEnumerator>) -> (bool, bool) {
    let Some(en) = enumerator else {
        return (false, false);
    };
    unsafe {
        let Ok(device) = en
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| en.GetDefaultAudioEndpoint(eCapture, eConsole))
        else {
            return (false, false);
        };
        let Ok(vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return (false, false);
        };
        let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        (true, muted)
    }
}

fn read_privacy_state_with(enumerator: Option<&IMMDeviceEnumerator>) -> PrivacyState {
    let (mic_active, mic_app) = detect_capability_in_use("microphone");
    let (cam_active, cam_app) = detect_capability_in_use("webcam");
    let (has_mic, mic_muted) = read_mic_mute_with(enumerator);

    PrivacyState {
        mic_active,
        cam_active,
        mic_app,
        cam_app,
        mic_muted,
        has_mic,
    }
}

fn read_privacy_state() -> PrivacyState {
    let (mic_active, mic_app) = detect_capability_in_use("microphone");
    let (cam_active, cam_app) = detect_capability_in_use("webcam");
    let (has_mic, mic_muted) = read_mic_mute();

    PrivacyState {
        mic_active,
        cam_active,
        mic_app,
        cam_app,
        mic_muted,
        has_mic,
    }
}

pub fn toggle_mic_mute(app: &AppHandle, state: &SharedState) -> PrivacyState {
    let _ = with_capture_endpoint(|vol| unsafe {
        let cur = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let _ = vol.SetMute(!cur, ptr::null());
    });

    let next = read_privacy_state();
    {
        let mut guard = state.privacy.lock().unwrap_or_else(|e| e.into_inner());
        *guard = next.clone();
    }
    let _ = app.emit("privacy://update", &next);
    next
}

/// Polls mic/cam ConsentStore + endpoint mute every 2.5s; skips when hidden (games/manual).
pub fn spawn_privacy_monitor(app: AppHandle, state: Arc<SharedState>) {
    let initial = read_privacy_state();
    {
        let mut guard = state.privacy.lock().unwrap_or_else(|e| e.into_inner());
        *guard = initial.clone();
    }
    let _ = app.emit("privacy://update", &initial);

    std::thread::Builder::new()
        .name("privacy-monitor".to_string())
        .spawn(move || {
            struct ComGuard(bool);
            impl Drop for ComGuard {
                fn drop(&mut self) {
                    if self.0 {
                        unsafe { CoUninitialize() };
                    }
                }
            }
            let _com_guard =
                ComGuard(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
            let mut enumerator: Option<IMMDeviceEnumerator> =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok();

            let mut prev = initial;
            loop {
                std::thread::sleep(Duration::from_millis(2500));
                if state.hidden.load(Ordering::Relaxed)
                    || state.user_hidden.load(Ordering::Relaxed)
                    || state.game_mode.load(Ordering::Relaxed)
                {
                    continue;
                }
                if enumerator.is_none() {
                    enumerator =
                        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok();
                }
                let next = read_privacy_state_with(enumerator.as_ref());
                if next != prev {
                    {
                        let mut guard = state.privacy.lock().unwrap_or_else(|e| e.into_inner());
                        *guard = next.clone();
                    }
                    let _ = app.emit("privacy://update", &next);
                    prev = next;
                }
            }
        })
        .expect("failed to spawn privacy monitor thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_active_only_when_started_and_not_stopped() {
        assert!(is_capability_active(133_000_000, 0));
        assert!(!is_capability_active(133_000_000, 133_000_500));
        assert!(!is_capability_active(0, 0));
    }

    #[test]
    fn normalizes_non_packaged_and_uwp_names() {
        assert_eq!(
            normalize_capability_app("C:#Program Files#Google#Chrome#Application#chrome.exe"),
            "Chrome"
        );
        assert_eq!(
            normalize_capability_app("C:#Users#Erick#AppData#Local#Discord#app#Discord.exe"),
            "Discord"
        );
        assert_eq!(normalize_capability_app("MSTeams_8wekyb3d8bbwe"), "Teams");
    }
}
