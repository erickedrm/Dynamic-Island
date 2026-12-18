use crate::window::SharedState;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

/// Spawns a dedicated thread blocked on a channel (0% CPU) that owns SetThreadExecutionState.
pub fn spawn_awake_keeper(state: Arc<SharedState>) {
    let (tx, rx) = mpsc::channel::<bool>();
    {
        let mut guard = state.awake_tx.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(tx);
    }

    std::thread::Builder::new()
        .name("awake-keeper".to_string())
        .spawn(move || {
            while let Ok(enabled) = rx.recv() {
                unsafe {
                    if enabled {
                        SetThreadExecutionState(
                            ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
                        );
                    } else {
                        SetThreadExecutionState(ES_CONTINUOUS);
                    }
                }
            }
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        })
        .expect("failed to spawn awake keeper thread");
}

pub fn toggle_awake(app: &AppHandle, state: &SharedState) -> bool {
    let next = !state.awake.load(Ordering::Relaxed);
    state.awake.store(next, Ordering::Relaxed);
    if let Some(tx) = state
        .awake_tx
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        let _ = tx.send(next);
    }
    let _ = app.emit("awake://update", next);
    next
}
