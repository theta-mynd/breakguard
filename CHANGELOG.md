# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Initial Rust workspace (`breakguard-core`, `breakguard-win`, `breakguard` CLI).
- Windows 11 `LocalSystem` service daemon (`BreakGuard`) enforcing active/break screen-time cycles (default: 20 min active, 10 min break, 7 s break overlay) for non-administrator accounts.
- Tamper-resistant multi-monitor fullscreen break overlay (`WH_KEYBOARD_LL` shortcut blocking + taskbar coverage + `Lock Now` button + preview mode).
- Per-user tray status indicator and native notifications showing session end times (`HH:mm`) and pre-lock warnings in OS local time (auto EN/JA).
- NTFS ACL hardening on `C:\Program Files\breakguard` and `C:\ProgramData\breakguard`, plus sleep/lock/reboot persistence.
- Repository governance, OKF v0.3 ADR (`docs/adr/0001-breakguard-architecture.md`), synchronized Japanese mirrors (`docs/ja/`), and GitHub Actions CI + Gitleaks secret scanning.
