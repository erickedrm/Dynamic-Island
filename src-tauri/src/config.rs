use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_expand_mode")]
    pub expand_mode: String,
    #[serde(default = "default_peek_mode")]
    pub peek_mode: bool,
    #[serde(default = "default_autostart")]
    pub autostart: bool,
    #[serde(default = "default_shortcut")]
    pub shortcut: String,
    #[serde(default = "default_timer_presets")]
    pub timer_presets: Vec<u32>,
    #[serde(default)]
    pub monitor_name: Option<String>,
}

fn default_expand_mode() -> String {
    "hover".to_string()
}

fn default_peek_mode() -> bool {
    true
}

fn default_autostart() -> bool {
    false
}

fn default_shortcut() -> String {
    "Ctrl+Alt+I".to_string()
}

fn default_timer_presets() -> Vec<u32> {
    vec![5, 15, 25]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            expand_mode: default_expand_mode(),
            peek_mode: default_peek_mode(),
            autostart: default_autostart(),
            shortcut: default_shortcut(),
            timer_presets: default_timer_presets(),
            monitor_name: None,
        }
    }
}

impl AppConfig {
    /// Ensures loaded values stay within valid bounds.
    pub fn sanitize(&mut self) {
        if self.expand_mode != "hover" && self.expand_mode != "click" {
            self.expand_mode = default_expand_mode();
        }
        if self.shortcut.trim().is_empty() {
            self.shortcut = default_shortcut();
        }
        self.timer_presets.retain(|&m| m > 0 && m <= 240);
        if self.timer_presets.is_empty() {
            self.timer_presets = default_timer_presets();
        }
        if let Some(name) = &self.monitor_name {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.len() > 256 {
                self.monitor_name = None;
            } else if trimmed.len() != name.len() {
                self.monitor_name = Some(trimmed.to_string());
            }
        }
    }
}

/// Loads config from disk, falling back to defaults if missing or malformed.
pub fn load_config(path: &Path) -> AppConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return AppConfig::default();
    };
    match serde_json::from_str::<AppConfig>(&raw) {
        Ok(mut cfg) => {
            cfg.sanitize();
            cfg
        }
        Err(_) => AppConfig::default(),
    }
}

/// Persists config atomically via a temporary sibling file.
pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json).map_err(|e| e.to_string())?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp_path, path).map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                e.to_string()
            })?;
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("dynamic_island_test_{name}_{nanos}"))
            .join("config.json")
    }

    #[test]
    fn defaults_match_plan() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.expand_mode, "hover");
        assert!(cfg.peek_mode);
        assert!(!cfg.autostart);
        assert_eq!(cfg.shortcut, "Ctrl+Alt+I");
        assert_eq!(cfg.timer_presets, vec![5, 15, 25]);
        assert_eq!(cfg.monitor_name, None);
    }

    #[test]
    fn roundtrip_save_and_load() {
        let path = temp_config_path("roundtrip");
        let cfg = AppConfig {
            expand_mode: "click".to_string(),
            peek_mode: false,
            autostart: false,
            shortcut: "Ctrl+Alt+D".to_string(),
            timer_presets: vec![10, 20, 30],
            monitor_name: Some("\\\\.\\DISPLAY2".to_string()),
        };
        save_config(&path, &cfg).expect("save should succeed");
        let loaded = load_config(&path);
        assert_eq!(loaded, cfg);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_json_falls_back_to_defaults() {
        let path = temp_config_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ not valid json").unwrap();
        let loaded = load_config(&path);
        assert_eq!(loaded, AppConfig::default());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn invalid_expand_mode_is_sanitized() {
        let path = temp_config_path("sanitize");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"expandMode":"invalid","autostart":false,"shortcut":" ","timerPresets":[],"monitorName":"   "}"#,
        )
        .unwrap();
        let loaded = load_config(&path);
        assert_eq!(loaded.expand_mode, "hover");
        assert!(!loaded.autostart);
        assert_eq!(loaded.shortcut, "Ctrl+Alt+I");
        assert_eq!(loaded.timer_presets, vec![5, 15, 25]);
        assert_eq!(loaded.monitor_name, None);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn overly_long_monitor_name_is_sanitized() {
        let path = temp_config_path("monitor_len");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let long_name = "M".repeat(257);
        fs::write(&path, format!(r#"{{"monitorName":"{long_name}"}}"#)).unwrap();
        let loaded = load_config(&path);
        assert_eq!(loaded.monitor_name, None);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn atomic_overwrite_leaves_no_tmp_file() {
        let path = temp_config_path("overwrite");
        save_config(&path, &AppConfig::default()).expect("first save");
        let updated = AppConfig {
            expand_mode: "click".to_string(),
            ..AppConfig::default()
        };
        save_config(&path, &updated).expect("second save");
        assert_eq!(load_config(&path), updated);
        assert!(!path.with_extension("json.tmp").exists());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
