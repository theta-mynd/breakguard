use std::path::PathBuf;

/// OS-independent snapshot of a logged-on user session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub session_id: u32,
    pub sid: String,
    pub unlocked: bool,
}

/// Platform-specific filesystem locations for binaries, configuration, state, and logs.
pub trait PlatformPaths {
    fn install_dir(&self) -> PathBuf;
    fn config_path(&self) -> PathBuf;
    fn state_path(&self) -> PathBuf;
    fn log_dir(&self) -> PathBuf;
}
