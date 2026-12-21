use crate::window::SharedState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const STARTUP_DELAY: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const DEFER_POLL_INTERVAL: Duration = Duration::from_secs(60);

const MENU_LABEL_IDLE: &str = "Buscar actualizaciones";
const MENU_LABEL_CHECKING: &str = "Buscando actualizaciones…";

static UPDATE_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct UpdateLockGuard;

impl UpdateLockGuard {
    fn try_acquire() -> Option<Self> {
        UPDATE_IN_PROGRESS
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for UpdateLockGuard {
    fn drop(&mut self) {
        UPDATE_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

/// Returns true when an automatic update should wait so games/fullscreen video aren't interrupted.
pub fn should_defer_auto_update(fullscreen_hidden: bool, game_mode: bool) -> bool {
    fullscreen_hidden || game_mode
}

/// Normalizes a version string into a consistent `vX.Y.Z` label for notifications and menu text.
pub fn format_version_label(raw: &str) -> String {
    let core = raw.trim().trim_start_matches(['v', 'V']);
    if core.is_empty() {
        "nueva versión".to_string()
    } else {
        format!("v{core}")
    }
}

fn restore_menu_label(menu_item: &Option<MenuItem<tauri::Wry>>) {
    if let Some(item) = menu_item {
        let _ = item.set_text(MENU_LABEL_IDLE);
    }
}

async fn run_update_cycle(
    app: AppHandle,
    state: Arc<SharedState>,
    menu_item: Option<MenuItem<tauri::Wry>>,
    manual: bool,
) {
    let Some(_guard) = UpdateLockGuard::try_acquire() else {
        return;
    };

    if manual {
        if let Some(item) = &menu_item {
            let _ = item.set_text(MENU_LABEL_CHECKING);
        }
    }

    let updater = match app.updater() {
        Ok(u) => u,
        Err(_) => {
            restore_menu_label(&menu_item);
            if manual {
                let _ = app.emit("update://error", "No se pudo comprobar actualizaciones");
            }
            return;
        }
    };

    match updater.check().await {
        Ok(Some(update)) => {
            if !manual
                && should_defer_auto_update(
                    state.fullscreen_hidden.load(Ordering::Relaxed),
                    state.game_mode.load(Ordering::Relaxed),
                )
            {
                restore_menu_label(&menu_item);
                return;
            }

            let ver_label = format_version_label(&update.version);
            if let Some(item) = &menu_item {
                let _ = item.set_text(format!("Actualizando a {ver_label}…"));
            }
            let _ = app.emit("update://installing", &ver_label);

            match update.download_and_install(|_, _| {}, || {}).await {
                Ok(()) => {
                    // On Windows NSIS usually exits and relaunches the app automatically;
                    // restart() serves as a fallback if execution continues.
                    app.restart();
                }
                Err(_) => {
                    restore_menu_label(&menu_item);
                    if manual {
                        let _ = app.emit("update://error", "No se pudo instalar la actualización");
                    }
                }
            }
        }
        Ok(None) => {
            restore_menu_label(&menu_item);
            if manual {
                let _ = app.emit("update://uptodate", CURRENT_VERSION);
            }
        }
        Err(_) => {
            restore_menu_label(&menu_item);
            if manual {
                let _ = app.emit("update://error", "No se pudo comprobar actualizaciones");
            }
        }
    }
}

/// Runs a manual update check asynchronously without blocking the tray UI thread.
pub fn trigger_manual_update_check(
    app: AppHandle,
    state: Arc<SharedState>,
    menu_item: Option<MenuItem<tauri::Wry>>,
) {
    tauri::async_runtime::spawn(run_update_cycle(app, state, menu_item, true));
}

/// Checks for signed updates after startup and periodically every 6 hours, deferring while gaming or fullscreen.
pub fn spawn_auto_updater(
    app: AppHandle,
    state: Arc<SharedState>,
    menu_item: MenuItem<tauri::Wry>,
) {
    std::thread::Builder::new()
        .name("auto-updater".to_string())
        .spawn(move || {
            std::thread::sleep(STARTUP_DELAY);
            loop {
                while should_defer_auto_update(
                    state.fullscreen_hidden.load(Ordering::Relaxed),
                    state.game_mode.load(Ordering::Relaxed),
                ) {
                    std::thread::sleep(DEFER_POLL_INTERVAL);
                }

                tauri::async_runtime::block_on(run_update_cycle(
                    app.clone(),
                    Arc::clone(&state),
                    Some(menu_item.clone()),
                    false,
                ));

                std::thread::sleep(CHECK_INTERVAL);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defers_auto_update_during_fullscreen_or_game_mode() {
        assert!(!should_defer_auto_update(false, false));
        assert!(should_defer_auto_update(true, false));
        assert!(should_defer_auto_update(false, true));
        assert!(should_defer_auto_update(true, true));
    }

    #[test]
    fn formats_version_labels_cleanly() {
        assert_eq!(format_version_label("0.1.3"), "v0.1.3");
        assert_eq!(format_version_label("v0.2.0"), "v0.2.0");
        assert_eq!(format_version_label(" V1.0.0 "), "v1.0.0");
        assert_eq!(format_version_label("   "), "nueva versión");
    }
}
