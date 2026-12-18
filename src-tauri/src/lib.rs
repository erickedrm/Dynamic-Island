mod awake;
mod clipboard;
mod config;
mod fullscreen;
mod media;
mod privacy;
mod shelf;
mod tray;
mod updater;
mod window;

use clipboard::ClipItem;
use config::{load_config, save_config, AppConfig};
use media::{send_media_command, spawn_media_monitor, MediaState};
use privacy::PrivacyState;
use serde::Serialize;
use shelf::ShelfItem;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use window::{
    apply_noactivate_styles, configure_webview_low_overhead, position_top_center,
    spawn_cursor_tracker, Hitbox, SharedState,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialState {
    config: AppConfig,
    media: MediaState,
    awake: bool,
    clipboard: Vec<ClipItem>,
    privacy: PrivacyState,
    shelf: Vec<ShelfItem>,
}

#[tauri::command]
fn set_hitbox(state: State<'_, Arc<SharedState>>, left: f64, top: f64, right: f64, bottom: f64) {
    if !left.is_finite() || !top.is_finite() || !right.is_finite() || !bottom.is_finite() {
        return;
    }
    let left = left.clamp(0.0, 500.0);
    let top = top.clamp(0.0, 500.0);
    let right = right.clamp(left, 500.0);
    let bottom = bottom.clamp(top, 500.0);
    let mut guard = state.hitbox.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Hitbox {
        left,
        top,
        right,
        bottom,
    };
}

#[tauri::command]
fn set_expanded(state: State<'_, Arc<SharedState>>, expanded: bool) {
    state.expanded.store(expanded, Ordering::Relaxed);
}

#[tauri::command]
fn media_command(state: State<'_, Arc<SharedState>>, cmd: String) {
    send_media_command(&state, cmd);
}

#[tauri::command]
fn toggle_awake(app: AppHandle, state: State<'_, Arc<SharedState>>) -> bool {
    awake::toggle_awake(&app, &state)
}

#[tauri::command]
fn toggle_mic_mute(app: AppHandle, state: State<'_, Arc<SharedState>>) -> PrivacyState {
    privacy::toggle_mic_mute(&app, &state)
}

#[tauri::command]
fn copy_clip_item(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    id: u64,
) -> Result<(), String> {
    clipboard::copy_clip_item(&app, &state, id)
}

#[tauri::command]
fn clear_clip_history(app: AppHandle, state: State<'_, Arc<SharedState>>) {
    clipboard::clear_clip_history(&app, &state);
}

#[tauri::command]
fn shelf_start_drag(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    id: u64,
) -> Result<(), String> {
    shelf::start_drag_out(&app, &state, id)
}

#[tauri::command]
fn shelf_copy_file(
    app: AppHandle,
    state: State<'_, Arc<SharedState>>,
    id: u64,
) -> Result<(), String> {
    shelf::copy_item_to_clipboard(&app, &state, id)
}

#[tauri::command]
fn shelf_remove(app: AppHandle, state: State<'_, Arc<SharedState>>, id: u64) {
    shelf::remove_item(&app, &state, id);
}

#[tauri::command]
fn shelf_clear(app: AppHandle, state: State<'_, Arc<SharedState>>) {
    shelf::clear_items(&app, &state);
}

#[tauri::command]
fn trigger_ghost(state: State<'_, Arc<SharedState>>, duration_ms: u64) {
    window::trigger_temp_ghost(&state, duration_ms);
}

#[tauri::command]
fn get_initial_state(state: State<'_, Arc<SharedState>>) -> InitialState {
    InitialState {
        config: state
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
        media: state
            .media
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
        awake: state.awake.load(Ordering::Relaxed),
        clipboard: state
            .clipboard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
        privacy: state
            .privacy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
        shelf: state
            .shelf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("island") {
                position_top_center(&win);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            set_hitbox,
            set_expanded,
            media_command,
            toggle_awake,
            toggle_mic_mute,
            copy_clip_item,
            clear_clip_history,
            shelf_start_drag,
            shelf_copy_file,
            shelf_remove,
            shelf_clear,
            trigger_ghost,
            get_initial_state,
        ])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let config_path = config_dir.join("config.json");
            let cfg = load_config(&config_path);
            if !config_path.exists() {
                let _ = save_config(&config_path, &cfg);
            }

            if cfg.autostart {
                let _ = app.autolaunch().enable();
            }

            let state = Arc::new(SharedState::new(cfg, config_path));
            app.manage(Arc::clone(&state));

            let win = app
                .get_webview_window("island")
                .expect("island window must exist");

            apply_noactivate_styles(&win);
            position_top_center(&win);
            let _ = win.set_ignore_cursor_events(true);
            configure_webview_low_overhead(&win);

            let own_hwnd = win.hwnd().map(|h| h.0 as isize).unwrap_or(0);

            let update_item = tray::setup_tray_and_shortcut(app.handle(), Arc::clone(&state))?;
            awake::spawn_awake_keeper(Arc::clone(&state));
            clipboard::spawn_clipboard_monitor(app.handle().clone(), Arc::clone(&state));
            privacy::spawn_privacy_monitor(app.handle().clone(), Arc::clone(&state));
            spawn_cursor_tracker(app.handle().clone(), Arc::clone(&state));
            fullscreen::spawn_fullscreen_detector(
                app.handle().clone(),
                Arc::clone(&state),
                own_hwnd,
            );
            spawn_media_monitor(app.handle().clone(), Arc::clone(&state));
            updater::spawn_startup_update_check(
                app.handle().clone(),
                Arc::clone(&state),
                update_item,
            );

            // Keep window re-centered on DPI changes and handle native OS file drag-drop.
            let win_clone = win.clone();
            let app_handle = app.handle().clone();
            let drop_state = Arc::clone(&state);
            win.on_window_event(move |event| match event {
                WindowEvent::ScaleFactorChanged { .. } => {
                    position_top_center(&win_clone);
                }
                WindowEvent::DragDrop(drop_ev) => match drop_ev {
                    DragDropEvent::Enter { .. } => {
                        let _ = app_handle.emit("island://drag-enter", ());
                    }
                    DragDropEvent::Leave => {
                        let _ = app_handle.emit("island://drag-leave", ());
                    }
                    DragDropEvent::Drop { paths, .. } => {
                        shelf::add_paths(&app_handle, &drop_state, paths.clone());
                        let _ = app_handle.emit("island://drag-leave", ());
                    }
                    _ => {}
                },
                _ => {}
            });

            // Show without activating so current app keeps keyboard focus.
            let _ = win.show();
            position_top_center(&win);

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Dynamic Island");
}
