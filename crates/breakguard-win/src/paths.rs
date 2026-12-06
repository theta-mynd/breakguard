use breakguard_core::{Config, StateStore};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
use windows::core::HSTRING;

pub const SERVICE_NAME: &str = "BreakGuard";
pub const SERVICE_DISPLAY_NAME: &str = "BreakGuard Screen-Time Enforcer";
pub const SERVICE_DESCRIPTION: &str =
    "Enforces active/break screen-lock cycles for designated non-administrator accounts.";

pub const INSTALL_DIR: &str = r"C:\Program Files\breakguard";
pub const INSTALL_EXE: &str = r"C:\Program Files\breakguard\breakguard.exe";
pub const DATA_DIR: &str = r"C:\ProgramData\breakguard";
pub const CONFIG_PATH: &str = r"C:\ProgramData\breakguard\config.toml";
pub const STATE_PATH: &str = r"C:\ProgramData\breakguard\state.json";
pub const LOG_DIR: &str = r"C:\ProgramData\breakguard\logs";
pub const LOG_PATH: &str = r"C:\ProgramData\breakguard\logs\breakguard.log";

const MAX_LOG_BYTES: u64 = 1_048_576; // 1 MiB

#[derive(Debug, Error)]
pub enum WinError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Windows API error: {0}")]
    Win32(#[from] windows::core::Error),
    #[error("configuration error: {0}")]
    Config(#[from] breakguard_core::ConfigError),
    #[error("state serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("service control error: {0}")]
    Service(#[from] windows_service::Error),
    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, WinError>;

/// Writes bytes atomically to `path` via a sibling temporary file and `MoveFileExW`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("breakguard.tmp");
    let tmp_path: PathBuf = path.with_file_name(format!(".{file_name}.{pid}.tmp"));

    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    let src = HSTRING::from(tmp_path.as_os_str());
    let dst = HSTRING::from(path.as_os_str());
    unsafe {
        MoveFileExW(&src, &dst, MOVEFILE_REPLACE_EXISTING)?;
    }
    Ok(())
}

pub fn load_config(path: &Path) -> Result<Config> {
    if !path.exists() {
        return Ok(Config::default());
    }
    let raw = fs::read_to_string(path)?;
    Ok(Config::from_toml_str(&raw)?)
}

pub fn save_config(path: &Path, config: &Config) -> Result<()> {
    let mut normalized = config.clone();
    normalized.normalize_and_validate()?;
    let toml_str = normalized.to_toml_string()?;
    write_atomic(path, toml_str.as_bytes())
}

pub fn load_state(path: &Path) -> Result<StateStore> {
    if !path.exists() {
        return Ok(StateStore::default());
    }
    let raw = fs::read_to_string(path)?;
    Ok(StateStore::from_json_str(&raw)?)
}

pub fn save_state(path: &Path, state: &StateStore) -> Result<()> {
    let json = state.to_json_pretty()?;
    write_atomic(path, json.as_bytes())
}

/// Appends a timestamped log line, rotating once size exceeds 1 MiB.
pub fn append_log(message: &str) {
    let log_path = Path::new(LOG_PATH);
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(log_path)
        && meta.len() >= MAX_LOG_BYTES
    {
        let rotated = Path::new(LOG_DIR).join("breakguard.log.old");
        let _ = fs::remove_file(&rotated);
        let _ = fs::rename(log_path, rotated);
    }
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S %:z");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "[{ts}] {message}");
    }
}
