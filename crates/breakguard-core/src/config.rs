use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Display language preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    En,
    Ja,
}

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Language::Auto => write!(f, "auto"),
            Language::En => write!(f, "en"),
            Language::Ja => write!(f, "ja"),
        }
    }
}

impl std::str::FromStr for Language {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Language::Auto),
            "en" | "en-us" | "en-gb" => Ok(Language::En),
            "ja" | "ja-jp" => Ok(Language::Ja),
            other => Err(ConfigError::InvalidLanguage(other.to_string())),
        }
    }
}

/// A managed OS user account tracked by SID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedUser {
    pub sid: String,
    pub username: String,
}

/// Persistent breakguard configuration stored as TOML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub active_minutes: u32,
    pub break_minutes: u32,
    pub overlay_seconds: u32,
    pub warn_minutes: Vec<u32>,
    pub language: Language,
    pub managed_users: Vec<ManagedUser>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active_minutes: 20,
            break_minutes: 10,
            overlay_seconds: 7,
            warn_minutes: vec![3, 1],
            language: Language::Auto,
            managed_users: Vec::new(),
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("active_minutes must be at least 1")]
    InvalidActiveMinutes,
    #[error("break_minutes must be at least 1")]
    InvalidBreakMinutes,
    #[error("overlay_seconds must be at least 1")]
    InvalidOverlaySeconds,
    #[error("invalid language value: {0} (expected auto, en, or ja)")]
    InvalidLanguage(String),
    #[error("failed to parse config TOML: {0}")]
    TomlParse(#[from] toml::de::Error),
    #[error("failed to serialize config TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
}

impl Config {
    /// Parses and validates a TOML configuration string.
    pub fn from_toml_str(raw: &str) -> Result<Self, ConfigError> {
        let mut cfg: Self = toml::from_str(raw)?;
        cfg.normalize_and_validate()?;
        Ok(cfg)
    }

    /// Serializes the configuration to a formatted TOML string.
    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Validates bounds and normalizes `warn_minutes` (sorted descending, deduplicated, strictly < `active_minutes`).
    pub fn normalize_and_validate(&mut self) -> Result<(), ConfigError> {
        if self.active_minutes == 0 {
            return Err(ConfigError::InvalidActiveMinutes);
        }
        if self.break_minutes == 0 {
            return Err(ConfigError::InvalidBreakMinutes);
        }
        if self.overlay_seconds == 0 {
            return Err(ConfigError::InvalidOverlaySeconds);
        }
        self.warn_minutes
            .retain(|&m| m > 0 && m < self.active_minutes);
        self.warn_minutes.sort_unstable_by(|a, b| b.cmp(a));
        self.warn_minutes.dedup();
        Ok(())
    }

    /// Active duration in seconds.
    pub fn active_secs(&self) -> i64 {
        i64::from(self.active_minutes) * 60
    }

    /// Break duration in seconds.
    pub fn break_secs(&self) -> i64 {
        i64::from(self.break_minutes) * 60
    }

    /// Adds or updates a managed user by SID. Returns `true` if newly inserted.
    pub fn upsert_user(&mut self, user: ManagedUser) -> bool {
        if let Some(existing) = self
            .managed_users
            .iter_mut()
            .find(|u| u.sid.eq_ignore_ascii_case(&user.sid))
        {
            existing.username = user.username;
            false
        } else {
            self.managed_users.push(user);
            true
        }
    }

    /// Removes a managed user by SID or case-insensitive username. Returns removed user if found.
    pub fn remove_user(&mut self, target: &str) -> Option<ManagedUser> {
        let pos = self.managed_users.iter().position(|u| {
            u.sid.eq_ignore_ascii_case(target) || u.username.eq_ignore_ascii_case(target)
        })?;
        Some(self.managed_users.remove(pos))
    }

    /// Looks up a managed user by SID.
    pub fn find_by_sid(&self, sid: &str) -> Option<&ManagedUser> {
        self.managed_users
            .iter()
            .find(|u| u.sid.eq_ignore_ascii_case(sid))
    }

    /// Returns `true` if the SID is configured as a managed user.
    pub fn is_managed_sid(&self, sid: &str) -> bool {
        self.find_by_sid(sid).is_some()
    }
}
