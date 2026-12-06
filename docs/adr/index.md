---
okf_version: "0.3"
title: "breakguard Architecture Decision Records"
description: "OKF v0.3 formatted Architecture Decision Records (ADRs) for breakguard covering the OS-independent state machine, Windows 11 LocalSystem service, tamper-resistant overlay, NTFS ACL hardening, and future macOS boundary."
license: MIT
---

# Architecture Decision Records (ADRs)

* [ADR-0001: BreakGuard Architecture (Two-Layer Service/UI, OS-Independent Core, and Windows 11 Enforcement)](./0001-breakguard-architecture.md) - Two-layer privileged daemon + session UI split, `breakguard-core` state machine, Windows 11 `LocalSystem` service + `WH_KEYBOARD_LL` overlay + NTFS ACLs, and future macOS backend boundary.

# Bundle & Supporting Files

* [Directory Update Log](./log.md) - Chronological history of ADR additions and updates.
* [ADR Authoring Guide](./README.md) - Human-facing guide and template for this repository's OKF v0.3 ADR customization.
* [ADR-0001 (Japanese Mirror)](../ja/adr/0001-breakguard-architecture.md) - Synchronized Japanese translation outside the OKF bundle.
