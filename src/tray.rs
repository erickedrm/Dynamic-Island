use crate::config::save_config;
use crate::updater;
use crate::window::{set_game_mode, toggle_user_hidden, SharedState};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray.png");

pub fn setup_tray_and_shortcut(
    app: &AppHandle,
    state: Arc<SharedState>,
) -> tauri::Result<MenuItem<tauri::Wry>> {
    let cfg = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let toggle_item = MenuItem::with_id(
        app,
        "toggle",
        format!("Mostrar / Ocultar ({})", cfg.shortcut),
        true,
        None::<&str>,
    )?;
    let mode_hover = CheckMenuItem::with_id(
        app,
        "mode_hover",
        "Abrir al pasar el mouse",
        true,
        cfg.expand_mode == "hover",
        None::<&str>,
    )?;
    let mode_click = CheckMenuItem::with_id(
        app,
        "mode_click",
        "Abrir al dar clic",
        true,
        cfg.expand_mode == "click",
        None::<&str>,
    )?;
    let peek_mode = CheckMenuItem::with_id(
        app,
        "peek_mode",
        "Modo delgado (no tapa pestañas)",
        true,
        cfg.peek_mode,
        None::<&str>,
    )?;
    let game_mode = CheckMenuItem::with_id(
        app,
        "game_mode",
        "Modo juego (ocultar)",
        true,
        false,
        None::<&str>,
    )?;
    let autostart = CheckMenuItem::with_id(
        app,
        "autostart",
        "Arrancar con Windows",
        true,
        cfg.autostart,
        None::<&str>,
    )?;
    let check_updates = MenuItem::with_id(
        app,
        "check_updates",
        "Buscar actualizaciones",
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &PredefinedMenuItem::separator(app)?,
            &mode_hover,
            &mode_click,
            &peek_mode,
            &PredefinedMenuItem::separator(app)?,
            &game_mode,
            &autostart,
            &PredefinedMenuItem::separator(app)?,
            &check_updates,
            &quit_item,
        ],
    )?;

    let icon = Image::from_bytes(TRAY_ICON_BYTES)?;

    let state_menu = Arc::clone(&state);
    let hover_ref = mode_hover.clone();
    let click_ref = mode_click.clone();
    let peek_ref = peek_mode.clone();
    let game_ref = game_mode.clone();
    let auto_ref = autostart.clone();
    let update_ref = check_updates.clone();

    TrayIconBuilder::with_id("island-tray")
        .icon(icon)
        .tooltip("Dynamic Island")
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "toggle" => {
                toggle_user_hidden(app, &state_menu);
            }
            "mode_hover" => {
                let _ = hover_ref.set_checked(true);
                let _ = click_ref.set_checked(false);
                let next = {
                    let mut cfg = state_menu.config.lock().unwrap_or_else(|e| e.into_inner());
                    cfg.expand_mode = "hover".to_string();
                    let _ = save_config(&state_menu.config_path, &cfg);
                    cfg.clone()
                };
                let _ = app.emit("config://update", &next);
            }
            "mode_click" => {
                let _ = hover_ref.set_checked(false);
                let _ = click_ref.set_checked(true);
                let next = {
                    let mut cfg = state_menu.config.lock().unwrap_or_else(|e| e.into_inner());
                    cfg.expand_mode = "click".to_string();
                    let _ = save_config(&state_menu.config_path, &cfg);
                    cfg.clone()
                };
                let _ = app.emit("config://update", &next);
            }
            "peek_mode" => {
                let enabled = peek_ref.is_checked().unwrap_or(true);
                let next = {
                    let mut cfg = state_menu.config.lock().unwrap_or_else(|e| e.into_inner());
                    cfg.peek_mode = enabled;
                    let _ = save_config(&state_menu.config_path, &cfg);
                    cfg.clone()
                };
                let _ = app.emit("config://update", &next);
            }
            "game_mode" => {
                let enabled = game_ref.is_checked().unwrap_or(false);
                set_game_mode(app, &state_menu, enabled);
            }
            "autostart" => {
                let enabled = auto_ref.is_checked().unwrap_or(false);
                let manager = app.autolaunch();
                let res = if enabled {
                    manager.enable()
                } else {
                    manager.disable()
                };
                if res.is_ok() {
                    let mut cfg = state_menu.config.lock().unwrap_or_else(|e| e.into_inner());
                    cfg.autostart = enabled;
                    let _ = save_config(&state_menu.config_path, &cfg);
                }
            }
            "check_updates" => {
                let cached = state_menu
                    .latest_update
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(info) = cached {
                    updater::open_release_page(&info.url);
                } else {
                    updater::check_for_updates(
                        app.clone(),
                        Arc::clone(&state_menu),
                        Some(update_ref.clone()),
                        true,
                    );
                }
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;

    // Register global shortcut (default Ctrl+Alt+I).
    let state_sc = Arc::clone(&state);
    let shortcut_str = cfg.shortcut;
    let _ =
        app.global_shortcut()
            .on_shortcut(shortcut_str.as_str(), move |app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    toggle_user_hidden(app, &state_sc);
                }
            });

    Ok(check_updates)
}
