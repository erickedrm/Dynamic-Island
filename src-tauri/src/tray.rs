use crate::config::save_config;
use crate::updater;
use crate::window::{
    list_monitors, position_top_center, set_game_mode, toggle_user_hidden, SharedState,
};
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray.png");
const MONITOR_ID_PREFIX: &str = "monitor:select:";

fn populate_monitor_submenu(
    app: &AppHandle,
    submenu: &Submenu<tauri::Wry>,
    state: &SharedState,
) -> tauri::Result<()> {
    if let Ok(existing) = submenu.items() {
        for item in existing {
            let _ = submenu.remove(&item);
        }
    }

    let selected = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .monitor_name
        .clone();

    let primary_auto = CheckMenuItem::with_id(
        app,
        "monitor:primary",
        "Principal (automático)",
        true,
        selected.is_none(),
        None::<&str>,
    )?;
    submenu.append(&primary_auto)?;
    submenu.append(&PredefinedMenuItem::separator(app)?)?;

    if let Some(win) = app.get_webview_window("island") {
        for mon in list_monitors(&win) {
            let label = if mon.is_primary {
                format!("{} · Principal", mon.label)
            } else {
                mon.label
            };
            let checked = selected.as_deref() == Some(mon.name.as_str());
            let item = CheckMenuItem::with_id(
                app,
                format!("{MONITOR_ID_PREFIX}{}", mon.name),
                label,
                true,
                checked,
                None::<&str>,
            )?;
            submenu.append(&item)?;
        }
    }

    submenu.append(&PredefinedMenuItem::separator(app)?)?;
    let refresh_item = MenuItem::with_id(
        app,
        "monitor:refresh",
        "Actualizar lista de monitores",
        true,
        None::<&str>,
    )?;
    submenu.append(&refresh_item)?;

    Ok(())
}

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
    let monitor_submenu = Submenu::with_id(app, "monitor_menu", "Monitor", true)?;
    populate_monitor_submenu(app, &monitor_submenu, &state)?;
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
            &monitor_submenu,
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
    let monitor_ref = monitor_submenu.clone();

    TrayIconBuilder::with_id("island-tray")
        .icon(icon)
        .tooltip(format!("Dynamic Island v{}", updater::CURRENT_VERSION))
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
            "monitor:primary" => {
                {
                    let mut cfg = state_menu.config.lock().unwrap_or_else(|e| e.into_inner());
                    cfg.monitor_name = None;
                    let _ = save_config(&state_menu.config_path, &cfg);
                }
                if let Some(win) = app.get_webview_window("island") {
                    position_top_center(&win, &state_menu);
                }
                let _ = populate_monitor_submenu(app, &monitor_ref, &state_menu);
            }
            id if id.starts_with(MONITOR_ID_PREFIX) => {
                let name = id[MONITOR_ID_PREFIX.len()..].trim();
                if !name.is_empty() && name.len() <= 256 {
                    {
                        let mut cfg = state_menu.config.lock().unwrap_or_else(|e| e.into_inner());
                        cfg.monitor_name = Some(name.to_string());
                        let _ = save_config(&state_menu.config_path, &cfg);
                    }
                    if let Some(win) = app.get_webview_window("island") {
                        position_top_center(&win, &state_menu);
                    }
                }
                let _ = populate_monitor_submenu(app, &monitor_ref, &state_menu);
            }
            "monitor:refresh" => {
                if let Some(win) = app.get_webview_window("island") {
                    position_top_center(&win, &state_menu);
                }
                let _ = populate_monitor_submenu(app, &monitor_ref, &state_menu);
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
                updater::trigger_manual_update_check(
                    app.clone(),
                    Arc::clone(&state_menu),
                    Some(update_ref.clone()),
                );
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
