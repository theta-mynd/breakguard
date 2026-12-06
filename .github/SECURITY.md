# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability or tamper-bypass issue in **breakguard** (for example, in the Windows Service ACLs, session lock enforcement, overlay keyboard hook, or config/state file permissions):

1. **Do not open a public GitHub Issue** containing exploit details or sensitive reproduction payloads.
2. Report it privately using **GitHub Security Advisories** ("Report a vulnerability" under the **Security** tab of [`theta-mynd/breakguard`](https://github.com/theta-mynd/breakguard/security/advisories/new)).
3. Include a clear description of the affected component (`breakguard-core`, `breakguard-win`, or `breakguard`), potential impact, and minimal reproduction steps.

## Supported Versions

Security fixes are applied to `main` and the latest minor release (`0.x`).
