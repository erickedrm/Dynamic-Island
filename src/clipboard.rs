use crate::window::SharedState;
use serde::Serialize;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use windows::core::w;
use windows::Win32::Foundation::{
    GlobalFree, FALSE, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, TRUE, WPARAM,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
    TranslateMessage, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
};

const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const MAX_CLIP_ITEMS: usize = 6;
const MAX_STORED_CHARS: usize = 4096;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClipItem {
    pub id: u64,
    pub text: String,
    pub preview: String,
    pub time: String,
}

static MONITOR_CTX: OnceLock<(AppHandle, Arc<SharedState>)> = OnceLock::new();

fn current_hh_mm() -> String {
    let st = unsafe { GetLocalTime() };
    format!("{:02}:{:02}", st.wHour, st.wMinute)
}

fn make_preview(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let truncated: String = chars.by_ref().take(72).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

/// Inserts a new text entry at the top of clipboard history (deduped, capped at max_items).
pub fn push_clip_history(
    list: &mut Vec<ClipItem>,
    raw_text: String,
    max_items: usize,
    next_id: &mut u64,
    time: String,
) -> bool {
    if raw_text.trim().is_empty() {
        return false;
    }
    let stored: String = raw_text.chars().take(MAX_STORED_CHARS).collect();
    if let Some(pos) = list.iter().position(|item| item.text == stored) {
        if pos == 0 {
            return false;
        }
        let mut existing = list.remove(pos);
        existing.time = time;
        list.insert(0, existing);
        return true;
    }

    *next_id = next_id.wrapping_add(1).max(1);
    let item = ClipItem {
        id: *next_id,
        preview: make_preview(&stored),
        text: stored,
        time,
    };
    list.insert(0, item);
    list.truncate(max_items);
    true
}

fn open_clipboard_with_retry(hwnd: Option<HWND>) -> bool {
    for _ in 0..4 {
        if unsafe { OpenClipboard(hwnd) }.is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

fn is_sensitive_clipboard() -> bool {
    unsafe {
        let fmt_exclude =
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if fmt_exclude != 0 && IsClipboardFormatAvailable(fmt_exclude).is_ok() {
            return true;
        }
        let fmt_history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if fmt_history != 0 && IsClipboardFormatAvailable(fmt_history).is_ok() {
            if let Ok(h) = GetClipboardData(fmt_history) {
                let hmem = HGLOBAL(h.0);
                if GlobalSize(hmem) >= std::mem::size_of::<u32>() {
                    let ptr = GlobalLock(hmem) as *const u32;
                    if !ptr.is_null() {
                        let allowed = *ptr != 0;
                        let _ = GlobalUnlock(hmem);
                        if !allowed {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_err() {
        return None;
    }
    if !open_clipboard_with_retry(Some(hwnd)) {
        return None;
    }

    let result = unsafe {
        if is_sensitive_clipboard() {
            None
        } else if let Ok(handle) = GetClipboardData(CF_UNICODETEXT) {
            let hmem = HGLOBAL(handle.0);
            let max_u16 = (GlobalSize(hmem) / std::mem::size_of::<u16>()).min(MAX_STORED_CHARS * 2);
            let ptr = GlobalLock(hmem) as *const u16;
            let text = if ptr.is_null() || max_u16 == 0 {
                None
            } else {
                let mut len = 0usize;
                while len < max_u16 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                Some(String::from_utf16_lossy(slice))
            };
            let _ = GlobalUnlock(hmem);
            text
        } else {
            None
        }
    };

    unsafe {
        let _ = CloseClipboard();
    }
    result
}

fn write_clipboard_text(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    if !open_clipboard_with_retry(None) {
        return Err("No se pudo abrir el portapapeles".to_string());
    }

    unsafe {
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, byte_len) else {
            let _ = CloseClipboard();
            return Err("GlobalAlloc fallo".to_string());
        };
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("GlobalLock fallo".to_string());
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        let _ = GlobalUnlock(hmem);

        if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0))).is_err() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("SetClipboardData fallo".to_string());
        }
        let _ = CloseClipboard();
    }
    Ok(())
}

/// Copies a file list (CF_HDROP) to the Windows clipboard for instant Ctrl+V paste anywhere.
pub fn copy_files_to_clipboard(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("Sin archivos".to_string());
    }
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        let s = p.to_string_lossy();
        wide_list.extend(s.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0);

    let header_bytes = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_bytes + wide_list.len() * std::mem::size_of::<u16>();

    if !open_clipboard_with_retry(None) {
        return Err("No se pudo abrir el portapapeles".to_string());
    }

    unsafe {
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) else {
            let _ = CloseClipboard();
            return Err("GlobalAlloc fallo".to_string());
        };
        let raw_ptr = GlobalLock(hmem) as *mut u8;
        if raw_ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("GlobalLock fallo".to_string());
        }

        let df = DROPFILES {
            pFiles: header_bytes as u32,
            pt: POINT::default(),
            fNC: FALSE,
            fWide: TRUE,
        };
        ptr::copy_nonoverlapping(&df as *const DROPFILES as *const u8, raw_ptr, header_bytes);
        ptr::copy_nonoverlapping(
            wide_list.as_ptr() as *const u8,
            raw_ptr.add(header_bytes),
            wide_list.len() * std::mem::size_of::<u16>(),
        );
        let _ = GlobalUnlock(hmem);

        if SetClipboardData(CF_HDROP, Some(HANDLE(hmem.0))).is_err() {
            let _ = GlobalFree(Some(hmem));
            let _ = CloseClipboard();
            return Err("SetClipboardData CF_HDROP fallo".to_string());
        }
        let _ = CloseClipboard();
    }
    Ok(())
}

unsafe extern "system" fn clip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        if let Some((app, state)) = MONITOR_CTX.get() {
            if state.clip_ignore_next.swap(false, Ordering::Relaxed) {
                return LRESULT(0);
            }
            if let Some(text) = read_clipboard_text(hwnd) {
                let updated = {
                    let mut guard = state.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                    let mut seq = state.clip_seq.lock().unwrap_or_else(|e| e.into_inner());
                    push_clip_history(&mut guard, text, MAX_CLIP_ITEMS, &mut seq, current_hh_mm())
                };
                if updated {
                    let snapshot = state
                        .clipboard
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    let _ = app.emit("clipboard://update", &snapshot);
                }
            }
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Spawns an event-driven hidden message window listening to WM_CLIPBOARDUPDATE (0% idle CPU).
pub fn spawn_clipboard_monitor(app: AppHandle, state: Arc<SharedState>) {
    let _ = MONITOR_CTX.set((app, state));

    std::thread::Builder::new()
        .name("clipboard-monitor".to_string())
        .spawn(move || unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("DynamicIslandClipMon");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(clip_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinst.into()),
                None::<*const c_void>,
            ) else {
                return;
            };

            if AddClipboardFormatListener(hwnd).is_err() {
                return;
            }

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .expect("failed to spawn clipboard monitor thread");
}

pub fn copy_clip_item(app: &AppHandle, state: &SharedState, id: u64) -> Result<(), String> {
    let maybe_text = {
        let guard = state.clipboard.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().find(|i| i.id == id).map(|i| i.text.clone())
    };
    let Some(text) = maybe_text else {
        return Err("Elemento no encontrado".to_string());
    };

    state.clip_ignore_next.store(true, Ordering::Relaxed);
    if let Err(e) = write_clipboard_text(&text) {
        state.clip_ignore_next.store(false, Ordering::Relaxed);
        return Err(e);
    }

    let snapshot = {
        let mut guard = state.clipboard.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|i| i.id == id) {
            let item = guard.remove(pos);
            guard.insert(0, item);
        }
        guard.clone()
    };
    let _ = app.emit("clipboard://update", &snapshot);
    Ok(())
}

pub fn clear_clip_history(app: &AppHandle, state: &SharedState) {
    {
        let mut guard = state.clipboard.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
    }
    let empty: Vec<ClipItem> = Vec::new();
    let _ = app.emit("clipboard://update", &empty);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_whitespace_and_caps_at_six() {
        let mut list = Vec::new();
        let mut seq = 0u64;
        assert!(!push_clip_history(
            &mut list,
            "   \n\t ".into(),
            6,
            &mut seq,
            "12:00".into()
        ));

        for i in 1..=8 {
            assert!(push_clip_history(
                &mut list,
                format!("item {i}"),
                6,
                &mut seq,
                "12:00".into()
            ));
        }
        assert_eq!(list.len(), 6);
        assert_eq!(list[0].text, "item 8");
        assert_eq!(list[5].text, "item 3");
    }

    #[test]
    fn deduplicates_and_moves_to_front() {
        let mut list = Vec::new();
        let mut seq = 0u64;
        push_clip_history(&mut list, "uno".into(), 6, &mut seq, "12:00".into());
        push_clip_history(&mut list, "dos".into(), 6, &mut seq, "12:01".into());
        assert!(!push_clip_history(
            &mut list,
            "dos".into(),
            6,
            &mut seq,
            "12:02".into()
        ));
        assert!(push_clip_history(
            &mut list,
            "uno".into(),
            6,
            &mut seq,
            "12:03".into()
        ));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].text, "uno");
        assert_eq!(list[0].time, "12:03");
    }

    #[test]
    fn preview_collapses_newlines_and_truncates() {
        let mut list = Vec::new();
        let mut seq = 0u64;
        let long = format!("hola\n\n  mundo   {}", "x".repeat(90));
        push_clip_history(&mut list, long, 6, &mut seq, "12:00".into());
        assert!(!list[0].preview.contains('\n'));
        assert!(list[0].preview.ends_with('…'));
    }
}
