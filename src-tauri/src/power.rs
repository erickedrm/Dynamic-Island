use crate::window::SharedState;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PowerState {
    pub has_battery: bool,
    pub percent: u8,
    pub charging: bool,
    pub charger_changed: bool,
}

fn read_power_status() -> PowerState {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return PowerState {
            has_battery: false,
            percent: 100,
            charging: true,
            charger_changed: false,
        };
    }

    let has_battery = status.BatteryFlag != 128 && status.BatteryLifePercent != 255;
    let percent = if status.BatteryLifePercent == 255 {
        100
    } else {
        status.BatteryLifePercent.min(100)
    };
    let charging = status.ACLineStatus == 1;

    PowerState {
        has_battery,
        percent,
        charging,
        charger_changed: false,
    }
}

/// Emits initial battery state and exits immediately on desktops without a battery.
pub fn spawn_power_monitor(app: AppHandle, state: Arc<SharedState>) {
    let initial = read_power_status();
    {
        let mut guard = state.power.lock().unwrap_or_else(|e| e.into_inner());
        *guard = initial.clone();
    }
    let _ = app.emit("power://update", &initial);

    if !initial.has_battery {
        return;
    }

    std::thread::Builder::new()
        .name("power-monitor".to_string())
        .spawn(move || {
            let mut prev = initial;
            loop {
                std::thread::sleep(Duration::from_secs(5));
                let mut current = read_power_status();
                if current.percent != prev.percent || current.charging != prev.charging {
                    current.charger_changed = current.charging != prev.charging;
                    {
                        let mut guard = state.power.lock().unwrap_or_else(|e| e.into_inner());
                        *guard = current.clone();
                    }
                    let _ = app.emit("power://update", &current);
                    prev = current;
                }
            }
        })
        .expect("failed to spawn power monitor thread");
}
