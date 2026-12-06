use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const STATE_VERSION: u32 = 1;
const REBOOT_OFFLINE_THRESHOLD_SECS: i64 = 30;

/// Current enforcement phase for a managed user.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    Active {
        lock_at_epoch: i64,
        warned_minutes: Vec<u32>,
    },
    Paused {
        remaining_secs: i64,
        paused_at_epoch: i64,
    },
    Break {
        break_until_epoch: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    SessionStart,
    PreLockWarning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationEvent {
    pub seq: u64,
    pub kind: NotificationKind,
    pub lock_at_epoch: i64,
    pub remaining_minutes: u32,
    pub created_at_epoch: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserState {
    pub sid: String,
    pub username: String,
    pub phase: Phase,
    pub last_seen_epoch: i64,
    pub last_notification: Option<NotificationEvent>,
}

/// Persisted timer state across all managed users.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateStore {
    pub version: u32,
    pub next_notification_seq: u64,
    pub users: BTreeMap<String, UserState>,
}

impl Default for StateStore {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            next_notification_seq: 1,
            users: BTreeMap::new(),
        }
    }
}

/// Side-effect actions emitted by the pure state machine for the platform backend to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateAction {
    NotifySessionStart {
        sid: String,
        lock_at_epoch: i64,
        remaining_minutes: u32,
    },
    NotifyPreLockWarning {
        sid: String,
        lock_at_epoch: i64,
        remaining_minutes: u32,
    },
    LockSessionNow {
        sid: String,
    },
    ShowBreakOverlay {
        sid: String,
        break_until_epoch: i64,
        overlay_seconds: u32,
    },
}

fn remaining_minutes_ceil(remaining_secs: i64) -> u32 {
    if remaining_secs <= 0 {
        0
    } else {
        ((remaining_secs + 59) / 60) as u32
    }
}

impl StateStore {
    pub fn from_json_str(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_notification_seq.max(1);
        self.next_notification_seq = seq + 1;
        seq
    }

    fn ensure_managed_user(&mut self, config: &Config, sid: &str, now: i64) -> Option<String> {
        let managed = config.find_by_sid(sid)?;
        let key = managed.sid.clone();
        self.users
            .entry(key.clone())
            .and_modify(|u| u.username = managed.username.clone())
            .or_insert_with(|| UserState {
                sid: managed.sid.clone(),
                username: managed.username.clone(),
                phase: Phase::Idle,
                last_seen_epoch: now,
                last_notification: None,
            });
        Some(key)
    }

    fn record_notification(
        &mut self,
        key: &str,
        kind: NotificationKind,
        lock_at_epoch: i64,
        remaining_minutes: u32,
        now: i64,
    ) {
        let seq = self.alloc_seq();
        if let Some(user) = self.users.get_mut(key) {
            user.last_notification = Some(NotificationEvent {
                seq,
                kind,
                lock_at_epoch,
                remaining_minutes,
                created_at_epoch: now,
            });
        }
    }

    fn start_fresh_active(
        &mut self,
        config: &Config,
        key: &str,
        now: i64,
        actions: &mut Vec<StateAction>,
    ) {
        let lock_at_epoch = now + config.active_secs();
        if let Some(user) = self.users.get_mut(key) {
            user.phase = Phase::Active {
                lock_at_epoch,
                warned_minutes: Vec::new(),
            };
            user.last_seen_epoch = now;
        }
        self.record_notification(
            key,
            NotificationKind::SessionStart,
            lock_at_epoch,
            config.active_minutes,
            now,
        );
        actions.push(StateAction::NotifySessionStart {
            sid: key.to_string(),
            lock_at_epoch,
            remaining_minutes: config.active_minutes,
        });
    }

    fn pause_user(&mut self, config: &Config, key: &str, at_epoch: i64) {
        let break_secs = config.break_secs();
        let Some(user) = self.users.get_mut(key) else {
            return;
        };
        if let Phase::Active { lock_at_epoch, .. } = user.phase {
            let remaining_secs = (lock_at_epoch - at_epoch).max(0);
            if remaining_secs == 0 {
                user.phase = Phase::Break {
                    break_until_epoch: at_epoch + break_secs,
                };
            } else {
                user.phase = Phase::Paused {
                    remaining_secs,
                    paused_at_epoch: at_epoch,
                };
            }
            user.last_seen_epoch = at_epoch;
        }
    }

    /// Reconciles persisted state after service startup or system reboot, then processes any
    /// managed sessions that are currently unlocked.
    pub fn reconcile_on_startup(
        &mut self,
        config: &Config,
        now: i64,
        unlocked_sids: &[String],
    ) -> Vec<StateAction> {
        let break_secs = config.break_secs();
        for user in config.managed_users.iter() {
            self.ensure_managed_user(config, &user.sid, now);
        }

        let keys: Vec<String> = self.users.keys().cloned().collect();
        for key in keys {
            if !config.is_managed_sid(&key) {
                continue;
            }
            let Some(user) = self.users.get_mut(&key) else {
                continue;
            };
            match user.phase {
                Phase::Break { break_until_epoch } => {
                    if now >= break_until_epoch {
                        user.phase = Phase::Idle;
                    }
                    user.last_seen_epoch = now;
                }
                Phase::Active { lock_at_epoch, .. } => {
                    let offline_secs = (now - user.last_seen_epoch).max(0);
                    if offline_secs >= break_secs {
                        user.phase = Phase::Idle;
                        user.last_seen_epoch = now;
                    } else if offline_secs >= REBOOT_OFFLINE_THRESHOLD_SECS {
                        let remaining_secs = (lock_at_epoch - user.last_seen_epoch).max(0);
                        if remaining_secs == 0 {
                            let break_until = user.last_seen_epoch + break_secs;
                            if now >= break_until {
                                user.phase = Phase::Idle;
                            } else {
                                user.phase = Phase::Break {
                                    break_until_epoch: break_until,
                                };
                            }
                        } else {
                            user.phase = Phase::Paused {
                                remaining_secs,
                                paused_at_epoch: user.last_seen_epoch,
                            };
                        }
                        user.last_seen_epoch = now;
                    }
                }
                Phase::Paused {
                    paused_at_epoch, ..
                } => {
                    if (now - paused_at_epoch).max(0) >= break_secs {
                        user.phase = Phase::Idle;
                    }
                    user.last_seen_epoch = now;
                }
                Phase::Idle => {
                    user.last_seen_epoch = now;
                }
            }
        }

        let mut actions = Vec::new();
        for sid in unlocked_sids {
            actions.extend(self.on_sign_in_or_unlock(config, sid, now));
        }
        actions
    }

    /// Handles a user logon or session unlock event.
    pub fn on_sign_in_or_unlock(
        &mut self,
        config: &Config,
        sid: &str,
        now: i64,
    ) -> Vec<StateAction> {
        let mut actions = Vec::new();
        let Some(key) = self.ensure_managed_user(config, sid, now) else {
            return actions;
        };

        let break_secs = config.break_secs();
        let phase = self.users[&key].phase.clone();

        match phase {
            Phase::Idle => {
                self.start_fresh_active(config, &key, now, &mut actions);
            }
            Phase::Paused {
                remaining_secs,
                paused_at_epoch,
            } => {
                if (now - paused_at_epoch).max(0) >= break_secs {
                    self.start_fresh_active(config, &key, now, &mut actions);
                } else if remaining_secs <= 0 {
                    let break_until_epoch = now + break_secs;
                    if let Some(user) = self.users.get_mut(&key) {
                        user.phase = Phase::Break { break_until_epoch };
                        user.last_seen_epoch = now;
                    }
                    actions.push(StateAction::ShowBreakOverlay {
                        sid: key,
                        break_until_epoch,
                        overlay_seconds: config.overlay_seconds,
                    });
                } else {
                    let lock_at_epoch = now + remaining_secs;
                    let already_warned: Vec<u32> = config
                        .warn_minutes
                        .iter()
                        .copied()
                        .filter(|&w| remaining_secs <= i64::from(w) * 60)
                        .collect();
                    let rem_mins = remaining_minutes_ceil(remaining_secs);
                    if let Some(user) = self.users.get_mut(&key) {
                        user.phase = Phase::Active {
                            lock_at_epoch,
                            warned_minutes: already_warned,
                        };
                        user.last_seen_epoch = now;
                    }
                    self.record_notification(
                        &key,
                        NotificationKind::SessionStart,
                        lock_at_epoch,
                        rem_mins,
                        now,
                    );
                    actions.push(StateAction::NotifySessionStart {
                        sid: key,
                        lock_at_epoch,
                        remaining_minutes: rem_mins,
                    });
                }
            }
            Phase::Break { break_until_epoch } => {
                if now >= break_until_epoch {
                    self.start_fresh_active(config, &key, now, &mut actions);
                } else {
                    if let Some(user) = self.users.get_mut(&key) {
                        user.last_seen_epoch = now;
                    }
                    actions.push(StateAction::ShowBreakOverlay {
                        sid: key,
                        break_until_epoch,
                        overlay_seconds: config.overlay_seconds,
                    });
                }
            }
            Phase::Active { lock_at_epoch, .. } => {
                if now >= lock_at_epoch {
                    let break_until_epoch = lock_at_epoch + break_secs;
                    if now >= break_until_epoch {
                        self.start_fresh_active(config, &key, now, &mut actions);
                    } else {
                        if let Some(user) = self.users.get_mut(&key) {
                            user.phase = Phase::Break { break_until_epoch };
                            user.last_seen_epoch = now;
                        }
                        actions.push(StateAction::ShowBreakOverlay {
                            sid: key,
                            break_until_epoch,
                            overlay_seconds: config.overlay_seconds,
                        });
                    }
                } else {
                    let rem_mins = remaining_minutes_ceil(lock_at_epoch - now);
                    if let Some(user) = self.users.get_mut(&key) {
                        user.last_seen_epoch = now;
                    }
                    self.record_notification(
                        &key,
                        NotificationKind::SessionStart,
                        lock_at_epoch,
                        rem_mins,
                        now,
                    );
                    actions.push(StateAction::NotifySessionStart {
                        sid: key,
                        lock_at_epoch,
                        remaining_minutes: rem_mins,
                    });
                }
            }
        }

        actions
    }

    /// Handles a session lock or user logoff event.
    pub fn on_lock_or_sign_out(&mut self, config: &Config, sid: &str, now: i64) {
        let Some(key) = self.ensure_managed_user(config, sid, now) else {
            return;
        };
        self.pause_user(config, &key, now);
    }

    /// Periodic 1-second tick advancing active budgets, warnings, break expirations, and safety checks.
    pub fn on_tick(
        &mut self,
        config: &Config,
        now: i64,
        unlocked_sids: &[String],
        overlay_active_sids: &[String],
    ) -> Vec<StateAction> {
        let mut actions = Vec::new();
        for user in &config.managed_users {
            self.ensure_managed_user(config, &user.sid, now);
        }

        let is_unlocked = |sid: &str| unlocked_sids.iter().any(|s| s.eq_ignore_ascii_case(sid));
        let has_overlay = |sid: &str| {
            overlay_active_sids
                .iter()
                .any(|s| s.eq_ignore_ascii_case(sid))
        };

        let break_secs = config.break_secs();
        let keys: Vec<String> = self.users.keys().cloned().collect();

        for key in keys {
            if !config.is_managed_sid(&key) {
                continue;
            }
            let unlocked = is_unlocked(&key);
            let phase = self.users[&key].phase.clone();

            if unlocked {
                match phase {
                    Phase::Idle => {
                        self.start_fresh_active(config, &key, now, &mut actions);
                    }
                    Phase::Paused { .. } => {
                        actions.extend(self.on_sign_in_or_unlock(config, &key, now));
                    }
                    Phase::Break { break_until_epoch } => {
                        if now >= break_until_epoch {
                            self.start_fresh_active(config, &key, now, &mut actions);
                        } else if !has_overlay(&key) {
                            actions.push(StateAction::ShowBreakOverlay {
                                sid: key.clone(),
                                break_until_epoch,
                                overlay_seconds: config.overlay_seconds,
                            });
                        }
                    }
                    Phase::Active {
                        lock_at_epoch,
                        mut warned_minutes,
                    } => {
                        if now >= lock_at_epoch {
                            let break_until_epoch = now + break_secs;
                            if let Some(user) = self.users.get_mut(&key) {
                                user.phase = Phase::Break { break_until_epoch };
                                user.last_seen_epoch = now;
                            }
                            actions.push(StateAction::LockSessionNow { sid: key.clone() });
                        } else {
                            let mut newly_warned = Vec::new();
                            for &warn_min in &config.warn_minutes {
                                let threshold = lock_at_epoch - i64::from(warn_min) * 60;
                                if now >= threshold && !warned_minutes.contains(&warn_min) {
                                    warned_minutes.push(warn_min);
                                    newly_warned.push(warn_min);
                                }
                            }
                            if let Some(user) = self.users.get_mut(&key) {
                                user.phase = Phase::Active {
                                    lock_at_epoch,
                                    warned_minutes,
                                };
                                user.last_seen_epoch = now;
                            }
                            for warn_min in newly_warned {
                                self.record_notification(
                                    &key,
                                    NotificationKind::PreLockWarning,
                                    lock_at_epoch,
                                    warn_min,
                                    now,
                                );
                                actions.push(StateAction::NotifyPreLockWarning {
                                    sid: key.clone(),
                                    lock_at_epoch,
                                    remaining_minutes: warn_min,
                                });
                            }
                        }
                    }
                }
            } else {
                match phase {
                    Phase::Active { .. } => {
                        self.pause_user(config, &key, now);
                    }
                    Phase::Paused {
                        paused_at_epoch, ..
                    } => {
                        if (now - paused_at_epoch).max(0) >= break_secs
                            && let Some(user) = self.users.get_mut(&key)
                        {
                            user.phase = Phase::Idle;
                        }
                    }
                    Phase::Break { break_until_epoch } => {
                        if now >= break_until_epoch
                            && let Some(user) = self.users.get_mut(&key)
                        {
                            user.phase = Phase::Idle;
                        }
                    }
                    Phase::Idle => {}
                }
            }
        }

        actions
    }

    /// Resets a specific managed user back to `Idle` (or all users when `target` is `None`).
    pub fn reset_user(&mut self, target: Option<&str>, now: i64) -> usize {
        let mut count = 0;
        for user in self.users.values_mut() {
            let matches = match target {
                None => true,
                Some(t) => {
                    user.sid.eq_ignore_ascii_case(t) || user.username.eq_ignore_ascii_case(t)
                }
            };
            if matches {
                user.phase = Phase::Idle;
                user.last_seen_epoch = now;
                user.last_notification = None;
                count += 1;
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Language, ManagedUser};

    const CHILD_SID: &str = "S-1-5-21-1000-2000-3000-1001";

    fn sample_config() -> Config {
        Config {
            active_minutes: 20,
            break_minutes: 10,
            overlay_seconds: 7,
            warn_minutes: vec![3, 1],
            language: Language::Auto,
            managed_users: vec![ManagedUser {
                sid: CHILD_SID.to_string(),
                username: "child".to_string(),
            }],
        }
    }

    #[test]
    fn full_cycle_warnings_lock_break_and_resume() {
        let cfg = sample_config();
        let mut store = StateStore::default();
        let t0 = 1_796_500_000;

        // Sign in -> 20 min active
        let actions = store.on_sign_in_or_unlock(&cfg, CHILD_SID, t0);
        assert_eq!(
            actions,
            vec![StateAction::NotifySessionStart {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t0 + 1200,
                remaining_minutes: 20,
            }]
        );

        // At +17 min (3 min remaining) -> 3 min warning fires once
        let actions = store.on_tick(&cfg, t0 + 17 * 60, &[CHILD_SID.to_string()], &[]);
        assert_eq!(
            actions,
            vec![StateAction::NotifyPreLockWarning {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t0 + 1200,
                remaining_minutes: 3,
            }]
        );
        // Next second does not re-fire 3 min warning
        let actions = store.on_tick(&cfg, t0 + 17 * 60 + 1, &[CHILD_SID.to_string()], &[]);
        assert!(actions.is_empty());

        // At +19 min (1 min remaining) -> 1 min warning fires once
        let actions = store.on_tick(&cfg, t0 + 19 * 60, &[CHILD_SID.to_string()], &[]);
        assert_eq!(
            actions,
            vec![StateAction::NotifyPreLockWarning {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t0 + 1200,
                remaining_minutes: 1,
            }]
        );

        // At +20 min -> Break starts and LockSessionNow is emitted
        let actions = store.on_tick(&cfg, t0 + 20 * 60, &[CHILD_SID.to_string()], &[]);
        assert_eq!(
            actions,
            vec![StateAction::LockSessionNow {
                sid: CHILD_SID.to_string()
            }]
        );
        assert_eq!(
            store.users[CHILD_SID].phase,
            Phase::Break {
                break_until_epoch: t0 + 20 * 60 + 10 * 60
            }
        );

        // Re-sign in 2 minutes into break -> ShowBreakOverlay, break_until_epoch unchanged
        let actions = store.on_sign_in_or_unlock(&cfg, CHILD_SID, t0 + 22 * 60);
        assert_eq!(
            actions,
            vec![StateAction::ShowBreakOverlay {
                sid: CHILD_SID.to_string(),
                break_until_epoch: t0 + 30 * 60,
                overlay_seconds: 7,
            }]
        );

        // Sign in right after 10 min break -> fresh 20 min Active
        let actions = store.on_sign_in_or_unlock(&cfg, CHILD_SID, t0 + 30 * 60);
        assert_eq!(
            actions,
            vec![StateAction::NotifySessionStart {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t0 + 30 * 60 + 1200,
                remaining_minutes: 20,
            }]
        );
    }

    #[test]
    fn short_lock_pauses_and_resumes_remaining_budget_long_lock_resets() {
        let cfg = sample_config();
        let mut store = StateStore::default();
        let t0 = 1_796_500_000;

        store.on_sign_in_or_unlock(&cfg, CHILD_SID, t0);
        // Lock after 5 minutes of usage (15 minutes left)
        store.on_lock_or_sign_out(&cfg, CHILD_SID, t0 + 300);
        assert_eq!(
            store.users[CHILD_SID].phase,
            Phase::Paused {
                remaining_secs: 900,
                paused_at_epoch: t0 + 300,
            }
        );

        // Unlock after 5 minutes (< 10 min break) -> resume remaining 15 minutes
        let t_resume = t0 + 600;
        let actions = store.on_sign_in_or_unlock(&cfg, CHILD_SID, t_resume);
        assert_eq!(
            actions,
            vec![StateAction::NotifySessionStart {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t_resume + 900,
                remaining_minutes: 15,
            }]
        );

        // Lock again after 1 more minute, wait full 10 minutes -> fresh 20 min
        store.on_lock_or_sign_out(&cfg, CHILD_SID, t_resume + 60);
        let t_after_break = t_resume + 60 + 600;
        let actions = store.on_sign_in_or_unlock(&cfg, CHILD_SID, t_after_break);
        assert_eq!(
            actions,
            vec![StateAction::NotifySessionStart {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t_after_break + 1200,
                remaining_minutes: 20,
            }]
        );
    }

    #[test]
    fn reboot_during_break_preserves_break_and_short_reboot_preserves_remaining() {
        let cfg = sample_config();
        let mut store = StateStore::default();
        let t0 = 1_796_500_000;

        // Persist Break phase and simulate reboot 3 min later
        store.on_sign_in_or_unlock(&cfg, CHILD_SID, t0);
        store.on_tick(&cfg, t0 + 1200, &[CHILD_SID.to_string()], &[]);
        let actions = store.reconcile_on_startup(&cfg, t0 + 1380, &[CHILD_SID.to_string()]);
        assert_eq!(
            actions,
            vec![StateAction::ShowBreakOverlay {
                sid: CHILD_SID.to_string(),
                break_until_epoch: t0 + 1800,
                overlay_seconds: 7,
            }]
        );

        // Short 2-min reboot during Active preserves remaining budget
        let mut store2 = StateStore::default();
        store2.on_sign_in_or_unlock(&cfg, CHILD_SID, t0);
        store2.on_tick(&cfg, t0 + 600, &[CHILD_SID.to_string()], &[]);
        let actions2 = store2.reconcile_on_startup(&cfg, t0 + 720, &[CHILD_SID.to_string()]);
        assert_eq!(
            actions2,
            vec![StateAction::NotifySessionStart {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t0 + 720 + 600,
                remaining_minutes: 10,
            }]
        );

        // Long 15-min power-off during Active resets to fresh 20 min
        let mut store3 = StateStore::default();
        store3.on_sign_in_or_unlock(&cfg, CHILD_SID, t0);
        store3.on_tick(&cfg, t0 + 600, &[CHILD_SID.to_string()], &[]);
        let actions3 = store3.reconcile_on_startup(&cfg, t0 + 1500, &[CHILD_SID.to_string()]);
        assert_eq!(
            actions3,
            vec![StateAction::NotifySessionStart {
                sid: CHILD_SID.to_string(),
                lock_at_epoch: t0 + 1500 + 1200,
                remaining_minutes: 20,
            }]
        );
    }

    #[test]
    fn config_roundtrip_and_user_management() {
        let mut cfg = sample_config();
        let toml_str = cfg.to_toml_string().unwrap();
        let parsed = Config::from_toml_str(&toml_str).unwrap();
        assert_eq!(cfg, parsed);

        assert!(cfg.is_managed_sid(CHILD_SID));
        assert!(cfg.remove_user("child").is_some());
        assert!(!cfg.is_managed_sid(CHILD_SID));
    }
}
