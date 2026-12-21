use crate::window::{set_fullscreen_hidden, SharedState};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, IsIconic, IsWindowVisible,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

/// Returns true if a window rectangle covers the entire monitor bounds.
pub fn rect_covers_monitor(win: Rect, mon: Rect) -> bool {
    if win.right <= win.left || win.bottom <= win.top {
        return false;
    }
    if mon.right <= mon.left || mon.bottom <= mon.top {
        return false;
    }
    win.left <= mon.left && win.top <= mon.top && win.right >= mon.right && win.bottom >= mon.bottom
}

/// Windows desktop and taskbar classes should never count as fullscreen apps.
pub fn is_ignored_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

/// Hides the island only when fullscreen activity is on the same monitor as the island.
pub fn should_hide_for_fullscreen(
    quns_busy: bool,
    fg_covers_monitor: bool,
    same_monitor: bool,
) -> bool {
    same_monitor && (quns_busy || fg_covers_monitor)
}

fn is_d3d_or_presentation_busy() -> bool {
    let Ok(state) = (unsafe { SHQueryUserNotificationState() }) else {
        return false;
    };
    state == QUNS_BUSY || state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE
}

fn detect_fullscreen_on_island_monitor(own_hwnd: isize) -> bool {
    unsafe {
        let quns_busy = is_d3d_or_presentation_busy();
        let fg: HWND = GetForegroundWindow();
        if fg.is_invalid() {
            return should_hide_for_fullscreen(quns_busy, false, true);
        }
        if fg.0 as isize == own_hwnd {
            return false;
        }
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }

        let mut class_buf = [0u16; 128];
        let len = GetClassNameW(fg, &mut class_buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if is_ignored_shell_class(&class_name) {
                return false;
            }
        }

        let fg_hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        if fg_hmon.is_invalid() {
            return false;
        }

        let same_monitor = if own_hwnd == 0 {
            true
        } else {
            let island_hmon = MonitorFromWindow(
                HWND(own_hwnd as *mut std::ffi::c_void),
                MONITOR_DEFAULTTOPRIMARY,
            );
            island_hmon.is_invalid() || fg_hmon == island_hmon
        };
        if !same_monitor {
            return false;
        }

        let mut win_rect = RECT::default();
        if GetWindowRect(fg, &mut win_rect).is_err() {
            return should_hide_for_fullscreen(quns_busy, false, same_monitor);
        }

        let mut mon_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(fg_hmon, &mut mon_info).as_bool() {
            return should_hide_for_fullscreen(quns_busy, false, same_monitor);
        }

        let fg_covers = rect_covers_monitor(win_rect.into(), mon_info.rcMonitor.into());
        should_hide_for_fullscreen(quns_busy, fg_covers, same_monitor)
    }
}

/// Polls every 2 seconds to detect exclusive fullscreen, borderless games, and video fullscreen.
pub fn spawn_fullscreen_detector(app: AppHandle, state: Arc<SharedState>, own_hwnd: isize) {
    std::thread::Builder::new()
        .name("fullscreen-detector".to_string())
        .spawn(move || loop {
            if state.user_hidden.load(Ordering::Relaxed) || state.game_mode.load(Ordering::Relaxed)
            {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
            let busy = detect_fullscreen_on_island_monitor(own_hwnd);
            set_fullscreen_hidden(&app, &state, busy);
            std::thread::sleep(Duration::from_secs(2));
        })
        .expect("failed to spawn fullscreen detector thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON_1080P: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn exact_monitor_cover_is_fullscreen() {
        assert!(rect_covers_monitor(MON_1080P, MON_1080P));
    }

    #[test]
    fn oversized_borderless_window_is_fullscreen() {
        let win = Rect {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1088,
        };
        assert!(rect_covers_monitor(win, MON_1080P));
    }

    #[test]
    fn maximized_window_leaving_taskbar_is_not_fullscreen() {
        let win = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        assert!(!rect_covers_monitor(win, MON_1080P));
    }

    #[test]
    fn partial_window_is_not_fullscreen() {
        let win = Rect {
            left: 100,
            top: 100,
            right: 1200,
            bottom: 800,
        };
        assert!(!rect_covers_monitor(win, MON_1080P));
    }

    #[test]
    fn negative_multimonitor_coords_work() {
        let left_mon = Rect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert!(rect_covers_monitor(left_mon, left_mon));
    }

    #[test]
    fn shell_classes_are_ignored() {
        assert!(is_ignored_shell_class("Progman"));
        assert!(is_ignored_shell_class("WorkerW"));
        assert!(is_ignored_shell_class("Shell_TrayWnd"));
        assert!(is_ignored_shell_class("Shell_SecondaryTrayWnd"));
        assert!(!is_ignored_shell_class("Chrome_WidgetWin_1"));
    }

    #[test]
    fn fullscreen_only_hides_on_same_monitor() {
        assert!(should_hide_for_fullscreen(true, false, true));
        assert!(should_hide_for_fullscreen(false, true, true));
        assert!(!should_hide_for_fullscreen(false, false, true));
        assert!(!should_hide_for_fullscreen(true, true, false));
        assert!(!should_hide_for_fullscreen(true, false, false));
        assert!(!should_hide_for_fullscreen(false, true, false));
    }
}
