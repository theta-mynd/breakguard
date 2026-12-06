# Repository Rules & Agent Guidelines

This file defines shared rules for all AI coding agents and contributors working in **breakguard** — a cross-platform parental screen-time break enforcer written in Rust, starting with a Windows 11 `LocalSystem` daemon and designed with a pure OS-independent core for future macOS support.

---

## 1. Workspace Layout & Platform Boundaries

- **`crates/breakguard-core/`**: Pure, OS-independent state machine, TOML configuration schema, local-time `HH:mm` formatting, EN/JA i18n message catalog, and platform trait contracts. Must compile and pass unit tests on Windows, Linux, and macOS with zero OS-specific APIs.
- **`crates/breakguard-win/`**: Windows 11 backend (`#![cfg(windows)]`), implementing the `LocalSystem` Windows Service (`BreakGuard`), WTS session enumeration/locking, `CreateProcessAsUserW` session UI spawning, NTFS ACL hardening (`Program Files` / `ProgramData`), native Win32 multi-monitor fullscreen overlay (`WH_KEYBOARD_LL`), system tray / balloon notifications, and admin CLI installers.
- **`crates/breakguard/`**: Single-binary CLI entrypoint (`breakguard.exe` on Windows) routing admin commands (`install`, `uninstall`, `add-user`, `remove-user`, `status`, `reset`), overlay (`overlay`), and hidden service/tray subcommands (`service`, `tray`).
- **Keep OS names out of public package/project names:** Future macOS support (`launchd` + `CGSession`) will live in a sibling backend crate (e.g. `crates/breakguard-macos`) without renaming the repository or core crate.

---

## 2. Language & Documentation Policy

- **English is the canonical language** for all repository files:
  - `README.md`, `AGENTS.md`, `GEMINI.md`, `CLAUDE.md`, `CHANGELOG.md`, `docs/adr/*`, `.github/*`, commit messages, and code comments.
- **Synchronized Japanese mirrors (`docs/ja/`):**
  Maintain Japanese translations under `docs/ja/` for key human-facing documentation:
  - `README.md` <-> `docs/ja/README.md`
  - `docs/adr/NNNN-*.md` <-> `docs/ja/adr/NNNN-*.md`
- **English-only files (not mirrored):** `AGENTS.md`, `GEMINI.md`, `CLAUDE.md`, `CHANGELOG.md`, `.github/*`, `docs/adr/index.md`, `docs/adr/log.md`, `docs/adr/README.md`.
- **Sync rule:** Whenever a mirrored English document is created or edited, update its corresponding `docs/ja/` file in the **same commit** and keep top language-switcher links valid.

---

## 3. ADR Governance (OKF v0.3)

- `docs/adr/` is an **Open Knowledge Format (OKF) v0.3** knowledge bundle (`okf_version: "0.3"` declared in `docs/adr/index.md`).
- Keep `docs/adr/log.md` free of YAML frontmatter (newest-first `## YYYY-MM-DD` entries) and `docs/adr/README.md` free of `type:` frontmatter.
- Authoritative architectural changes (e.g., adding macOS backend, changing privilege/ACL model, altering timer persistence semantics) must be recorded in `docs/adr/NNNN-<slug>.md` alongside its `docs/ja/adr/NNNN-<slug>.md` mirror.

---

## 4. Security & Tamper-Resistance Guardrails

- **Never weaken NTFS ACLs** on `C:\Program Files\breakguard` or `C:\ProgramData\breakguard`: non-administrator (`Users` / `Power Users`) accounts must never receive write, delete, rename, or service-control permissions.
- **Never run `breakguard install` automatically** in automated agent tests on a developer's host PC unless explicitly requested; use unit tests (`cargo test --workspace`), `cargo clippy`, and `breakguard overlay --preview` for safe local verification.
- **Administrator guard:** Installing or adding a user who belongs to local `Administrators` must warn and refuse unless `--force-admin` is explicitly passed.
- **Keep CI green:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `.github/workflows/secret-scan.yml` (Gitleaks).

---

## 5. Quality & Verification Gate

Before committing or marking work complete:
1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. `cargo build --release` (on Windows)
