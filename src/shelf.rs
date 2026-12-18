use crate::clipboard::copy_files_to_clipboard;
use crate::window::SharedState;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{implement, BOOL, HRESULT, HSTRING};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};

const MAX_SHELF_ITEMS: usize = 6;
const MK_LBUTTON_FLAG: u32 = 0x0001;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub id: u64,
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size_bytes: u64,
    pub is_dir: bool,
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

/// Inserts valid dropped paths into the shelf (deduped, capped at max_items).
pub fn add_shelf_paths(
    list: &mut Vec<ShelfItem>,
    paths: Vec<PathBuf>,
    max_items: usize,
    next_id: &mut u64,
) -> bool {
    let mut changed = false;
    for path in paths {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let path_str = path.to_string_lossy().to_string();
        if let Some(pos) = list
            .iter()
            .position(|item| item.path.eq_ignore_ascii_case(&path_str))
        {
            if pos != 0 {
                let item = list.remove(pos);
                list.insert(0, item);
                changed = true;
            }
            continue;
        }

        let is_dir = meta.is_dir();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path_str.clone());
        let ext = if is_dir {
            "carpeta".to_string()
        } else {
            path.extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        };
        let size_bytes = if is_dir { 0 } else { meta.len() };

        *next_id = next_id.wrapping_add(1).max(1);
        list.insert(
            0,
            ShelfItem {
                id: *next_id,
                path: path_str,
                name,
                ext,
                size_bytes,
                is_dir,
            },
        );
        changed = true;
    }
    if changed {
        list.truncate(max_items);
    }
    changed
}

pub fn add_paths(app: &AppHandle, state: &SharedState, paths: Vec<PathBuf>) {
    let changed = {
        let mut guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        let mut seq = state.shelf_seq.lock().unwrap_or_else(|e| e.into_inner());
        add_shelf_paths(&mut guard, paths, MAX_SHELF_ITEMS, &mut seq)
    };
    if changed {
        let snapshot = state
            .shelf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let _ = app.emit("shelf://update", &snapshot);
    }
}

pub fn remove_item(app: &AppHandle, state: &SharedState, id: u64) {
    let snapshot = {
        let mut guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|i| i.id != id);
        guard.clone()
    };
    let _ = app.emit("shelf://update", &snapshot);
}

pub fn clear_items(app: &AppHandle, state: &SharedState) {
    {
        let mut guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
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
        return Err("Archivo no encontrado".to_string());
    };
    if !p.exists() {
        remove_item(app, state, id);
        return Err("El archivo ya no existe".to_string());
    }
    copy_files_to_clipboard(&[p])
}

/// Starts a native OLE DoDragDrop operation on the main STA UI thread for a parked file.
pub fn start_drag_out(app: &AppHandle, state: &Arc<SharedState>, id: u64) -> Result<(), String> {
    let path_str = {
        let guard = state.shelf.lock().unwrap_or_else(|e| e.into_inner());
        guard.iter().find(|i| i.id == id).map(|i| i.path.clone())
    };
    let Some(path_str) = path_str else {
        return Err("Archivo no encontrado".to_string());
    };
    if !Path::new(&path_str).exists() {
        remove_item(app, state, id);
        return Err("El archivo ya no existe".to_string());
    }

    let app_handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("island") {
            let _ = win.set_ignore_cursor_events(true);
        }

        unsafe {
            let hpath = HSTRING::from(&path_str);
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&hpath, None) {
                if let Ok(data_obj) = item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) {
                    let drop_source: IDropSource = IslandDropSource.into();
                    let mut effect = DROPEFFECT(0);
                    let _ = DoDragDrop(
                        &data_obj,
                        &drop_source,
                        DROPEFFECT_COPY | DROPEFFECT_LINK,
                        &mut effect,
                    );
                }
            }
        }
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_file(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("di_shelf_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        fs::write(&file, b"hello").unwrap();
        file
    }

    #[test]
    fn adds_dedups_and_extracts_extension() {
        let f1 = make_temp_file("Factura.PDF");
        let f2 = make_temp_file("foto.png");
        let mut list = Vec::new();
        let mut seq = 0u64;

        assert!(add_shelf_paths(
            &mut list,
            vec![
                f1.clone(),
                f2.clone(),
                PathBuf::from("C:\\no_existe_12345.txt")
            ],
            6,
            &mut seq
        ));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].ext, "png");
        assert_eq!(list[1].ext, "pdf");

        // Re-adding f1 moves it to top without duplicating
        assert!(add_shelf_paths(&mut list, vec![f1.clone()], 6, &mut seq));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Factura.PDF");

        let _ = fs::remove_dir_all(f1.parent().unwrap());
        let _ = fs::remove_dir_all(f2.parent().unwrap());
    }

    #[test]
    fn caps_shelf_at_max_items() {
        let mut files = Vec::new();
        let mut list = Vec::new();
        let mut seq = 0u64;
        for i in 0..8 {
            files.push(make_temp_file(&format!("doc_{i}.txt")));
        }
        add_shelf_paths(&mut list, files.clone(), 6, &mut seq);
        assert_eq!(list.len(), 6);
        assert_eq!(list[0].name, "doc_7.txt");

        for f in files {
            let _ = fs::remove_dir_all(f.parent().unwrap());
        }
    }
}
