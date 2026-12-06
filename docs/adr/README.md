# Architecture Decision Records (OKF v0.3)

This directory is an **Open Knowledge Format (OKF) v0.3** knowledge bundle ([specification](https://github.com/open-knowledge-format/open-knowledge-format)) customized for Architecture Decision Records (ADRs).

> **Note:** This `README.md` intentionally omits a `type` YAML frontmatter field so OKF v0.3 consumers treat it as non-concept human guidance and skip it cleanly (OKF SPEC §3.2).

---

## 1. Directory Conventions

- **`index.md`**: Bundle root declaration (`okf_version: "0.3"`) and ADR listing.
- **`log.md`**: Chronological update log (no frontmatter, newest-first `## YYYY-MM-DD` headings).
- **`NNNN-<slug>.md`**: Individual ADR concept documents in canonical English (e.g., `0001-breakguard-architecture.md`).
- **Japanese mirrors:** Maintained separately under [`../ja/adr/`](../ja/adr/) so `docs/adr/` stays free of duplicate concepts.
