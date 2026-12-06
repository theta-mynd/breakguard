@[Shared Repository Rules](./AGENTS.md)

# Antigravity / Gemini Workspace Rules

- **Response vs. Repository Language:** Reply to the user in the language of their prompt (e.g., Japanese), while authoring repository files in English and keeping `docs/ja/` mirrors synchronized per [AGENTS.md](./AGENTS.md).
- **Commit Attribution:** When committing work co-authored with Gemini (Antigravity), always include a blank line followed by the trailer `Co-authored-by: Gemini <176961590+gemini-code-assist[bot]@users.noreply.github.com>`.
- **Pull Request Attribution:** When creating or updating a Pull Request with Gemini (Antigravity), include `Generated with Gemini (Antigravity)` in the PR description.
