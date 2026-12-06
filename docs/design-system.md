# GADE design system

Desktop chrome for an **agent-first** coding app (Qoder-shaped). The transcript and composer keep the room. Files and diffs are review surfaces on the side.

## Principles

1. **Agent first.** Opening GADE means talking to the agent. Home is a greeting + composer. A task session is workspaces/tasks left, transcript center, Review/files right.
2. **Composer always armed.** Access mode, provider/model, workspace, and Local|worktree sit on the composer. Send is primary; Stop is primary while a turn runs.
3. **Transcript first.** Role blocks, tool/approval cards, and “Edited N files” summaries live in the center stream. Approvals are `alertdialog`s with Deny focused.
4. **Review is delivery.** The right pane shows proposals, hunks, and optional editor. It does not own the first viewport.
5. **Status is one sentence.** Mode and Review/Problems counts stay in the footer. More holds keymap, journal, events.

No purple “AI” chrome, no gradient heroes, no decorative card grids. Accent blue is selection, focus, and primary actions.

## Color

| Token | Value | Use |
| --- | --- | --- |
| `--bg` | `#0e1014` | Window background |
| `--panel` | `#151820` | Dock, nav, panes |
| `--raised` | `#1c212b` | Transcript blocks, composer well |
| `--border` | `#2a303b` | Hairline dividers |
| `--border-strong` | `#3a4250` | Hover edges |
| `--text` | `#e8eaef` | Primary text |
| `--muted` | `#8b93a2` | Secondary |
| `--accent` | `#5b8cff` | Focus, links, primary |
| `--ok` | `#4caf7d` | Success |
| `--err` | `#e05c5c` | Errors |
| `--warning` | `#e6c07b` | Approvals |
| `--line-add` | `#8fdbb0` | Added hunk lines |
| `--line-del` | `#e07a7a` | Removed hunk lines |
| `--focus-ring` | `#5b8cff` | `:focus-visible` |

Supporting: `--control` `#252a34`, `--hover` `#2a303b`, `--active` `#323947`, `--input` `#0b0d11`.

## Type

UI face is **IBM Plex Sans** (linked), fallback system-ui, at 14px. Meta labels 12px. Paths/diffs/terminal use IBM Plex Mono / Cascadia Mono / Consolas.

## Space

4 / 8 / 12 / 16 / 24. Radius 10px surfaces, 8px controls. Motion 160ms / 220ms.

## Surfaces

- **Dock.** Slim icon rail: Home, New task, Files, Review, More.
- **Nav.** Workspaces and tasks (recent roots + active session).
- **Home.** Brand, one question, composer.
- **Task.** Transcript + sticky composer; right pane for Review/Files/Editor.
- **Provider.** Open until configured; then disclosure under composer.
