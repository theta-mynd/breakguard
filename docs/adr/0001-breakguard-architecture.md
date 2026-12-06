---
type: ADR
title: "ADR-0001: BreakGuard Architecture (Two-Layer Service/UI, OS-Independent Core, and Windows 11 Enforcement)"
description: "Defines the two-layer privileged daemon plus user-session UI architecture for breakguard, separating an OS-independent Rust state machine (breakguard-core) from the Windows 11 LocalSystem service, NTFS ACL hardening, WTS session locking, and DPI-aware fullscreen keyboard-hooked overlay (breakguard-win)."
tags:
  - architecture
  - rust
  - windows-11
  - windows-service
  - parental-controls
  - security
  - macos-ready
status: draft
x-adr-id: "ADR-0001"
x-adr-status: "proposed"
x-adr-deciders:
  - "human:theta"
generated:
  by: "antigravity/gemini-4"
  at: "2026-12-06T23:30:00+09:00"
stale_after: "2027-06-06T00:00:00Z"
sources:
  - id: win-wts-session
    resource: https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/
    title: "Windows Terminal Services API (WTSEnumerateSessionsW, WTSDisconnectSession, WTSQueryUserToken)"
    author: "vendor:microsoft"
  - id: win-keyboard-hook
    resource: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowshookexw
    title: "SetWindowsHookExW & Low-Level Keyboard Hook (WH_KEYBOARD_LL)"
    author: "vendor:microsoft"
  - id: win-service-security
    resource: https://learn.microsoft.com/en-us/windows/win32/services/service-security-and-access-rights
    title: "Windows Service Security and Access Rights (LocalSystem)"
    author: "vendor:microsoft"
---

> Language: **English** | [日本語](../ja/adr/0001-breakguard-architecture.md)

# ADR-0001: BreakGuard Architecture

## 1. Context and Constraints

We need a lightweight, single-binary Rust tool installed by a Windows 11+ administrator for designated non-administrator accounts (standard users / `Power Users`) that enforces:

1. **Active / Break Cycle:** `20` minutes active usage -> automatic workstation lock -> `10` minutes mandatory break -> reset to `20` minutes active.
2. **Break Sign-In Overlay:** Re-signing in during the 10-minute break immediately shows a full-screen, taskbar-covering overlay (`"It is break time. You cannot use this PC until HH:mm."` / `"今は休憩時間なので HH:mm までは使えません"`) with a 7-second auto-lock countdown and a **Lock Now** button, while blocking window-switching shortcuts (`Win`, `Alt+Tab`, `Shift+Tab`, `Win+Tab`, etc.).
3. **Tamper Resistance:** Non-administrator accounts must not be able to stop, delete, or modify the daemon, binary, config, or persisted timer state.
4. **OS Local Time & Future macOS Portability:** Display timestamps (`HH:mm`) follow the OS local timezone (e.g., JST `+09:00`). The project and crate names stay OS-neutral so a future macOS backend (`launchd` + `CGSession`) can share the same core logic.

---

## 2. Decisions

### 2.1 Crate Split (`breakguard-core` + Platform Backend + Single Binary)
- **`crates/breakguard-core`**: Pure, deterministic Rust library (`config.rs`, `state.rs`, `i18n.rs`, `platform.rs`) taking explicit Unix epoch timestamps (`now_epoch: i64`). Zero Win32 dependencies; compiles and passes tests on Windows, Linux, and macOS.
- **`crates/breakguard-win`**: Windows 11 backend (`#![cfg(windows)]`) compiling into a single `breakguard.exe` binary invoked in different modes (`install`, `service`, `overlay`, `tray`, etc.).

### 2.2 Two-Layer Privilege Model on Windows 11[^win-service-security]
A user-level Task Scheduler task can be terminated from Task Manager by the managed user. Therefore:
- **Layer 1 — Privileged Service (`BreakGuard`, `LocalSystem`):**
  - Receives `SERVICE_CONTROL_SESSIONCHANGE` (`WTS_SESSION_LOGON`, `WTS_SESSION_UNLOCK`, `WTS_SESSION_LOCK`, `WTS_SESSION_LOGOFF`) and `SERVICE_CONTROL_POWEREVENT`.
  - Runs a 1-second control loop tracking active budgets, issuing warnings, persisting `state.json` atomically, and spawning Layer 2 UI processes into active user sessions via `WTSQueryUserToken` + `DuplicateTokenEx` + `CreateProcessAsUserW` on `winsta0\default`[^win-wts-session].
  - Independently enforces `WTSDisconnectSession` after `overlay_seconds` (7 s) — even if the overlay UI is killed or `Ctrl+Alt+Del` is invoked.
- **Layer 2 — Session UI (`overlay` and `tray`):**
  - `overlay`: Sets `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`, creates `WS_EX_TOPMOST | WS_EX_TOOLWINDOW` borderless windows across every monitor's full `rcMonitor` (covering the taskbar), and installs `WH_KEYBOARD_LL`[^win-keyboard-hook] to suppress switching hotkeys.
  - `tray`: Displays native Windows balloon/toast notifications (`Shell_NotifyIconW` `NIF_INFO`) from `state.json` notification events and keeps a tray tooltip updated with the `HH:mm` limit. Restarted automatically by the service if terminated during an active session.

### 2.3 NTFS ACL Hardening & Reboot Persistence
- `C:\Program Files\breakguard`: `SYSTEM` & `Administrators` Full Control; `Users` Read & Execute only (`D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)`).
- `C:\ProgramData\breakguard`: `SYSTEM` & `Administrators` Full Control; `Users` Read-only (`config.toml`, `state.json`) so the tray process can read status without write/delete rights.
- `C:\ProgramData\breakguard\logs`: `SYSTEM` & `Administrators` only.
- On service startup (`reconcile_on_startup`), persisted `Break` windows remain enforced across reboots until `break_until_epoch` passes. Offline/sleep intervals `< break_minutes` preserve remaining active seconds as `Paused`; intervals `>= break_minutes` reset to `Idle`.

---

## 3. Threat Model & Trade-offs

- **Why not block `Ctrl+Alt+Del`?** Windows reserves `Ctrl+Alt+Del` (Secure Attention Sequence) in Winlogon and does not allow `WH_KEYBOARD_LL` hooks to intercept it. Instead of fragile GINA/Credential Provider hooks, `BreakGuard` runs an independent 7-second deadline timer in the `LocalSystem` service and locks the session with `WTSDisconnectSession`, neutralizing `Ctrl+Alt+Del` stalling.
- **Why `Shell_NotifyIconW` balloon/toast instead of WinRT `ToastNotificationManager`?** `Shell_NotifyIconW` requires no AppUserModelID Start Menu shortcut registration and works reliably for processes launched by `CreateProcessAsUserW` inside arbitrary non-admin user sessions.

[^win-wts-session]: Windows Terminal Services API (`WTSEnumerateSessionsW`, `WTSDisconnectSession`, `WTSQueryUserToken`)
[^win-keyboard-hook]: SetWindowsHookExW & Low-Level Keyboard Hook (`WH_KEYBOARD_LL`)
[^win-service-security]: Windows Service Security and Access Rights (`LocalSystem`)
