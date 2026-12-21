use crate::window::SharedState;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbImage};
use serde::Serialize;
use std::ffi::c_void;
use std::io::Cursor;
use std::path::{Path, PathBuf};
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
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;
const MAX_CLIP_ITEMS: usize = 6;
const MAX_STORED_CHARS: usize = 4096;
const MAX_PNG_BYTES: usize = 32 * 1024 * 1024;
const MAX_DIB_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECODE_DIM: u32 = 8192;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClipItem {
    pub id: u64,
    pub text: String,
    pub preview: String,
    pub time: String,
}

enum ClipboardImage {
    Png(Vec<u8>),
    Dib(Vec<u8>),
}

enum ClipboardPayload {
    Text(String),
    Image(ClipboardImage),
    None,
}

static MONITOR_CTX: OnceLock<(AppHandle, Arc<SharedState>)> = OnceLock::new();

pub(crate) fn current_hh_mm() -> String {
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

unsafe fn read_clipboard_bytes(format: u32, min_len: usize, max_len: usize) -> Option<Vec<u8>> {
    if IsClipboardFormatAvailable(format).is_err() {
        return None;
    }
    let handle = GetClipboardData(format).ok()?;
    let hmem = HGLOBAL(handle.0);
    let size = GlobalSize(hmem);
    if size < min_len || size > max_len {
        return None;
    }
    let ptr = GlobalLock(hmem) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let out = std::slice::from_raw_parts(ptr, size).to_vec();
    let _ = GlobalUnlock(hmem);
    Some(out)
}

fn read_clipboard_payload(hwnd: HWND) -> ClipboardPayload {
    let fmt_png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let has_text = unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) }.is_ok();
    let has_png = fmt_png != 0 && unsafe { IsClipboardFormatAvailable(fmt_png) }.is_ok();
    let has_dib = unsafe { IsClipboardFormatAvailable(CF_DIB) }.is_ok();
    let has_dibv5 = unsafe { IsClipboardFormatAvailable(CF_DIBV5) }.is_ok();

    if !has_text && !has_png && !has_dib && !has_dibv5 {
        return ClipboardPayload::None;
    }
    if !open_clipboard_with_retry(Some(hwnd)) {
        return ClipboardPayload::None;
    }

    let payload = unsafe {
        if is_sensitive_clipboard() {
            ClipboardPayload::None
        } else if has_text {
            let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
                let hmem = HGLOBAL(handle.0);
                let max_u16 =
                    (GlobalSize(hmem) / std::mem::size_of::<u16>()).min(MAX_STORED_CHARS * 2);
                let ptr = GlobalLock(hmem) as *const u16;
                let res = if ptr.is_null() || max_u16 == 0 {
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
                res
            });
            match text {
                Some(t) => ClipboardPayload::Text(t),
                None => ClipboardPayload::None,
            }
        } else if has_png {
            match read_clipboard_bytes(fmt_png, 1, MAX_PNG_BYTES) {
                Some(bytes) => ClipboardPayload::Image(ClipboardImage::Png(bytes)),
                None => ClipboardPayload::None,
            }
        } else if has_dib {
            match read_clipboard_bytes(CF_DIB, 40, MAX_DIB_BYTES) {
                Some(bytes) => ClipboardPayload::Image(ClipboardImage::Dib(bytes)),
                None => ClipboardPayload::None,
            }
        } else if has_dibv5 {
            match read_clipboard_bytes(CF_DIBV5, 40, MAX_DIB_BYTES) {
                Some(bytes) => ClipboardPayload::Image(ClipboardImage::Dib(bytes)),
                None => ClipboardPayload::None,
            }
        } else {
            ClipboardPayload::None
        }
    };

    unsafe {
        let _ = CloseClipboard();
    }
    payload
}

/// Decodes a Windows CF_DIB / CF_DIBV5 buffer into a `DynamicImage`.
pub fn dib_to_dynamic_image(dib: &[u8]) -> Result<DynamicImage, String> {
    if dib.len() < 40 {
        return Err("DIB demasiado corto".to_string());
    }

    let bi_size = u32::from_le_bytes(dib[0..4].try_into().map_err(|_| "biSize inválido")?);
    let bi_bit_count =
        u16::from_le_bytes(dib[14..16].try_into().map_err(|_| "biBitCount inválido")?);
    let bi_compression = u32::from_le_bytes(
        dib[16..20]
            .try_into()
            .map_err(|_| "biCompression inválido")?,
    );
    let bi_clr_used = u32::from_le_bytes(dib[32..36].try_into().map_err(|_| "biClrUsed inválido")?);

    let extra_bytes: u32 = if bi_size == 40 && bi_compression == 3 {
        12
    } else if bi_bit_count > 0 && bi_bit_count <= 8 {
        let entries = if bi_clr_used > 0 {
            bi_clr_used
        } else {
            1u32 << bi_bit_count
        };
        entries.saturating_mul(4)
    } else if bi_size == 40 && bi_clr_used > 0 {
        bi_clr_used.saturating_mul(4)
    } else {
        0
    };

    let dib_len_u32 = u32::try_from(dib.len()).map_err(|_| "DIB demasiado grande")?;
    let bf_size = 14u32
        .checked_add(dib_len_u32)
        .ok_or_else(|| "Tamaño BMP inválido".to_string())?;
    let bf_off_bits = 14u32
        .checked_add(bi_size)
        .and_then(|v| v.checked_add(extra_bytes))
        .ok_or_else(|| "Offset BMP inválido".to_string())?;

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&bf_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&bf_off_bits.to_le_bytes());
    bmp.extend_from_slice(dib);

    let mut reader = ImageReader::with_format(Cursor::new(&bmp), ImageFormat::Bmp);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIM);
    limits.max_image_height = Some(MAX_DECODE_DIM);
    limits.max_alloc = Some(MAX_DIB_BYTES as u64);
    reader.limits(limits);

    let img = reader
        .decode()
        .map_err(|e| format!("No se pudo decodificar DIB: {e}"))?;

    if img.color().has_alpha() {
        let mut rgba = img.to_rgba8();
        if rgba.pixels().all(|p| p[3] == 0) {
            for p in rgba.pixels_mut() {
                p[3] = 255;
            }
        }
        return Ok(DynamicImage::ImageRgba8(rgba));
    }

    Ok(img)
}

/// Encodes a `DynamicImage` as a 24-bpp bottom-up Windows `CF_DIB` buffer (alpha over white).
pub fn image_to_dib_24(img: &DynamicImage) -> Vec<u8> {
    let rgb: RgbImage = if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        let mut out = RgbImage::new(w, h);
        for (dst, src) in out.pixels_mut().zip(rgba.pixels()) {
            let a = src[3] as u16;
            let inv = 255 - a;
            dst[0] = ((src[0] as u16 * a + 255 * inv + 127) / 255) as u8;
            dst[1] = ((src[1] as u16 * a + 255 * inv + 127) / 255) as u8;
            dst[2] = ((src[2] as u16 * a + 255 * inv + 127) / 255) as u8;
        }
        out
    } else {
        img.to_rgb8()
    };

    let (w, h) = rgb.dimensions();
    let stride = (w as usize * 3 + 3) & !3;
    let img_size = stride * h as usize;

    let mut out = Vec::with_capacity(40 + img_size);
    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&(w as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&(h as i32).to_le_bytes()); // biHeight (positive = bottom-up)
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    out.extend_from_slice(&(img_size as u32).to_le_bytes()); // biSizeImage
    out.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    out.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let pad = stride - w as usize * 3;
    for y in (0..h).rev() {
        for x in 0..w {
            let p = rgb.get_pixel(x, y);
            out.push(p[2]); // B
            out.push(p[1]); // G
            out.push(p[0]); // R
        }
        out.resize(out.len() + pad, 0);
    }

    out
}

unsafe fn set_hglobal_bytes(format: u32, data: &[u8]) -> Result<(), String> {
    if data.is_empty() {
        return Err("Datos vacíos".to_string());
    }
    let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, data.len()) else {
        return Err("GlobalAlloc fallo".to_string());
    };
    let dst = GlobalLock(hmem) as *mut u8;
    if dst.is_null() {
        let _ = GlobalFree(Some(hmem));
        return Err("GlobalLock fallo".to_string());
    }
    ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len());
    let _ = GlobalUnlock(hmem);

    if SetClipboardData(format, Some(HANDLE(hmem.0))).is_err() {
        let _ = GlobalFree(Some(hmem));
        return Err("SetClipboardData fallo".to_string());
    }
    Ok(())
}

unsafe fn set_hdrop_on_open_clipboard(paths: &[PathBuf]) -> Result<(), String> {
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

    let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) else {
        return Err("GlobalAlloc fallo".to_string());
    };
    let raw_ptr = GlobalLock(hmem) as *mut u8;
    if raw_ptr.is_null() {
        let _ = GlobalFree(Some(hmem));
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
        return Err("SetClipboardData CF_HDROP fallo".to_string());
    }
    Ok(())
}

fn write_clipboard_text(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_slice = unsafe {
        std::slice::from_raw_parts(
            wide.as_ptr() as *const u8,
            wide.len() * std::mem::size_of::<u16>(),
        )
    };

    if !open_clipboard_with_retry(None) {
        return Err("No se pudo abrir el portapapeles".to_string());
    }

    unsafe {
        let _ = EmptyClipboard();
        let r = set_hglobal_bytes(CF_UNICODETEXT, byte_slice);
        let _ = CloseClipboard();
        r
    }
}

/// Copies an image in PNG, CF_DIB, and CF_HDROP formats in a single clipboard session.
pub fn copy_image_to_clipboard(
    png_bytes: &[u8],
    img: &DynamicImage,
    file_path: &Path,
) -> Result<(), String> {
    let dib = image_to_dib_24(img);
    let fmt_png = unsafe { RegisterClipboardFormatW(w!("PNG")) };

    if !open_clipboard_with_retry(None) {
        return Err("No se pudo abrir el portapapeles".to_string());
    }

    let mut wrote_any = false;
    unsafe {
        let _ = EmptyClipboard();
        if fmt_png != 0 && !png_bytes.is_empty() && set_hglobal_bytes(fmt_png, png_bytes).is_ok() {
            wrote_any = true;
        }
        if set_hglobal_bytes(CF_DIB, &dib).is_ok() {
            wrote_any = true;
        }
        if set_hdrop_on_open_clipboard(&[file_path.to_path_buf()]).is_ok() {
            wrote_any = true;
        }
        let _ = CloseClipboard();
    }

    if wrote_any {
        Ok(())
    } else {
        Err("No se pudo copiar la imagen al portapapeles".to_string())
    }
}

fn decode_png_bytes(bytes: &[u8]) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Formato inválido: {e}"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIM);
    limits.max_image_height = Some(MAX_DECODE_DIM);
    limits.max_alloc = Some(MAX_DIB_BYTES as u64);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| format!("No se pudo decodificar imagen: {e}"))
}

unsafe extern "system" fn clip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        if let Some((app, state)) = MONITOR_CTX.get() {
            if state.clip_ignore_next.swap(false, Ordering::SeqCst) {
                return LRESULT(0);
            }
            match read_clipboard_payload(hwnd) {
                ClipboardPayload::Text(text) => {
                    let updated = {
                        let mut guard = state.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                        let mut seq = state.clip_seq.lock().unwrap_or_else(|e| e.into_inner());
                        push_clip_history(
                            &mut guard,
                            text,
                            MAX_CLIP_ITEMS,
                            &mut seq,
                            current_hh_mm(),
                        )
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
                ClipboardPayload::Image(img_data) => {
                    let app_clone = app.clone();
                    let state_clone = Arc::clone(state);
                    std::thread::Builder::new()
                        .name("clip-image-decode".to_string())
                        .spawn(move || {
                            let decoded = match img_data {
                                ClipboardImage::Png(bytes) => decode_png_bytes(&bytes),
                                ClipboardImage::Dib(bytes) => dib_to_dynamic_image(&bytes),
                            };
                            if let Ok(img) = decoded {
                                let _ =
                                    crate::shelf::add_captured_image(&app_clone, &state_clone, img);
                            }
                        })
                        .ok();
                }
                ClipboardPayload::None => {}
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

    state.clip_ignore_next.store(true, Ordering::SeqCst);
    if let Err(e) = write_clipboard_text(&text) {
        state.clip_ignore_next.store(false, Ordering::SeqCst);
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
    use image::{Rgba, RgbaImage};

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

    #[test]
    fn dib_24bpp_roundtrip_with_image_to_dib_24() {
        let mut rgb = RgbImage::new(3, 2);
        rgb.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        rgb.put_pixel(1, 0, image::Rgb([0, 255, 0]));
        rgb.put_pixel(2, 0, image::Rgb([0, 0, 255]));
        rgb.put_pixel(0, 1, image::Rgb([10, 20, 30]));
        rgb.put_pixel(1, 1, image::Rgb([200, 150, 100]));
        rgb.put_pixel(2, 1, image::Rgb([255, 255, 255]));

        let src = DynamicImage::ImageRgb8(rgb.clone());
        let dib = image_to_dib_24(&src);
        let decoded = dib_to_dynamic_image(&dib)
            .expect("dib should decode")
            .to_rgb8();

        assert_eq!(decoded.dimensions(), (3, 2));
        assert_eq!(decoded.get_pixel(0, 0), rgb.get_pixel(0, 0));
        assert_eq!(decoded.get_pixel(1, 0), rgb.get_pixel(1, 0));
        assert_eq!(decoded.get_pixel(2, 0), rgb.get_pixel(2, 0));
        assert_eq!(decoded.get_pixel(0, 1), rgb.get_pixel(0, 1));
        assert_eq!(decoded.get_pixel(1, 1), rgb.get_pixel(1, 1));
        assert_eq!(decoded.get_pixel(2, 1), rgb.get_pixel(2, 1));
    }

    #[test]
    fn dib_32bpp_all_zero_alpha_becomes_opaque() {
        let w = 2u32;
        let h = 2u32;
        let mut dib = Vec::with_capacity(40 + (w * h * 4) as usize);
        // BITMAPINFOHEADER for 32-bpp BI_RGB
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&(w as i32).to_le_bytes());
        dib.extend_from_slice(&(h as i32).to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib.extend_from_slice(&(w * h * 4).to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        // Bottom-up BGRA pixels with alpha = 0
        for _ in 0..(w * h) {
            dib.extend_from_slice(&[50, 100, 150, 0]);
        }

        let decoded = dib_to_dynamic_image(&dib)
            .expect("32bpp dib should decode")
            .to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 2));
        for p in decoded.pixels() {
            assert_eq!(p[3], 255);
        }

        // Also check RgbaImage -> image_to_dib_24 alpha-over-white compositing
        let mut transparent = RgbaImage::new(1, 1);
        transparent.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        let dib24 = image_to_dib_24(&DynamicImage::ImageRgba8(transparent));
        let white = dib_to_dynamic_image(&dib24).unwrap().to_rgb8();
        assert_eq!(white.get_pixel(0, 0).0, [255, 255, 255]);
    }
}
