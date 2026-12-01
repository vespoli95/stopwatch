use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_size: Option<[u32; 2]>,
}

impl AppState {
    pub fn capture(elapsed: Duration, pinned: bool, pinned_size: Option<[u32; 2]>) -> Self {
        Self {
            elapsed_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
            pinned,
            pinned_size,
        }
    }

    pub fn elapsed(&self) -> Duration {
        Duration::from_millis(self.elapsed_ms)
    }
}

pub fn config_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|val| !val.is_empty()) {
            return Ok(PathBuf::from(appdata).join("Stopwatch"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|val| !val.is_empty()) {
            return Ok(PathBuf::from(profile).join(".config").join("stopwatch"));
        }
        return Err("Could not determine the configuration directory.".to_owned());
    }

    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .filter(|val| !val.is_empty())
            .map(|home| {
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("Stopwatch")
            })
            .ok_or_else(|| "Could not determine the configuration directory.".to_owned())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|val| !val.is_empty()) {
            return Ok(PathBuf::from(xdg).join("stopwatch"));
        }
        std::env::var_os("HOME")
            .filter(|val| !val.is_empty())
            .map(|home| PathBuf::from(home).join(".config").join("stopwatch"))
            .ok_or_else(|| "Could not determine the configuration directory.".to_owned())
    }

    #[cfg(not(any(target_os = "windows", unix)))]
    {
        Err("Could not determine the configuration directory.".to_owned())
    }
}

pub fn state_path() -> Result<PathBuf, String> {
    config_dir().map(|dir| dir.join("state.json"))
}

pub fn load_state() -> Result<AppState, String> {
    let path = state_path()?;
    load_state_from(&path)
}

pub fn load_state_from(path: &Path) -> Result<AppState, String> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(AppState::default());
        }
        Err(error) => return Err(format!("Could not read saved stopwatch state: {error}")),
    };

    serde_json::from_str::<AppState>(&contents)
        .map_err(|error| format!("Invalid saved stopwatch state file: {error}"))
}

pub fn save_state_to(path: &Path, state: &AppState) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create settings directory: {error}"))?;
    }

    let json = serde_json::to_string_pretty(state)
        .map_err(|error| format!("Could not serialize stopwatch state: {error}"))?;

    let tmp_path = path.with_extension("json.tmp");
    if let Err(error) = fs::write(&tmp_path, format!("{json}\n")) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Could not save stopwatch state: {error}"));
    }

    if let Err(error) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Could not save stopwatch state: {error}"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{AppState, load_state_from, save_state_to};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let path = std::env::temp_dir().join(format!(
                "stopwatch-state-test-{name}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn state_round_trip_missing_file_partial_json_and_invalid_json() {
        let temp = TempDir::new("roundtrip");
        let path = temp.path.join("nested").join("state.json");

        assert_eq!(load_state_from(&path).unwrap(), AppState::default());

        let state = AppState {
            elapsed_ms: 90_250,
            pinned: true,
            pinned_size: Some([240, 140]),
        };
        save_state_to(&path, &state).unwrap();
        assert_eq!(load_state_from(&path).unwrap(), state);

        fs::write(&path, r#"{"elapsed_ms": 5000}"#).unwrap();
        assert_eq!(
            load_state_from(&path).unwrap(),
            AppState {
                elapsed_ms: 5_000,
                pinned: false,
                pinned_size: None,
            }
        );

        fs::write(&path, r#"{"elapsed_ms": 5000, "pinned": true}"#).unwrap();
        assert_eq!(
            load_state_from(&path).unwrap(),
            AppState {
                elapsed_ms: 5_000,
                pinned: true,
                pinned_size: None,
            }
        );

        fs::write(&path, "{not valid json").unwrap();
        assert!(
            load_state_from(&path)
                .unwrap_err()
                .contains("Invalid saved stopwatch state file")
        );
    }

    #[test]
    fn capture_and_elapsed_round_trip() {
        let elapsed = Duration::from_millis(123_456);
        let state = AppState::capture(elapsed, true, Some([220, 130]));
        assert_eq!(state.elapsed_ms, 123_456);
        assert!(state.pinned);
        assert_eq!(state.pinned_size, Some([220, 130]));
        assert_eq!(state.elapsed(), elapsed);
    }
}
