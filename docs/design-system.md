# GADE design system

Desktop chrome for an editor with an agent beside it. The palette is blue on graphite. The open file keeps the room; chrome names the next decision and then gets out of the way.

## Principles

1. **Editor first.** The file being edited is the product. The sidebar, the agent column, and the bottom dock borrow space. They do not stack into a dashboard.
2. **One bottom dock.** Review, Problems, Terminal, and Git share a single slot under the editor. Opening one replaces the others. Review opens on its own when a proposal arrives.
3. **One decision surface.** Tool approvals sit in the agent column, above the composer. The dialog is an `alertdialog`, Deny takes focus, and the exact command is what gets approved. Allow once is the single-shot grant; Allow for turn is the wider one.
4. **Trust shows the exact artifact.** A proposal is a file summary plus one hunk’s real removed and added lines (`.line-del`, `.line-add`). Choosing the path jumps the editor to that file. The status line does not paraphrase a diff.
5. **Status is one sentence.** The status line says what just happened, plus mode and Review / Problems counts. Keymap, minimap, the event log, and reverts live under More. Only that sentence is an `aria-live="polite"` region.

No purple “AI” chrome, no gradient heroes, no card grids. Accent blue is selection, focus, and the primary action while a turn is running (Stop). Pause stays secondary. Paused and waiting states are lines in the transcript.

Saving a provider key reports that outcome as the status sentence. The key field stays open until a provider is configured, then collapses into a disclosure.

## Color

| Token | Value | Use |
| --- | --- | --- |
| `--bg` | `#1b1d23` | Window background |
| `--panel` | `#22252c` | Sidebar, agent, status, dock |
| `--border` | `#30343d` | Hairline dividers |
| `--text` | `#d7dae0` | Primary text |
| `--muted` | `#8a909c` | Secondary text and hints |
| `--accent` | `#4c8dff` | Selection, links, primary Stop |
| `--ok` | `#4caf7d` | Success status |
| `--err` | `#e05c5c` | Errors and problem errors |
| `--warning` | `#e6c07b` | Approvals and warning diagnostics |
| `--line-add` | `#8fdbb0` | Added hunk lines |
| `--line-del` | `#e07a7a` | Removed hunk lines |
| `--focus-ring` | `#4c8dff` | `:focus-visible` outline |

Supporting chrome, not a second palette: `--control` `#2d313a`, `--hover` `#2a2e37`, `--active` `#2f3646`, `--input` `#0c0f14`.

## Space

`--space-1` 4px, `--space-2` 8px, `--space-3` 12px, `--space-4` 16px. Dense by default. New chrome uses this scale.

## Type

UI face is Segoe UI / system-ui at 13px (`--type-ui`). Compact labels use 12px (`--type-ui-sm`) and 11px (`--type-meta`). Paths, diffs, the terminal, and the transcript use Consolas / Cascadia Mono (`--font-mono`).

## Motion

`--motion` is 140ms and applies to the dock body only. `prefers-reduced-motion: reduce` disables that animation.

## Focus

Buttons, fields, summaries, and tab stops use `:focus-visible` with a 2px `--focus-ring`. The pending approval’s Deny button receives focus when the dialog appears.

## Surfaces

- **Dock.** One tab strip under the editor. The body shows the active tool only.
- **Agent.** Transcript, then approvals, then the composer. While a turn is running, Stop is primary and Pause is secondary.
- **Provider.** Open until a provider id is configured, then a closed disclosure. The save path still writes the OS keystore and selects the preset.
- **More.** Keymap, minimap, event log, revert file, revert session.
