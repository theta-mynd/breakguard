use crate::config::Language;
use chrono::{DateTime, FixedOffset, Local, Timelike};

/// Concrete resolved UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedLanguage {
    En,
    Ja,
}

impl ResolvedLanguage {
    /// Resolves a configured `Language` preference using an OS-detected fallback.
    pub fn resolve(configured: Language, os_detected: ResolvedLanguage) -> Self {
        match configured {
            Language::Auto => os_detected,
            Language::En => ResolvedLanguage::En,
            Language::Ja => ResolvedLanguage::Ja,
        }
    }
}

/// Formats a Unix epoch timestamp (seconds) as `HH:mm` using the supplied fixed offset.
///
/// When `round_up` is `true` and seconds > 0, rounds up to the next minute so break-end
/// messages never display an earlier minute than the actual unlock timestamp.
pub fn format_hhmm_with_offset(epoch: i64, offset: FixedOffset, round_up: bool) -> String {
    let Some(dt_utc) = DateTime::from_timestamp(epoch, 0) else {
        return "--:--".to_string();
    };
    let mut local_dt = dt_utc.with_timezone(&offset);
    if round_up && local_dt.second() > 0 {
        let add_secs = i64::from(60 - local_dt.second());
        if let Some(rounded) = DateTime::from_timestamp(epoch + add_secs, 0) {
            local_dt = rounded.with_timezone(&offset);
        }
    }
    local_dt.format("%H:%M").to_string()
}

/// Formats a Unix epoch timestamp (seconds) as `HH:mm` in the OS local timezone.
pub fn format_local_hhmm(epoch: i64, round_up: bool) -> String {
    let offset = *Local::now().offset();
    format_hhmm_with_offset(epoch, offset, round_up)
}

/// Formats the current OS local timezone offset as e.g. `+09:00`.
pub fn local_offset_string() -> String {
    Local::now().offset().to_string()
}

/// Localized UI and notification messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Messages {
    pub lang: ResolvedLanguage,
}

impl Messages {
    pub fn new(lang: ResolvedLanguage) -> Self {
        Self { lang }
    }

    pub fn session_start_title(&self) -> &'static str {
        match self.lang {
            ResolvedLanguage::Ja => "BreakGuard - 利用開始",
            ResolvedLanguage::En => "BreakGuard - Session Started",
        }
    }

    pub fn session_start_body(&self, hhmm: &str, remaining_minutes: u32) -> String {
        match self.lang {
            ResolvedLanguage::Ja => {
                format!("{hhmm} まで使えます（残り {remaining_minutes} 分）")
            }
            ResolvedLanguage::En => {
                format!("Available until {hhmm} ({remaining_minutes} min remaining)")
            }
        }
    }

    pub fn pre_lock_warning_title(&self) -> &'static str {
        match self.lang {
            ResolvedLanguage::Ja => "BreakGuard - まもなく休憩時間です",
            ResolvedLanguage::En => "BreakGuard - Break Coming Up",
        }
    }

    pub fn pre_lock_warning_body(&self, hhmm: &str, remaining_minutes: u32) -> String {
        match self.lang {
            ResolvedLanguage::Ja => {
                format!("あと {remaining_minutes} 分で画面がロックされます（{hhmm} まで）")
            }
            ResolvedLanguage::En => {
                format!("Screen will lock in {remaining_minutes} min (until {hhmm})")
            }
        }
    }

    pub fn overlay_heading(&self) -> &'static str {
        match self.lang {
            ResolvedLanguage::Ja => "休憩時間です",
            ResolvedLanguage::En => "Break Time",
        }
    }

    pub fn overlay_body(&self, hhmm: &str) -> String {
        match self.lang {
            ResolvedLanguage::Ja => format!("今は休憩時間なので {hhmm} までは使えません"),
            ResolvedLanguage::En => {
                format!("It is break time. You cannot use this PC until {hhmm}.")
            }
        }
    }

    pub fn overlay_countdown(&self, seconds: u32) -> String {
        match self.lang {
            ResolvedLanguage::Ja => format!("{seconds} 秒後に自動で画面ロックがかかります"),
            ResolvedLanguage::En => {
                format!("Screen will lock automatically in {seconds} seconds")
            }
        }
    }

    pub fn overlay_lock_now_button(&self) -> &'static str {
        match self.lang {
            ResolvedLanguage::Ja => "今すぐロック",
            ResolvedLanguage::En => "Lock Now",
        }
    }

    pub fn overlay_preview_hint(&self) -> &'static str {
        match self.lang {
            ResolvedLanguage::Ja => "プレビューモード: Esc キーで閉じます",
            ResolvedLanguage::En => "Preview mode: press Esc to close",
        }
    }

    pub fn tray_tooltip_active(&self, hhmm: &str, remaining_minutes: u32) -> String {
        match self.lang {
            ResolvedLanguage::Ja => {
                format!("BreakGuard: {hhmm} まで利用可能 (残り {remaining_minutes} 分)")
            }
            ResolvedLanguage::En => {
                format!("BreakGuard: Available until {hhmm} ({remaining_minutes} min left)")
            }
        }
    }

    pub fn tray_tooltip_break(&self, hhmm: &str) -> String {
        match self.lang {
            ResolvedLanguage::Ja => format!("BreakGuard: 休憩中 ({hhmm} まで)"),
            ResolvedLanguage::En => format!("BreakGuard: Break until {hhmm}"),
        }
    }

    pub fn tray_tooltip_idle(&self) -> &'static str {
        match self.lang {
            ResolvedLanguage::Ja => "BreakGuard: 待機中",
            ResolvedLanguage::En => "BreakGuard: Idle",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_hhmm_in_jst_and_utc() {
        // 2026-12-06T05:30:00Z == 2026-12-06T14:30:00+09:00
        let epoch = 1_796_535_000;
        let jst = FixedOffset::east_opt(9 * 3600).unwrap();
        let utc = FixedOffset::east_opt(0).unwrap();

        assert_eq!(format_hhmm_with_offset(epoch, jst, false), "14:30");
        assert_eq!(format_hhmm_with_offset(epoch, utc, false), "05:30");
    }

    #[test]
    fn rounds_up_only_when_seconds_nonzero_and_wraps_midnight() {
        let jst = FixedOffset::east_opt(9 * 3600).unwrap();
        // 2026-12-06T14:59:10Z == 2026-12-06T23:59:10+09:00
        let epoch_nonzero = 1_796_569_150;
        assert_eq!(format_hhmm_with_offset(epoch_nonzero, jst, false), "23:59");
        assert_eq!(format_hhmm_with_offset(epoch_nonzero, jst, true), "00:00");

        // Exact minute boundary does not bump
        let epoch_exact = 1_796_569_140;
        assert_eq!(format_hhmm_with_offset(epoch_exact, jst, true), "23:59");
    }

    #[test]
    fn localized_messages_render_ja_and_en() {
        let ja = Messages::new(ResolvedLanguage::Ja);
        assert_eq!(
            ja.overlay_body("14:30"),
            "今は休憩時間なので 14:30 までは使えません"
        );
        assert_eq!(ja.overlay_lock_now_button(), "今すぐロック");
        assert_eq!(
            ja.session_start_body("14:20", 20),
            "14:20 まで使えます（残り 20 分）"
        );

        let en = Messages::new(ResolvedLanguage::En);
        assert_eq!(
            en.overlay_body("14:30"),
            "It is break time. You cannot use this PC until 14:30."
        );
        assert_eq!(en.overlay_lock_now_button(), "Lock Now");
    }
}
