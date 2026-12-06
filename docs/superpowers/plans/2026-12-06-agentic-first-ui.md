# Agentic-first UI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans (native) or subagent-driven-development. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace GADE’s editor-first shell with a Qoder-shaped agent-first UI (Home + task three-pane).

**Architecture:** Keep existing `App.tsx` state/RPC handlers. Restructure JSX into Home vs Task views and rewrite `styles.css` + `docs/design-system.md` tokens. Map workspace→root, task→chat session, Review→proposals.

**Tech Stack:** React, CSS custom properties, Tauri 2, Monaco (right pane only).

**Spec:** `docs/superpowers/specs/2026-12-06-agentic-first-ui-design.md`

## Global Constraints

- Dark graphite agent-first; no purple AI chrome; no editor as default center.
- Composer always shows access mode, provider, workspace, Local|worktree.
- Preserve chat send/stop/pause, approvals, proposals, provider keystore, worktrees.
- UI font must not be Segoe/Inter/system as the brand face (use a linked expressive sans).

## Review Focus

- Empty chat + no root still shows Home composer and Open workspace path.
- Sending a message leaves Home and shows Task transcript.
- New task clears chat and returns to Home empty composer.
- Review pane opens when a proposal arrives or user toggles Review.
- Provider key save/clear still works from composer chrome.

---

### Task 1: Design tokens + shell CSS

**Files:**
- Modify: `apps/desktop/src/styles.css`
- Modify: `docs/design-system.md`
- Modify: `apps/desktop/index.html` (font link)

**Interfaces:**
- Produces: CSS classes `.shell`, `.dock`, `.home`, `.task`, `.nav`, `.transcript`, `.review-pane`, `.composer-bar`

- [ ] **Step 1:** Update design-system.md to agent-first principles (Qoder-shaped).
- [ ] **Step 2:** Add font link (e.g. IBM Plex Sans) in `index.html`.
- [ ] **Step 3:** Rewrite layout CSS for dock | nav | main | review; remove editor-first `.app` grid as default.
- [ ] **Step 4:** Verify Vite still serves CSS (dev server / build).

### Task 2: App shell views (Home + Task)

**Files:**
- Modify: `apps/desktop/src/App.tsx`

**Interfaces:**
- Consumes: existing state (`root`, `chat`, `proposals`, `approvals`, handlers)
- Produces: `view: "home" | "task"`, `rightPane: "review" | "files" | "editor" | null`

- [ ] **Step 1:** Add view state: home when chat empty; task when chat has messages (or forced).
- [ ] **Step 2:** Render slim dock + workspace/task nav + Home or Task center.
- [ ] **Step 3:** Move Monaco/editor + file tabs into right pane / files mode.
- [ ] **Step 4:** Wire New task (clear chat → home), Review toggle, Files toggle.
- [ ] **Step 5:** Manual check: open app, see Home, send stub message, see transcript.

### Task 3: Composer chrome + review cards

**Files:**
- Modify: `apps/desktop/src/App.tsx`
- Modify: `apps/desktop/src/styles.css`

- [ ] **Step 1:** Sticky composer with access mode, provider chip, workspace/worktree, Send/Stop.
- [ ] **Step 2:** Transcript cards for approvals and proposal summaries with Review CTA.
- [ ] **Step 3:** Right Review pane shows proposal hunks + Commit/accept actions already in app.
- [ ] **Step 4:** Smoke: provider save UI reachable; approval dialog still Deny-focused.

### Task 4: Verify + ship

**Files:** none new

- [ ] **Step 1:** `npm run build` in `apps/desktop` (or typecheck) passes.
- [ ] **Step 2:** Commit with message focused on agent-first shell.
