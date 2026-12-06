> Language: **English** | [日本語](./docs/ja/README.md)

# breakguard

A cross-platform parental screen-time break enforcer built in **Rust** — enforces active/break screen-lock cycles (`20 min active -> 10 min break -> repeat`) for designated non-administrator accounts, starting on **Windows 11+** with an OS-independent core designed for future **macOS** support.

---

## Features

- **Automatic Active / Break Cycle (Default: 20 min / 10 min):**
  - When a managed user signs in or unlocks, **breakguard** starts their active budget (default `20` minutes) and shows when the screen will lock (`HH:mm` in the OS local timezone, e.g., JST `+09:00`).
  - Pre-lock warning notifications fire before lock (default: `3` min and `1` min remaining).
  - When the active budget expires, the session is automatically locked and a `10`-minute break begins.
- **Tamper-Resistant Break Overlay (7 s Auto-Lock + "Lock Now"):**
  - If the user signs back in during the break window, a full-screen, multi-monitor, DPI-aware overlay covers the entire screen including the taskbar and displays `"It is break time. You cannot use this PC until HH:mm."` (`今は休憩時間なので HH:mm までは使えません`).
  - A live 7-second countdown locks the workstation automatically (with a **Lock Now** / **今すぐロック** button).
  - Low-level keyboard hooks (`WH_KEYBOARD_LL`) block `Win`, `Alt+Tab`, `Shift+Tab`, `Win+Tab`, `Alt+Esc`, `Ctrl+Esc`, `Ctrl+Shift+Esc`, and `Alt+F4`. Even if `Ctrl+Alt+Del` is pressed or the overlay process is terminated, the privileged `LocalSystem` daemon independently locks the session once the 7-second deadline elapses.
- **Cannot Be Stopped or Deleted by Non-Admin Accounts:**
  - Runs as a `LocalSystem` Windows Service (`BreakGuard`) with automatic failure recovery.
  - Binary (`C:\Program Files\breakguard\`) and config/state (`C:\ProgramData\breakguard\`) are protected with explicit NTFS ACLs granting write/delete access only to `SYSTEM` and `Administrators`.
- **Smart Pause, Resume & Reboot Persistence:**
  - Locking or sleeping for **less than the break duration (`< 10 min`)** pauses and preserves the remaining active budget.
  - Locking, sleeping, or signing out for **10 minutes or longer (`>= 10 min`)** counts as a completed break and resets to a fresh `20`-minute budget.
  - State is persisted atomically in `state.json`, so rebooting during a break cannot bypass the remaining break window.
- **Native Notifications & System Tray:**
  - Displays native notifications on session start (`Available until HH:mm`) and pre-lock warnings (`3 min` / `1 min`), plus a persistent tray icon showing remaining time at a glance.
  - Auto-detects Windows UI language (`English` / `日本語`), or can be pinned in `config.toml`.
  - Automatically adapts the break overlay and native notifications to the Windows Light / Dark system theme.

---

## Quick Start (Windows 11+)

### 1. Download / Install

#### Option A: One-Line PowerShell Installer (Recommended)

Install `breakguard.exe` from the latest verified GitHub Release and add it to `PATH`:

```powershell
irm https://github.com/theta-mynd/breakguard/releases/latest/download/install.ps1 | iex
```

Or download and immediately install the Windows Service for a non-administrator child account in **Administrator PowerShell**:

```powershell
$env:BREAKGUARD_USER = "<child-username>"
irm https://github.com/theta-mynd/breakguard/releases/latest/download/install.ps1 | iex
```

#### Option B: Manual Download from GitHub Releases

1. Download `breakguard-v0.1.1-x86_64-pc-windows-msvc.zip` (and optional `.sha256`) from [GitHub Releases](https://github.com/theta-mynd/breakguard/releases/latest).
2. Extract `breakguard.exe` into a folder on your PC (e.g. `C:\Tools\breakguard\`).

### 2. Preview the Break Overlay Safely (No Admin / No Install)

```powershell
breakguard overlay --until-epoch ([DateTimeOffset]::UtcNow.AddMinutes(10).ToUnixTimeSeconds()) --seconds 7 --preview
```

In `--preview` mode, pressing `Esc` closes the preview without locking your screen.

### 3. Install & Register a Non-Administrator Account (Elevated Administrator PowerShell)

If you installed the binary with Option A (without `BREAKGUARD_USER`) or Option B, run PowerShell **as Administrator**:

```powershell
breakguard install --user "<child-username>"
```

This command:
1. Resolves `<child-username>` to its Windows SID and verifies the account is **not** in local `Administrators` (pass `--force-admin` only if intentionally testing an admin account).
2. Copies `breakguard.exe` to `C:\Program Files\breakguard\breakguard.exe`.
3. Writes `C:\ProgramData\breakguard\config.toml` and applies restrictive NTFS ACLs.
4. Installs and starts the `BreakGuard` Windows Service under `LocalSystem`.

---

## CLI Reference

| Command | Admin Required | Description |
| :--- | :---: | :--- |
| `breakguard install --user <USER>` | Yes | Install binary, ACLs, config, and `BreakGuard` service; add managed user |
| `breakguard add-user --user <USER>` | Yes | Add another managed user (reloaded automatically by the running service) |
| `breakguard remove-user --user <USER>` | Yes | Remove a managed user from monitoring |
| `breakguard status [--user <USER>]` | No | Show service state and each managed user's current phase & `HH:mm` limit |
| `breakguard reset --user <USER>` / `--all` | Yes | Reset a user's timer state back to `Idle` |
| `breakguard uninstall [--purge]` | Yes | Stop & remove the `BreakGuard` service and binary (`--purge` also deletes `C:\ProgramData\breakguard`) |
| `breakguard overlay --until-epoch <N> [--preview]` | No | Launch the fullscreen break overlay |

### Install Options

```text
--active-minutes <N>    Active session budget in minutes (default: 20)
--break-minutes <N>     Required break duration in minutes (default: 10)
--overlay-seconds <N>   Auto-lock countdown on break overlay (default: 7)
--warn-minutes <LIST>   Comma-separated pre-lock warnings (default: 3,1)
--lang <auto|en|ja>     Display language (default: auto)
--force-admin           Allow managing an account in local Administrators
```

---

## Configuration (`C:\ProgramData\breakguard\config.toml`)

```toml
active_minutes = 20
break_minutes = 10
overlay_seconds = 7
warn_minutes = [3, 1]
language = "auto"

[[managed_users]]
sid = "S-1-5-21-..."
username = "child"
```

The running `BreakGuard` service watches `config.toml` modification time and applies changes automatically within 1 second.

---

## Architecture

```text
crates/
├── breakguard-core/   # Pure OS-independent state machine, TOML config, local-time HH:mm & EN/JA i18n
├── breakguard-win/    # Windows 11 backend (LocalSystem Service, WTS, NTFS ACL, Win32 overlay & tray)
└── breakguard/        # Single CLI binary entrypoint
```

See [ADR-0001: BreakGuard Architecture](./docs/adr/0001-breakguard-architecture.md) for the full design, threat model, and cross-platform boundary for future macOS support.

---

## Development & Testing

Requires Rust (`1.85+` / tested on `1.100.0`):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --locked
```

The single binary is produced at `target\release\breakguard.exe`.

---

## License

MIT License — `Copyright (c) 2026 theta-mynd`. See [LICENSE](./LICENSE).
