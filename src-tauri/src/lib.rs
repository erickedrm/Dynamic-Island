mod config;
mod fullscreen;
mod media;
mod power;
mod tray;
mod window;

use config::{load_config, save_config, AppConfig};
use media::{send_media_command, spawn_media_monitor, MediaState};
use power::{spawn_power_monitor, PowerState};
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use window::{
    apply_noactivate_styles, position_top_center, set_low_memory_mode, spawn_cursor_tracker,
    Hitbox, SharedState,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialState {
    config: AppConfig,
    media: MediaState,
    power: PowerState,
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
        power: state
            .power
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
            get_initial_state,
        ])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let config_path = config_dir.join("config.json");
            let cfg = load_config(&config_path);
            if !config_path.exists() {
                let _ = save_config(&config_path, &cfg);
            }

            // Sync OS autostart entry with config on launch.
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
            set_low_memory_mode(&win);

            let own_hwnd = win.hwnd().map(|h| h.0 as isize).unwrap_or(0);

            tray::setup_tray_and_shortcut(app.handle(), Arc::clone(&state))?;
            spawn_cursor_tracker(app.handle().clone(), Arc::clone(&state));
            fullscreen::spawn_fullscreen_detector(
                app.handle().clone(),
                Arc::clone(&state),
                own_hwnd,
            );
            spawn_media_monitor(app.handle().clone(), Arc::clone(&state));
            spawn_power_monitor(app.handle().clone(), Arc::clone(&state));

            // Keep window re-centered on DPI changes only (zero move-event recursion risk).
            let win_clone = win.clone();
            win.on_window_event(move |event| {
                if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
                    position_top_center(&win_clone);
                }
            });

            // Show without activating so current app keeps keyboard focus.
            let _ = win.show();
            position_top_center(&win);

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Dynamic Island");
}
