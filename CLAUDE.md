@AGENTS.md

# Claude Code Workspace Rules

- **Response vs. Repository Language:** Reply to the user in the language of their prompt (e.g., Japanese), while authoring repository files in English and keeping `docs/ja/` mirrors synchronized per [AGENTS.md](./AGENTS.md).
- **Commit Attribution:** When committing work co-authored with Claude Code, keep the `Co-Authored-By: Claude <noreply@anthropic.com>` trailer after a blank line.
- **Pull Request Attribution:** When creating or updating a Pull Request with Claude Code, include `Generated with [Claude Code](https://claude.com/claude-code)` in the PR description.
