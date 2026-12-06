# Agentic-first UI (Qoder-shaped) — Design

**Status:** Approved (partner: “Build it”, 2026-12-06)  
**Product:** GADE desktop (`apps/desktop`)

## Intent

GADE opens as a coding **agent**, not an IDE with chat bolted on. First action is talking to the agent. Code and diffs are review surfaces.

## Why

Current shell is editor-first (file tree + Monaco center + slim agent rail). That reads as C++/VS chrome. Partner wants Qoder’s agent app shape (not Qoder IDE).

## Goals

- Home: talk-first empty state with centered greeting + sticky composer.
- Task/session: workspaces/tasks left → transcript center → Review/files right.
- Composer always shows access mode, model/provider, workspace, Local|worktree.
- Approvals and “Edited N files” cards live in the transcript flow.
- Keep existing core RPC, chat, proposals, approvals, provider keystore, worktrees.

## Non-goals

- Cloning Qoder’s light/green brand, heatmap, mobile, or cloud devices.
- Replacing Monaco or shipping a new task backend.
- Full multi-agent tabs (single session is enough for this pass).

## Anti-goals

- Editor-first default.
- Purple “AI” chrome, gradient heroes, card grids for decoration.
- Segoe-as-brand / dense IDE toolbars as the first impression.

## Constraints

- Tauri 2 + React + existing `App.tsx` handlers.
- Dark graphite palette (update tokens; no marketing green as brand).
- Expressive UI font (not system Segoe as the identity face).
- No new backend APIs required for v1 mapping.

## Approaches considered

1. **Qoder-shaped three-pane + Home** — chosen.
2. OpenCode-shaped (sessions left, chat center, files right) — same family; Qoder adds task-under-workspace + composer access mode.
3. Fat agent rail in current IDE grid — rejected; still feels like an IDE.

## Mapping (builder call)

| Qoder | GADE v1 |
| --- | --- |
| Workspace | Open folder / recent roots |
| Task | Current chat session (one active); “New task” clears chat |
| Home | No active task / empty chat |
| Review pane | Proposals + hunks + file open |
| Ask every time | Existing autonomy/approval mode controls |
| Model | Provider preset / configured id |
| Local \| worktree | Bound worktree select |

## Surfaces

1. **Dock (slim left):** Home, New task, Files (toggle file tree), Review (toggle right), Settings/More.
2. **Home:** Brand + one line (“What should we build?”) + composer. Recent workspaces as quiet links.
3. **Task:** Left list of workspace + tasks; center transcript; right Review/Files.
4. **Composer:** textarea, Send/Stop, access mode, provider, workspace/worktree chip row.
5. **Editor:** lives in right pane when a file is open or Review needs it — not the default center.

## What’s left to the builder

- Exact CSS token values and motion.
- Whether file tree is a left drawer or a right-tab with Review.
- How aggressively to split `App.tsx` (prefer shell components if file stays unmaintainable).
