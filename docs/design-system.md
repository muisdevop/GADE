# GADE design system

Desktop chrome for an editor with an agent beside it. The palette is blue on graphite. The open file keeps the room; chrome names the next decision and then gets out of the way.

## Principles

1. **Editor first.** The file being edited is the product. A slim top bar names the workspace and the checkout. The sidebar, the agent column, and the bottom dock borrow space. They do not stack into a dashboard.
2. **One bottom dock.** Review, Problems, Terminal, and Git share a single slot under the editor. Opening one replaces the others. Review opens on its own when a proposal arrives. The tab strip is a text rail, not a dialog frame.
3. **Transcript first.** The agent column is a running transcript: role blocks, compact tool and approval cards, then a sticky composer. While a turn is running, Stop is the primary action and Pause stays secondary.
4. **One decision surface.** Tool approvals sit in the agent column, above the composer. The dialog is an `alertdialog`, Deny takes focus, and the exact command is what gets approved. Allow once is the single-shot grant; Allow for turn is the wider one.
5. **Trust shows the exact artifact.** A proposal is a file summary plus one hunk’s real removed and added lines (`.line-del`, `.line-add`). Choosing the path jumps the editor to that file. The status line does not paraphrase a diff.
6. **Status is one sentence.** The status line says what just happened, plus mode and Review / Problems counts. Keymap, minimap, the event log, and reverts live under More. Only that sentence is an `aria-live="polite"` region.

No purple “AI” chrome, no gradient heroes, no card grids. Accent blue is selection, focus, and the primary action while a turn is running (Stop). Pause stays secondary. Paused and waiting states are a phase chip in the agent header and a line in the transcript.

Saving a provider key reports that outcome as the status sentence. The key field stays open until a provider is configured, then collapses into a disclosure. The field asks for a Token Plan `sk-sp-` key.

## Color

| Token | Value | Use |
| --- | --- | --- |
| `--bg` | `#14161b` | Window background |
| `--editor` | `#181b21` | Editor well and dock body |
| `--panel` | `#1c1f26` | Sidebar, agent, top bar, status |
| `--raised` | `#242830` | Transcript blocks |
| `--border` | `#2e333d` | Hairline dividers |
| `--border-strong` | `#3c4350` | Hover and card edges |
| `--text` | `#e7e9ee` | Primary text |
| `--muted` | `#8e95a3` | Secondary text and hints |
| `--accent` | `#4c8dff` | Selection, links, primary Stop |
| `--ok` | `#4caf7d` | Success status |
| `--err` | `#e05c5c` | Errors and problem errors |
| `--warning` | `#e6c07b` | Approvals and warning diagnostics |
| `--line-add` | `#8fdbb0` | Added hunk lines |
| `--line-del` | `#e07a7a` | Removed hunk lines |
| `--focus-ring` | `#4c8dff` | `:focus-visible` outline |

Supporting chrome, not a second palette: `--control` `#2a2e37`, `--hover` `#2c313b`, `--active` `#313846`, `--input` `#101218`.

## Space

`--space-1` 4px, `--space-2` 8px, `--space-3` 12px, `--space-4` 16px. Dense by default. New chrome uses this scale. Corners are 8px (`--radius`) on surfaces and 6px (`--radius-sm`) on controls.

## Type

UI face is Segoe UI Variable / Segoe UI / system-ui at 13px (`--type-ui`). The transcript uses that face, not a console font. Compact labels use 12px (`--type-ui-sm`) and 11px (`--type-meta`). Paths, diffs, the terminal, and worktree paths use Cascadia Mono / Consolas (`--font-mono`).

## Motion

`--motion` is 160ms and `--motion-slow` is 200ms. Hover, border, and the dock body use them. `prefers-reduced-motion: reduce` disables animation and transition.

## Focus

Buttons, fields, summaries, and tab stops use `:focus-visible` with a 2px `--focus-ring` and a 2px offset. The pending approval’s Deny button receives focus when the dialog appears.

## Surfaces

- **Top bar.** Product mark, workspace name, and whether the agent is on the main checkout or a worktree.
- **Dock.** One tab strip under the editor. The body shows the active tool only. Git includes the worktree add / bind / remove controls.
- **Agent.** Phase chip, worktree select, transcript, approvals, sticky composer. While a turn is running, Stop is primary and Pause is secondary.
- **Empty states.** Sidebar, editor, review, problems, and the agent transcript each say what the next action is.
- **Provider.** Open until a provider id is configured, then a closed disclosure. The save path still writes the OS keystore and selects the preset.
- **More.** Keymap, minimap, event log, revert file, revert session.
