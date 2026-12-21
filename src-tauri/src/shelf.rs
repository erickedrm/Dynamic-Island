use crate::clipboard::{copy_image_to_clipboard, current_hh_mm};
use crate::window::SharedState;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ColorType, DynamicImage, ImageEncoder, ImageReader, Limits, RgbImage};
use serde::Serialize;
use std::ffi::c_void;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{implement, w, BOOL, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, DROPEFFECT, DROPEFFECT_COPY,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, VK_LBUTTON};
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};

const MAX_SHELF_ITEMS: usize = 5;
const MAX_IMAGE_BYTES: usize = 15 * 1024 * 1024;
const MAX_BASE64_BYTES: usize = 22 * 1024 * 1024;
const MAX_IMAGE_DIM: u32 = 16384;
const MAX_DECODE_DIM: u32 = 8192;
const MK_LBUTTON_FLAG: u32 = 0x0001;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub id: u64,
    pub path: String,
    pub name: String,
    pub source: String, // "recorte" | "web" | "imagen"
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub thumb: String, // data:image/jpeg;base64,...
    pub time: String,  // HH:MM
    #[serde(skip)]
    pub content_hash: u64,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AddUrlResult {
    Saved,
    #[serde(rename_all = "camelCase")]
    NeedsDecode {
        mime: String,
        data_base64: String,
        name: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CaptureAlert {
    thumb: String,
    title: String,
    subtitle: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
    pub is_https: bool,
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

struct DragOutGuard {
    app: AppHandle,
    state: Arc<SharedState>,
}

impl Drop for DragOutGuard {
    fn drop(&mut self) {
        self.state.dragging_out.store(false, Ordering::SeqCst);
        let _ = self.app.emit("island://drag-out", false);
    }
}

#[implement(IDropSource)]
struct IslandDropSource;

impl IDropSource_Impl for IslandDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (grfkeystate.0 & MK_LBUTTON_FLAG) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Ensures the captures cache directory exists and clears stale `.png` files from prior sessions.
pub fn cleanup_cache_dir(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn encode_png_and_thumb(img: &DynamicImage) -> Result<(Vec<u8>, String, u32, u32), String> {
    let (width, height) = (img.width(), img.height());
    if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
        return Err("Dimensiones de imagen inválidas".to_string());
    }

    let has_transparency = if img.color().has_alpha() {
        img.to_rgba8().pixels().any(|p| p[3] < 255)
    } else {
        false
    };

    let mut png_bytes = Vec::new();
    if has_transparency {
        let rgba = img.to_rgba8();
        let encoder = PngEncoder::new(&mut png_bytes);
        encoder
            .write_image(rgba.as_raw(), width, height, ColorType::Rgba8.into())
            .map_err(|e| format!("Error codificando PNG: {e}"))?;
    } else {
        let rgb = img.to_rgb8();
        let encoder = PngEncoder::new(&mut png_bytes);
        encoder
            .write_image(rgb.as_raw(), width, height, ColorType::Rgb8.into())
            .map_err(|e| format!("Error codificando PNG: {e}"))?;
    }

    let thumb_img = img.thumbnail(144, 96);
    let thumb_rgb: RgbImage = if has_transparency {
        let rgba = thumb_img.to_rgba8();
        let (tw, th) = rgba.dimensions();
        let mut out = RgbImage::new(tw, th);
        for (dst, src) in out.pixels_mut().zip(rgba.pixels()) {
            let a = src[3] as u16;
            let inv = 255 - a;
            dst[0] = ((src[0] as u16 * a + 18 * inv + 127) / 255) as u8;
            dst[1] = ((src[1] as u16 * a + 22 * inv + 127) / 255) as u8;
            dst[2] = ((src[2] as u16 * a + 30 * inv + 127) / 255) as u8;
        }
        out
    } else {
        thumb_img.to_rgb8()
    };

    let mut jpeg_buf = Cursor::new(Vec::with_capacity(4096));
    let mut jpg = JpegEncoder::new_with_quality(&mut jpeg_buf, 82);
    jpg.encode_image(&thumb_rgb)
        .map_err(|e| format!("Error generando miniatura: {e}"))?;
    let thumb = format!(
        "data:image/jpeg;base64,{}",
        BASE64.encode(jpeg_buf.into_inner())
    );

    Ok((png_bytes, thumb, width, height))
}

pub fn parse_http_url(raw: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL inválida".to_string());
    }

    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("Solo se admiten URLs http o https".to_string());
    };

    let split_idx = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..split_idx];
    let tail = &rest[split_idx..];

    if authority.is_empty() || authority.contains('@') {
        return Err("Autoridad de URL inválida".to_string());
    }

    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let close = after_bracket
            .find(']')
            .ok_or_else(|| "Host IPv6 inválido".to_string())?;
        let host = after_bracket[..close].to_string();
        let port_part = &after_bracket[close + 1..];
        let port = if port_part.is_empty() {
            default_port
        } else if let Some(p_str) = port_part.strip_prefix(':') {
            p_str
                .parse::<u16>()
                .map_err(|_| "Puerto inválido".to_string())?
        } else {
            return Err("Puerto inválido".to_string());
        };
        (host, port)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let port = p_str
            .parse::<u16>()
            .map_err(|_| "Puerto inválido".to_string())?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), default_port)
    };

    if host.is_empty() || port == 0 {
        return Err("Host o puerto inválido".to_string());
    }

    let path_without_frag = tail.split('#').next().unwrap_or("");
    let path_and_query = if path_without_frag.is_empty() {
        "/".to_string()
    } else if path_without_frag.starts_with('?') {
        format!("/{path_without_frag}")
    } else {
        path_without_frag.to_string()
    };

    Ok(ParsedUrl {
        host,
        port,
        path_and_query,
        is_https,
    })
}

pub fn detect_browser_decodable_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" {
            return Some("image/avif");
        }
    }
    let head_len = bytes.len().min(512);
    if let Ok(head) = std::str::from_utf8(&bytes[..head_len]) {
        let lower = head.trim_start().to_ascii_lowercase();
        if lower.starts_with("<svg") || (lower.starts_with("<?xml") && lower.contains("<svg")) {
            return Some("image/svg+xml");
        }
    }
    None
}

fn fetch_url_bytes(parsed: &ParsedUrl) -> Result<Vec<u8>, String> {
    unsafe {
        let session = WinHttpOpen(
            w!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            None,
            None,
            0,
        );
        if session.is_null() {
            return Err("No se pudo iniciar WinHTTP".to_string());
        }
        let _s_guard = WinHttpGuard(session);
        let _ = WinHttpSetTimeouts(session, 5000, 5000, 5000, 10000);

        let h_host = HSTRING::from(&parsed.host);
        let connect = WinHttpConnect(session, &h_host, parsed.port, 0);
        if connect.is_null() {
            return Err("No se pudo conectar al servidor".to_string());
        }
        let _c_guard = WinHttpGuard(connect);

        let h_path = HSTRING::from(&parsed.path_and_query);
        let flags = if parsed.is_https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = WinHttpOpenRequest(
            connect,
            w!("GET"),
            &h_path,
            None,
            None,
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            return Err("No se pudo crear la solicitud HTTP".to_string());
        }
        let _r_guard = WinHttpGuard(request);

        let headers = "Accept: image/*,*/*;q=0.8\r\n";
        let wide_headers: Vec<u16> = headers.encode_utf16().collect();
        if WinHttpSendRequest(request, Some(&wide_headers), None, 0, 0, 0).is_err() {
            return Err("No se pudo enviar la solicitud".to_string());
        }
        if WinHttpReceiveResponse(request, std::ptr::null_mut()).is_err() {
            return Err("Sin respuesta del servidor".to_string());
        }

        let mut status_code: u32 = 0;
        let mut status_size = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut u32 as *mut c_void),
            &mut status_size,
            std::ptr::null_mut(),
        )
        .is_err()
            || !(200..300).contains(&status_code)
        {
            return Err(format!("Respuesta HTTP {status_code}"));
        }

        let mut body = Vec::with_capacity(64 * 1024);
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                break;
            }
            if body.len().saturating_add(avail as usize) > MAX_IMAGE_BYTES {
                return Err("La imagen supera el límite de 15 MB".to_string());
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read = 0u32;
            if WinHttpReadData(request, chunk.as_mut_ptr() as *mut c_void, avail, &mut read)
                .is_err()
                || read == 0
            {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
        }

        if body.is_empty() {
            return Err("Respuesta vacía".to_string());
        }
        Ok(body)
    }
}

fn sanitize_label(label_hint: Option<&str>, fallback: &str) -> String {
    let raw = label_hint.unwrap_or("").trim();
    if raw.is_empty() {
        return fallback.to_string();
    }
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).take(48).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

struct EncodedImage<'a> {
    png_bytes: &'a [u8],
    thumb: String,
    width: u32,
    height: u32,
    source: &'a str,
    label_hint: Option<&'a str>,
    time: String,
}

struct StoreOutcome {
    changed: bool,
    inserted_new: bool,
    evicted: Vec<PathBuf>,
}

fn store_encoded_image_in_list(
    list: &mut Vec<ShelfItem>,
    next_id: &mut u64,
    dir: &Path,
    encoded: EncodedImage<'_>,
    max_items: usize,
) -> Result<StoreOutcome, String> {
    let content_hash = fnv1a_64(encoded.png_bytes);
    if let Some(pos) = list
        .iter()
        .position(|item| item.content_hash == content_hash)
    {
        if pos == 0 {
            return Ok(StoreOutcome {
                changed: false,
                inserted_new: false,
                evicted: Vec::new(),
            });
        }
        let mut existing = list.remove(pos);
        existing.time = encoded.time;
        list.insert(0, existing);
        return Ok(StoreOutcome {
            changed: true,
            inserted_new: false,
            evicted: Vec::new(),
        });
    }

    fs::create_dir_all(dir).map_err(|e| format!("No se pudo crear caché: {e}"))?;
    *next_id = next_id.wrapping_add(1).max(1);
    let id = *next_id;

    let prefix = match encoded.source {
        "recorte" => "recorte",
        "web" => "web",
        _ => "imagen",
    };
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let file_path = dir.join(format!("{prefix}_{id}_{millis}.png"));
    fs::write(&file_path, encoded.png_bytes)
        .map_err(|e| format!("No se pudo guardar imagen: {e}"))?;

    let fallback_name = match encoded.source {
        "recorte" => format!("Recorte {id}"),
        "web" => format!("Imagen web {id}"),
        _ => format!("Imagen {id}"),
    };
    let name = sanitize_label(encoded.label_hint, &fallback_name);

    let item = ShelfItem {
        id,
        path: file_path.to_string_lossy().to_string(),
        name,
        source: encoded.source.to_string(),
        width: encoded.width,
        height: encoded.height,
        size_bytes: encoded.png_bytes.len() as u64,
        thumb: encoded.thumb,
        time: encoded.time,
        content_hash,
    };

    list.insert(0, item);
    let mut evicted = Vec::new();
    while list.len() > max_items {
        if let Some(old) = list.pop() {
            evicted.push(PathBuf::from(old.path));
        }
    }

    Ok(StoreOutcome {
        changed: true,
        inserted_new: true,
        evicted,
    })
}

fn store_decoded_image(
    app: &AppHandle,
    state: &SharedState,
    img: DynamicImage,
    source: &str,
    label_hint: Option<&str>,
) -> Result<(), String> {
    let (png_bytes, thumb, width, height) = encode_png_and_thumb(&img)?;
    let time = current_hh_mm();

    let (outcome, snapshot) = {
        let mut guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        let mut seq = state.shelf_seq.lock().unwrap_or_else(|e| e.into_inner());
        let outcome = store_encoded_image_in_list(
            &mut guard,
            &mut seq,
            &state.captures_dir,
            EncodedImage {
                png_bytes: &png_bytes,
                thumb: thumb.clone(),
                width,
                height,
                source,
                label_hint,
                time,
            },
            MAX_SHELF_ITEMS,
        )?;
        let snapshot = if outcome.changed {
            Some(guard.clone())
        } else {
            None
        };
        (outcome, snapshot)
    };

    for old_path in outcome.evicted {
        let _ = fs::remove_file(old_path);
    }

    if outcome.changed {
        if let Some(items) = snapshot {
            let _ = app.emit("shelf://update", &items);
        }
    }

    if outcome.inserted_new && source == "recorte" {
        let alert = CaptureAlert {
            thumb,
            title: "Recorte guardado".to_string(),
            subtitle: format!("{width}×{height} · listo para arrastrar"),
        };
        let _ = app.emit("shelf://captured", &alert);
    }

    Ok(())
}

fn decode_image_bytes(bytes: &[u8]) -> Result<DynamicImage, String> {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err("Tamaño de imagen fuera de límite".to_string());
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("No se pudo detectar formato: {e}"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIM);
    limits.max_image_height = Some(MAX_DECODE_DIM);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| format!("Formato de imagen no soportado: {e}"))
}

pub fn add_captured_image(
    app: &AppHandle,
    state: &SharedState,
    img: DynamicImage,
) -> Result<(), String> {
    store_decoded_image(app, state, img, "recorte", None)
}

pub fn add_image_bytes(
    app: &AppHandle,
    state: &SharedState,
    data_base64: &str,
    name: Option<&str>,
    source: Option<&str>,
) -> Result<(), String> {
    if data_base64.len() > MAX_BASE64_BYTES {
        return Err("La imagen supera el límite de 15 MB".to_string());
    }
    let bytes = BASE64
        .decode(data_base64.trim())
        .map_err(|_| "Datos base64 inválidos".to_string())?;
    let img = decode_image_bytes(&bytes)?;
    let src = match source.unwrap_or("imagen") {
        "recorte" => "recorte",
        "web" => "web",
        _ => "imagen",
    };
    store_decoded_image(app, state, img, src, name)
}

pub fn add_image_url(
    app: &AppHandle,
    state: &SharedState,
    url: &str,
    name: Option<&str>,
) -> Result<AddUrlResult, String> {
    let parsed = parse_http_url(url)?;
    let bytes = fetch_url_bytes(&parsed)?;

    let derived_name = name
        .filter(|n| !n.trim().is_empty())
        .map(|n| n.trim().to_string())
        .or_else(|| {
            let path_only = parsed.path_and_query.split('?').next().unwrap_or("");
            path_only
                .rsplit('/')
                .next()
                .filter(|seg| !seg.is_empty())
                .map(|seg| seg.to_string())
        });

    match decode_image_bytes(&bytes) {
        Ok(img) => {
            store_decoded_image(app, state, img, "web", derived_name.as_deref())?;
            Ok(AddUrlResult::Saved)
        }
        Err(_) => {
            if let Some(mime) = detect_browser_decodable_mime(&bytes) {
                Ok(AddUrlResult::NeedsDecode {
                    mime: mime.to_string(),
                    data_base64: BASE64.encode(&bytes),
                    name: derived_name.unwrap_or_default(),
                })
            } else {
                Err("No es una imagen válida o soportada".to_string())
            }
        }
    }
}

pub fn remove_item(app: &AppHandle, state: &SharedState, id: u64) {
    let (removed_path, snapshot) = {
        let mut guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        let removed_path = guard
            .iter()
            .position(|i| i.id == id)
            .map(|pos| PathBuf::from(guard.remove(pos).path));
        (removed_path, guard.clone())
    };
    if let Some(path) = removed_path {
        let _ = fs::remove_file(path);
    }
    let _ = app.emit("shelf://update", &snapshot);
}

pub fn clear_items(app: &AppHandle, state: &SharedState) {
    let paths: Vec<PathBuf> = {
        let mut guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        guard.drain(..).map(|i| PathBuf::from(i.path)).collect()
    };
    for path in paths {
        let _ = fs::remove_file(path);
    }
    let empty: Vec<ShelfItem> = Vec::new();
    let _ = app.emit("shelf://update", &empty);
}

pub fn copy_item_to_clipboard(app: &AppHandle, state: &SharedState, id: u64) -> Result<(), String> {
    let path = {
        let guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find(|i| i.id == id)
            .map(|i| PathBuf::from(&i.path))
    };
    let Some(p) = path else {
        return Err("Imagen no encontrada".to_string());
    };
    if !p.exists() {
        remove_item(app, state, id);
        return Err("La imagen ya no existe".to_string());
    }

    let png_bytes = fs::read(&p).map_err(|e| format!("No se pudo leer la imagen: {e}"))?;
    let img = decode_image_bytes(&png_bytes)?;

    state.clip_ignore_next.store(true, Ordering::SeqCst);
    if let Err(e) = copy_image_to_clipboard(&png_bytes, &img, &p) {
        state.clip_ignore_next.store(false, Ordering::SeqCst);
        return Err(e);
    }
    Ok(())
}

/// Starts a native OLE DoDragDrop operation on the main STA UI thread for a saved image.
pub fn start_drag_out(app: &AppHandle, state: &Arc<SharedState>, id: u64) -> Result<(), String> {
    let path_str = {
        let guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().find(|i| i.id == id).map(|i| i.path.clone())
    };
    let Some(path_str) = path_str else {
        return Err("Imagen no encontrada".to_string());
    };
    if !Path::new(&path_str).exists() {
        remove_item(app, state, id);
        return Err("La imagen ya no existe".to_string());
    }

    state.dragging_out.store(true, Ordering::SeqCst);
    let _ = app.emit("island://drag-out", true);

    let guard = DragOutGuard {
        app: app.clone(),
        state: Arc::clone(state),
    };
    let app_handle = app.clone();

    app.run_on_main_thread(move || {
        let _drag_guard = guard;

        // If user already released the left button before the main thread ran, exit cleanly.
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
            return;
        }

        unsafe {
            let _ = ReleaseCapture();
        }

        if let Some(win) = app_handle.get_webview_window("island") {
            let _ = win.set_ignore_cursor_events(true);
        }

        unsafe {
            let hpath = HSTRING::from(&path_str);
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&hpath, None) {
                if let Ok(data_obj) = item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) {
                    let drop_source: IDropSource = IslandDropSource.into();
                    let mut effect = DROPEFFECT(0);
                    let _ = DoDragDrop(&data_obj, &drop_source, DROPEFFECT_COPY, &mut effect);
                }
            }
        }
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn make_solid_png(r: u8, g: u8, b: u8) -> (Vec<u8>, String, u32, u32) {
        let mut rgb = RgbImage::new(4, 3);
        for p in rgb.pixels_mut() {
            *p = Rgb([r, g, b]);
        }
        encode_png_and_thumb(&DynamicImage::ImageRgb8(rgb)).expect("encode should succeed")
    }

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("di_shelf_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_valid_and_rejects_invalid_http_urls() {
        let https = parse_http_url("https://example.com/path/img.png?w=800#frag").unwrap();
        assert!(https.is_https);
        assert_eq!(https.host, "example.com");
        assert_eq!(https.port, 443);
        assert_eq!(https.path_and_query, "/path/img.png?w=800");

        let http = parse_http_url("http://cdn.test:8080").unwrap();
        assert!(!http.is_https);
        assert_eq!(http.port, 8080);
        assert_eq!(http.path_and_query, "/");

        assert!(parse_http_url("file:///C:/secret.png").is_err());
        assert!(parse_http_url("javascript:alert(1)").is_err());
        assert!(parse_http_url("https://user@example.com/a.png").is_err());
        assert!(parse_http_url("https://example.com/has space.png").is_err());
    }

    #[test]
    fn detects_browser_decodable_mimes() {
        assert_eq!(
            detect_browser_decodable_mime(b"RIFF\x00\x00\x00\x00WEBPxxxx"),
            Some("image/webp")
        );
        assert_eq!(
            detect_browser_decodable_mime(b"GIF89a\x01\x00"),
            Some("image/gif")
        );
        assert_eq!(
            detect_browser_decodable_mime(b"\x00\x00\x00\x18ftypavif\x00\x00"),
            Some("image/avif")
        );
        assert_eq!(
            detect_browser_decodable_mime(b"  <svg xmlns='http://www.w3.org/2000/svg'></svg>"),
            Some("image/svg+xml")
        );
        assert_eq!(
            detect_browser_decodable_mime(b"<html>not image</html>"),
            None
        );
    }

    #[test]
    fn fnv1a_is_deterministic_and_distinct() {
        assert_eq!(fnv1a_64(b"hello"), fnv1a_64(b"hello"));
        assert_ne!(fnv1a_64(b"hello"), fnv1a_64(b"world"));
    }

    #[test]
    fn dedups_caps_at_five_and_evicts_old_files() {
        let dir = make_temp_dir("cap");
        let mut list = Vec::new();
        let mut seq = 0u64;
        let mut saved_paths = Vec::new();

        for i in 0u8..7 {
            let (png, thumb, w, h) = make_solid_png(i * 30, 10, 20);
            let outcome = store_encoded_image_in_list(
                &mut list,
                &mut seq,
                &dir,
                EncodedImage {
                    png_bytes: &png,
                    thumb,
                    width: w,
                    height: h,
                    source: "recorte",
                    label_hint: None,
                    time: "12:00".into(),
                },
                MAX_SHELF_ITEMS,
            )
            .unwrap();
            assert!(outcome.changed);
            assert!(outcome.inserted_new);
            saved_paths.push(PathBuf::from(&list[0].path));
            for p in outcome.evicted {
                let _ = fs::remove_file(p);
            }
        }

        assert_eq!(list.len(), 5);
        assert!(!saved_paths[0].exists());
        assert!(!saved_paths[1].exists());
        assert!(saved_paths[6].exists());

        // Duplicate at index 0 is ignored
        let (png_last, thumb_last, w, h) = make_solid_png(6 * 30, 10, 20);
        let outcome = store_encoded_image_in_list(
            &mut list,
            &mut seq,
            &dir,
            EncodedImage {
                png_bytes: &png_last,
                thumb: thumb_last,
                width: w,
                height: h,
                source: "recorte",
                label_hint: None,
                time: "12:05".into(),
            },
            MAX_SHELF_ITEMS,
        )
        .unwrap();
        assert!(!outcome.changed);
        assert!(!outcome.inserted_new);

        // Duplicate deeper in list moves to front without creating a new file
        let (png_old, thumb_old, w, h) = make_solid_png(3 * 30, 10, 20);
        let outcome = store_encoded_image_in_list(
            &mut list,
            &mut seq,
            &dir,
            EncodedImage {
                png_bytes: &png_old,
                thumb: thumb_old,
                width: w,
                height: h,
                source: "recorte",
                label_hint: None,
                time: "12:06".into(),
            },
            MAX_SHELF_ITEMS,
        )
        .unwrap();
        assert!(outcome.changed);
        assert!(!outcome.inserted_new);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].time, "12:06");

        cleanup_cache_dir(&dir);
        for p in &saved_paths {
            assert!(!p.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
