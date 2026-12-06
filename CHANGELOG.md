# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-12-07

### Added
- Automatic Windows system Light/Dark theme support for the fullscreen break overlay (`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`) with live `WM_SETTINGCHANGE` theme updates (`#5`).

## [0.1.0] - 2026-12-07

Initial release of **breakguard** for Windows 11+.

### Added
- Rust workspace (`breakguard-core`, `breakguard-win`, `breakguard` CLI) separating the OS-independent state machine from the Windows 11 backend (`#1`, `#2`, `#3`).
- Windows 11 `LocalSystem` service daemon (`BreakGuard`) enforcing active/break screen-time cycles (default: 20 min active, 10 min break, 7 s break overlay) for non-administrator accounts.
- Tamper-resistant, Per-Monitor DPI-aware, multi-monitor fullscreen break overlay (`WH_KEYBOARD_LL` shortcut blocking + taskbar coverage + `Lock Now` button + `--preview` mode).
- Per-user tray status indicator and native notifications showing session end times (`HH:mm` in OS local time) and pre-lock warnings (default: 3 min, 1 min) with automatic English/Japanese localization.
- NTFS ACL hardening on `C:\Program Files\breakguard` and `C:\ProgramData\breakguard`, plus sleep/lock/reboot persistence.
- Automated Windows release packaging workflow (`.github/workflows/release-assets.yml`) producing `breakguard-vX.Y.Z-x86_64-pc-windows-msvc.zip`, `.sha256`, and PowerShell one-line installer (`scripts/install.ps1`).
- Repository governance, OKF v0.3 ADR (`docs/adr/0001-breakguard-architecture.md`), synchronized Japanese mirrors (`docs/ja/`), and GitHub Actions CI + Gitleaks secret scanning.

### Changed
- Updated `windows` crate to `0.101.0` ([#1](https://github.com/theta-mynd/breakguard/pull/1)) and `toml` crate to `1.2.3+spec-1.1.0` ([#2](https://github.com/theta-mynd/breakguard/pull/2)).
