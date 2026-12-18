use crate::window::SharedState;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Runtime};
use windows::core::{w, HSTRING};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, INTERNET_DEFAULT_HTTPS_PORT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const FALLBACK_RELEASES_URL: &str =
    "https://github.com/erickedrm/Dynamic-Island/releases/latest";
const TRUSTED_RELEASE_PREFIX: &str = "https://github.com/erickedrm/Dynamic-Island/releases/";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
}

fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

/// Returns true only when `latest_tag` is strictly newer than `current`.
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    match (parse_semver(current), parse_semver(latest_tag)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Accepts only HTTPS URLs pointing directly to this repository's GitHub Releases.
pub fn is_trusted_release_url(url: &str) -> bool {
    url.starts_with(TRUSTED_RELEASE_PREFIX)
}

struct WinHttpGuard(*mut c_void);

impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn fetch_latest_release() -> Option<UpdateInfo> {
    unsafe {
        let session = WinHttpOpen(
            w!("Dynamic-Island-Windows"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        );
        if session.is_null() {
            return None;
        }
        let _s_guard = WinHttpGuard(session);

        let connect = WinHttpConnect(
            session,
            w!("api.github.com"),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        );
        if connect.is_null() {
            return None;
        }
        let _c_guard = WinHttpGuard(connect);

        let request = WinHttpOpenRequest(
            connect,
            w!("GET"),
            w!("/repos/erickedrm/Dynamic-Island/releases/latest"),
            None,
            None,
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            return None;
        }
        let _r_guard = WinHttpGuard(request);

        let headers = "Accept: application/vnd.github+json\r\n";
        let wide_headers: Vec<u16> = headers.encode_utf16().collect();
        if WinHttpSendRequest(request, Some(&wide_headers), None, 0, 0, 0).is_err() {
            return None;
        }
        if WinHttpReceiveResponse(request, std::ptr::null_mut()).is_err() {
            return None;
        }

        let mut body = Vec::with_capacity(4096);
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(MAX_RESPONSE_BYTES.saturating_sub(body.len()));
            if to_read == 0 {
                break;
            }
            let mut chunk = vec![0u8; to_read];
            let mut read = 0u32;
            if WinHttpReadData(
                request,
                chunk.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }

        let parsed: GitHubRelease = serde_json::from_slice(&body).ok()?;
        let url = if is_trusted_release_url(&parsed.html_url) {
            parsed.html_url
        } else {
            FALLBACK_RELEASES_URL.to_string()
        };

        Some(UpdateInfo {
            version: parsed.tag_name,
            url,
        })
    }
}

pub fn open_release_page(url: &str) {
    let safe_url = if is_trusted_release_url(url) {
        url
    } else {
        FALLBACK_RELEASES_URL
    };
    let hurl = HSTRING::from(safe_url);
    unsafe {
        ShellExecuteW(None, w!("open"), &hurl, None, None, SW_SHOWNORMAL);
    }
}

pub fn check_for_updates<R: Runtime>(
    app: AppHandle,
    state: Arc<SharedState>,
    menu_item: Option<MenuItem<R>>,
    notify_if_up_to_date: bool,
) {
    std::thread::Builder::new()
        .name("update-checker".to_string())
        .spawn(move || {
            let Some(info) = fetch_latest_release() else {
                if notify_if_up_to_date {
                    let _ = app.emit("update://uptodate", CURRENT_VERSION);
                }
                return;
            };

            if is_newer_version(CURRENT_VERSION, &info.version) {
                {
                    let mut guard = state
                        .latest_update
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    *guard = Some(info.clone());
                }
                if let Some(item) = menu_item {
                    let _ = item.set_text(format!("Descargar actualización ({})", info.version));
                }
                let _ = app.emit("update://available", &info);
            } else if notify_if_up_to_date {
                let _ = app.emit("update://uptodate", CURRENT_VERSION);
            }
        })
        .ok();
}

/// Checks once 15s after launch and exits cleanly (0% ongoing CPU).
pub fn spawn_startup_update_check(
    app: AppHandle,
    state: Arc<SharedState>,
    menu_item: MenuItem<tauri::Wry>,
) {
    std::thread::Builder::new()
        .name("startup-update-check".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(15));
            check_for_updates(app, state, Some(menu_item), false);
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_cleanly() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.9.9", "v1.0.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.1.0", "not-a-version"));
    }

    #[test]
    fn validates_trusted_github_release_urls_only() {
        assert!(is_trusted_release_url(
            "https://github.com/erickedrm/Dynamic-Island/releases/tag/v0.2.0"
        ));
        assert!(is_trusted_release_url(
            "https://github.com/erickedrm/Dynamic-Island/releases/latest"
        ));
        assert!(!is_trusted_release_url(
            "https://evil.example.com/setup.exe"
        ));
        assert!(!is_trusted_release_url(
            "http://github.com/erickedrm/Dynamic-Island/releases/latest"
        ));
    }
}
