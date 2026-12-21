use crate::clipboard::ClipItem;
use crate::config::AppConfig;
use crate::media::{MediaState, MediaThreadMsg};
use crate::privacy::PrivacyState;
use crate::shelf::ShelfItem;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
};
use webview2_com::TrySuspendCompletedHandler;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows_core::Interface;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Hitbox {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Default for Hitbox {
    fn default() -> Self {
        Self {
            left: 162.0,
            top: 0.0,
            right: 258.0,
            bottom: 12.0,
        }
    }
}

pub struct SharedState {
    pub config: Mutex<AppConfig>,
    pub config_path: PathBuf,
    pub hitbox: Mutex<Hitbox>,
    pub expanded: AtomicBool,
    pub hidden: AtomicBool,
    pub vis_notify: (Mutex<bool>, Condvar),
    pub game_mode: AtomicBool,
    pub user_hidden: AtomicBool,
    pub fullscreen_hidden: AtomicBool,
    pub media: Mutex<MediaState>,
    pub media_tx: Mutex<Option<Sender<MediaThreadMsg>>>,
    pub awake: AtomicBool,
    pub awake_tx: Mutex<Option<Sender<bool>>>,
    pub clipboard: Mutex<Vec<ClipItem>>,
    pub clip_seq: Mutex<u64>,
    pub clip_ignore_next: AtomicBool,
    pub privacy: Mutex<PrivacyState>,
    pub shelf: Mutex<Vec<ShelfItem>>,
    pub shelf_seq: Mutex<u64>,
    pub captures_dir: PathBuf,
    pub dragging_out: AtomicBool,
    pub dragging_in: AtomicBool,
    pub ghost_until: Mutex<Option<Instant>>,
}

impl SharedState {
    pub fn new(config: AppConfig, config_path: PathBuf, captures_dir: PathBuf) -> Self {
        Self {
            config: Mutex::new(config),
            config_path,
            hitbox: Mutex::new(Hitbox::default()),
            expanded: AtomicBool::new(false),
            hidden: AtomicBool::new(false),
            vis_notify: (Mutex::new(false), Condvar::new()),
            game_mode: AtomicBool::new(false),
            user_hidden: AtomicBool::new(false),
            fullscreen_hidden: AtomicBool::new(false),
            media: Mutex::new(MediaState::default()),
            media_tx: Mutex::new(None),
            awake: AtomicBool::new(false),
            awake_tx: Mutex::new(None),
            clipboard: Mutex::new(Vec::new()),
            clip_seq: Mutex::new(0),
            clip_ignore_next: AtomicBool::new(false),
            privacy: Mutex::new(PrivacyState::default()),
            shelf: Mutex::new(Vec::new()),
            shelf_seq: Mutex::new(0),
            captures_dir,
            dragging_out: AtomicBool::new(false),
            dragging_in: AtomicBool::new(false),
            ghost_until: Mutex::new(None),
        }
    }
}

/// Temporarily makes the island click-through and translucent for clicking behind it.
pub fn trigger_temp_ghost(state: &SharedState, duration_ms: u64) {
    let clamped = duration_ms.clamp(500, 10_000);
    let mut guard = state.ghost_until.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(Instant::now() + Duration::from_millis(clamped));
}

fn is_temp_ghost_active(state: &SharedState) -> bool {
    let mut guard = state.ghost_until.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(until) = *guard {
        if Instant::now() < until {
            return true;
        }
        *guard = None;
    }
    false
}

/// Applies WS_EX_NOACTIVATE and WS_EX_TOOLWINDOW so clicking never steals keyboard focus.
pub fn apply_noactivate_styles(win: &WebviewWindow) {
    if let Ok(hwnd) = win.hwnd() {
        let hwnd = HWND(hwnd.0);
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let next = ex | (WS_EX_NOACTIVATE.0 as i32) | (WS_EX_TOOLWINDOW.0 as i32);
            SetWindowLongW(hwnd, GWL_EXSTYLE, next);
        }
    }
}

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub name: String,
    pub label: String,
    pub is_primary: bool,
}

fn monitor_key(mon: &tauri::Monitor) -> String {
    mon.name()
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("pos:{},{}", mon.position().x, mon.position().y))
}

/// Enumerates connected displays sorted left-to-right for tray selection.
pub fn list_monitors(win: &WebviewWindow) -> Vec<MonitorInfo> {
    let mut monitors = win.available_monitors().unwrap_or_default();
    let primary = win.primary_monitor().ok().flatten();
    monitors.sort_by_key(|m| (m.position().x, m.position().y));

    monitors
        .into_iter()
        .enumerate()
        .map(|(idx, mon)| {
            let is_primary = primary
                .as_ref()
                .map(|p| p.position() == mon.position() && p.size() == mon.size())
                .unwrap_or(false);
            let size = mon.size();
            MonitorInfo {
                name: monitor_key(&mon),
                label: format!("Monitor {} ({}×{})", idx + 1, size.width, size.height),
                is_primary,
            }
        })
        .collect()
}

/// Resolves the preferred monitor by key, falling back to the primary monitor.
pub fn resolve_target_monitor(
    win: &WebviewWindow,
    preferred_name: Option<&str>,
) -> Option<tauri::Monitor> {
    if let Some(target) = preferred_name {
        if let Ok(monitors) = win.available_monitors() {
            if let Some(found) = monitors.into_iter().find(|m| monitor_key(m) == target) {
                return Some(found);
            }
        }
    }
    win.primary_monitor().ok().flatten()
}

/// Centers the fixed-size window at the top of the selected (or primary) monitor without stealing focus.
pub fn position_top_center(win: &WebviewWindow, state: &SharedState) {
    let preferred = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .monitor_name
        .clone();
    let Some(mon) = resolve_target_monitor(win, preferred.as_deref()) else {
        return;
    };
    let mon_pos = mon.position();
    let mon_size = mon.size();
    let Ok(win_size) = win.outer_size() else {
        return;
    };
    let x = mon_pos.x + (mon_size.width as i32 - win_size.width as i32) / 2;
    let y = mon_pos.y;
    let _ = win.set_position(PhysicalPosition::new(x, y));

    // Re-read outer_size once after moving in case the target monitor uses a different DPI scale.
    if let Ok(updated_size) = win.outer_size() {
        let updated_x = mon_pos.x + (mon_size.width as i32 - updated_size.width as i32) / 2;
        if updated_x != x {
            let _ = win.set_position(PhysicalPosition::new(updated_x, y));
        }
    }

    if let Ok(hwnd) = win.hwnd() {
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd.0),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

/// Configures WebView2 for low idle memory and disables unused browser features.
pub fn configure_webview_low_overhead(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        if let Ok(core) = wv.controller().CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
            if let Ok(settings) = core.Settings() {
                #[cfg(not(debug_assertions))]
                let _ = settings.SetAreDevToolsEnabled(false);
                let _ = settings.SetAreDefaultContextMenusEnabled(false);
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetIsBuiltInErrorPageEnabled(false);
                let _ = settings.SetIsZoomControlEnabled(false);
            }
        }
    });
}

fn suspend_webview(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        if let Ok(core) = wv.controller().CoreWebView2() {
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                let _ = core3.TrySuspend(&handler);
            }
        }
    });
}

fn resume_webview(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        if let Ok(core) = wv.controller().CoreWebView2() {
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let _ = core3.Resume();
            }
        }
    });
}

pub fn set_fullscreen_hidden(app: &AppHandle, state: &SharedState, val: bool) {
    let prev = state.fullscreen_hidden.swap(val, Ordering::Relaxed);
    if prev != val {
        sync_visibility(app, state);
    }
}

pub fn set_user_hidden(app: &AppHandle, state: &SharedState, val: bool) {
    let prev = state.user_hidden.swap(val, Ordering::Relaxed);
    if prev != val {
        sync_visibility(app, state);
    }
}

pub fn toggle_user_hidden(app: &AppHandle, state: &SharedState) -> bool {
    let next = !state.user_hidden.load(Ordering::Relaxed);
    set_user_hidden(app, state, next);
    next
}

pub fn set_game_mode(app: &AppHandle, state: &SharedState, val: bool) {
    let prev = state.game_mode.swap(val, Ordering::Relaxed);
    if prev != val {
        sync_visibility(app, state);
    }
}

/// Shows or hides+suspends the island based on user toggle, game mode, and fullscreen state.
pub fn sync_visibility(app: &AppHandle, state: &SharedState) {
    let should_hide = state.game_mode.load(Ordering::Relaxed)
        || state.user_hidden.load(Ordering::Relaxed)
        || state.fullscreen_hidden.load(Ordering::Relaxed);

    let prev_hidden = state.hidden.swap(should_hide, Ordering::Relaxed);
    if prev_hidden == should_hide {
        return;
    }

    {
        let (lock, cvar) = &state.vis_notify;
        let mut hidden_guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        *hidden_guard = should_hide;
        cvar.notify_all();
    }

    let Some(win) = app.get_webview_window("island") else {
        return;
    };

    if should_hide {
        let _ = app.emit("island://visibility", false);
        let _ = win.set_ignore_cursor_events(true);
        let _ = win.hide();
        suspend_webview(&win);
    } else {
        resume_webview(&win);
        position_top_center(&win, state);
        let _ = win.show();
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                let _ = SetWindowPos(
                    HWND(hwnd.0),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        let _ = app.emit("island://visibility", true);
    }
}

/// Adaptive cursor tracker: 500ms when hidden, 250ms when far, 30ms near the island.
/// Avoids global mouse hooks so games never experience input latency.
pub fn spawn_cursor_tracker(app: AppHandle, state: Arc<SharedState>) {
    std::thread::Builder::new()
        .name("cursor-tracker".to_string())
        .spawn(move || {
            let mut cursor_ignoring = true;
            let mut was_inside = false;
            let mut was_ghost = false;
            let mut drag_origin_outside = false;
            let mut prev_lbutton_down = false;
            let mut last_outside_emit = Instant::now() - Duration::from_secs(1);

            loop {
                if state.hidden.load(Ordering::Relaxed) {
                    if was_inside {
                        was_inside = false;
                        let _ = app.emit("island://hover", false);
                    }
                    if was_ghost {
                        was_ghost = false;
                        let _ = app.emit("island://ghost", false);
                    }
                    cursor_ignoring = true;
                    let (lock, cvar) = &state.vis_notify;
                    let mut hidden_guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while *hidden_guard {
                        hidden_guard = cvar.wait(hidden_guard).unwrap_or_else(|e| e.into_inner());
                    }
                    continue;
                }

                if state.dragging_out.load(Ordering::SeqCst) {
                    cursor_ignoring = true;
                    prev_lbutton_down = true;
                    drag_origin_outside = false;
                    std::thread::sleep(Duration::from_millis(30));
                    continue;
                }

                let Some(win) = app.get_webview_window("island") else {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };

                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_err() {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }

                let Ok(pos) = win.outer_position() else {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                };
                let scale = win.scale_factor().unwrap_or(1.0);
                let rx = (pt.x - pos.x) as f64 / scale;
                let ry = (pt.y - pos.y) as f64 / scale;

                let temp_ghost = is_temp_ghost_active(&state);
                let near = (-60.0..=480.0).contains(&rx) && (-20.0..=300.0).contains(&ry);
                let alt_held = near && unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } < 0;
                let is_ghost = temp_ghost || alt_held;

                if is_ghost != was_ghost {
                    was_ghost = is_ghost;
                    let _ = app.emit("island://ghost", is_ghost);
                }

                if is_ghost {
                    if !cursor_ignoring {
                        let _ = win.set_ignore_cursor_events(true);
                        cursor_ignoring = true;
                    }
                    if was_inside {
                        was_inside = false;
                        let _ = app.emit("island://hover", false);
                    }
                    drag_origin_outside = false;
                    prev_lbutton_down = false;
                    std::thread::sleep(Duration::from_millis(if near { 30 } else { 150 }));
                    continue;
                }

                if !near {
                    if !cursor_ignoring {
                        let _ = win.set_ignore_cursor_events(true);
                        cursor_ignoring = true;
                    }
                    if was_inside {
                        was_inside = false;
                        let _ = app.emit("island://hover", false);
                    }
                    let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
                    let fresh_click = down && !prev_lbutton_down;
                    if fresh_click {
                        drag_origin_outside = true;
                    } else if !down {
                        drag_origin_outside = false;
                    }
                    prev_lbutton_down = down;
                    if state.expanded.load(Ordering::Relaxed)
                        && fresh_click
                        && !state.dragging_in.load(Ordering::Relaxed)
                        && last_outside_emit.elapsed() > Duration::from_millis(180)
                    {
                        last_outside_emit = Instant::now();
                        let _ = app.emit("island://outside-click", ());
                    }
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }

                let hb = *state.hitbox.lock().unwrap_or_else(|e| e.into_inner());
                let is_expanded = state.expanded.load(Ordering::Relaxed);
                let pad = if is_expanded { 4.0 } else { 0.0 };
                let inside = rx >= (hb.left - pad)
                    && rx <= (hb.right + pad)
                    && ry >= (hb.top - pad)
                    && ry <= (hb.bottom + pad);

                let in_drag_zone = rx >= (hb.left - 64.0)
                    && rx <= (hb.right + 64.0)
                    && ry >= 0.0
                    && ry <= (hb.bottom + 46.0);
                let lbutton_down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
                let fresh_click = lbutton_down && !prev_lbutton_down;
                if fresh_click {
                    drag_origin_outside = !inside && !in_drag_zone;
                } else if !lbutton_down {
                    drag_origin_outside = false;
                }
                prev_lbutton_down = lbutton_down;

                let dragging_in = state.dragging_in.load(Ordering::Relaxed);
                // Only disable click-through near the capsule for drags that started outside
                // so real OS/browser drags enter smoothly without opening on plain clicks.
                let drag_approaching =
                    !is_expanded && lbutton_down && drag_origin_outside && in_drag_zone;

                if inside != was_inside {
                    was_inside = inside;
                    let _ = app.emit("island://hover", inside);
                }

                let want_ignore = !(inside || drag_approaching || (dragging_in && lbutton_down));
                if want_ignore != cursor_ignoring {
                    let _ = win.set_ignore_cursor_events(want_ignore);
                    cursor_ignoring = want_ignore;
                }

                if !inside
                    && is_expanded
                    && fresh_click
                    && !dragging_in
                    && last_outside_emit.elapsed() > Duration::from_millis(180)
                {
                    last_outside_emit = Instant::now();
                    let _ = app.emit("island://outside-click", ());
                }

                std::thread::sleep(Duration::from_millis(30));
            }
        })
        .expect("failed to spawn cursor tracker thread");
}
