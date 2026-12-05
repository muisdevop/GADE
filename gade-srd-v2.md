# Software Requirements Specification (SRS)
# Project: GADE — Open-Source Autonomous Development Environment

| Field | Value |
|---|---|
| Document version | 2.2 |
| Status | Engineering baseline — approved for implementation |
| Supersedes | v2.0 of this file (edited in place). `gade-srd.md` v1.0 is retained for history only. |
| Product class | AI-native development environment and autonomous software engineering platform |
| Runtime | Single Rust binary. No Python, Node, JVM, .NET, or container runtime required at run time. |
| 1.0 platform | Windows 11 (x64, arm64) |
| Later platforms | macOS 13+ and Linux (post-1.0). Web, iOS 16+, Android 12+ (post-1.0). |
| License | Apache-2.0 |
| Model strategy | API-first, multi-provider, no proprietary backend |
| Owner | Independent / open source |

---

# 0. Document Control

## 0.1 Revision history

| Version | Change |
|---|---|
| 1.0 | Original baseline. A capability list with an undecided architecture. |
| 2.0 | Architecture decided: Rust core, Tauri + Monaco, no containers. Web, mobile and sync added. Introduced new defects, listed in 0.2. |
| 2.1 | Desktop-only 1.0. Four autonomy modes with an explicit write model. One core process per workspace. A release tag on every P0. Roadmap stated in effort, not calendar. |
| 2.2 | Staffing decided. §14.5 is a calendar with milestones, a reserve and a stated sensitivity. R0.1 is named the first public release. |

## 0.2 What changed from v2.0 and why

v2.0 was reviewed against itself. It contained direct contradictions, one arithmetic error, and the same failure it had criticised in v1.0: mandatory scope without a cut line. This revision fixes those defects and records three product decisions taken after that review.

| # | v2.0 defect | v2.1 resolution |
|---|---|---|
| 1 | "1.0" was defined three incompatible ways: P0 as the first usable release, P0 rows spread across 36 weeks of roadmap, and an acceptance list containing P1 and P2 features | Every P0 carries the release that first ships it: **R0.1, R0.2, R0.3 or 1.0** (§14). The acceptance list is split per release (§15). |
| 2 | Web, mobile and sync were P1, so the "first usable release" excluded the headline feature, while the acceptance list still required it | **Decided (D-11): 1.0 is desktop-only.** Web, mobile and sync are post-1.0. They stay specified so that 1.0 forecloses nothing (§5, §6.3, §6.4). |
| 3 | No write model. The document never said whether an agent edit reaches disk before or after review | **Decided (D-12): four autonomy modes, each with a defined write model** (§7.18). |
| 4 | Diagram said the core ran in-process; FR-WS-003 said one process per workspace | **Decided (D-13): one `gade-core` process per open workspace.** The window is a client (§4.2). |
| 5 | Execution tier T1 promised "no writes outside workspace, network off by default" — unenforceable on Windows without the T2 mechanisms | Tiers replaced by a per-OS capability matrix (§7.10). Windows has two tiers: Direct and Sandboxed. |
| 6 | New priority inversion: Autonomous mode was P0 but required the P1 sandbox | Full access runs unsandboxed by explicit choice, with checkpoint, ceilings and a typed acknowledgment (§7.18). The sandbox is an upgrade, not a prerequisite. |
| 7 | Approval matrix allowed file writes in Ask mode, which was defined as making no writes | Matrix rebuilt around the four modes (§9.3). |
| 8 | Benchmark claimed "60 tasks across 10 categories, six each"; the table had 9 categories | Tenth category restored (database and API changes). 10 × 6 = 60 (§11.2). |
| 9 | Rule said "an ID is never reused for different meaning"; 66 of 98 IDs shared with v1.0 had been | Rule corrected (§0.5). **Appendix A** maps every v1.0 ID to its successor or to WITHDRAWN with a reason. **Appendix B** lists the v2.0 IDs withdrawn here. |
| 10 | v1.0 requirements dropped without record: editor context for the agent, desktop change review, model registry, custom workflows, branding, per-project engine switching | Restored as FR-IDE-011, FR-IDE-012, FR-MODEL-012, FR-EXT-008, FR-UI-035, FR-ENG-005. |
| 11 | Sync specified TLS to a pinned host certificate *and* an inner cipher layer, and never said how a host behind NAT reaches the relay | One encryption layer. The host dials out to the relay (§5.3). |
| 12 | The web client relied on a self-signed certificate; browsers refuse service workers on certificate errors | Deferred and recorded as an open item (OQ-06). |
| 13 | Push notifications within 5 s require APNs or FCM, contradicting "no vendor in the path" | Recorded as an open decision (OQ-07), not a requirement. |
| 14 | The local API had no DNS-rebinding, Origin or Host-header requirement | Added (§9.6). |
| 15 | The evaluation harness had no phase, yet a phase exited on a benchmark score | Harness and corpus are R0.2 deliverables (§14.2). |
| 16 | The roadmap gave calendar weeks with no staffing assumption | **Roadmap is stated in effort.** Calendar follows from staffing, which is undecided (§14.1, §14.5). |
| 17 | The first gate compared an unindexed agent with no planning to a terminal agent | Gate rewritten to measure loop mechanics (§14.3). |
| 18 | v1.0 was criticised for 70 P0 requirements against v2.0's 113 | **Withdrawn as a metric.** v1.0 never numbered its security, data, distribution or performance requirements; they were prose bullets, so the two counts are not comparable. The measure that matters is the size of the first release (§14.2). |
| 19 | Invented precision: "~600 lines of Rust", "~40% of total effort", "three requirements that cannot be satisfied simultaneously" | Removed. |
| 20 | macOS and Linux were 1.0 platforms | Windows 11 only at 1.0. Cross-platform remains a design constraint, not a release commitment (D-10). |
| 21 | Staffing was undecided, so the roadmap had no dates | Staffing decided (D-17). The roadmap is a calendar with milestones, a reserve and a stated sensitivity to its main assumption (§14.5). |

## 0.3 What changed from v1.0

Kept for the record. The architecture decisions below stand in v2.1.

| # | v1.0 problem | Resolution |
|---|---|---|
| 1 | Backend was Python + FastAPI, while the open-questions section still asked whether the runtime should be Python or TypeScript | **Rust core, single runtime.** §4.7, D-03 |
| 2 | Docker + WSL2 + Git worktrees on Windows 11: file watching across a 9p mount cannot support incremental indexing | **No container runtime.** Native sandboxing and supervised execution. §7.10 |
| 3 | Electron, and "fork Backboard or Code-OSS?" left as an open question | **Decided: Tauri v2 + Monaco.** No Code-OSS fork. §4.7, §4.8, D-01 |
| 4 | OpenHands adapter was P0, but OpenHands is Python | **Demoted to P2.** Native engine only. D-02 |
| 5 | Multi-agent was P1 while workspace isolation was P0 | **Both P1.** §7.6 |
| 6 | Mobile was out of scope | In scope as a companion client, post-1.0. §2.3, D-08 |
| 7 | No sync model of any kind | Host-authoritative sync, post-1.0. §5 |
| 8 | Event model had 26 names and no delivery semantics | Envelope, ordering, idempotency, schema versioning. §4.5 |
| 9 | Prompt injection was one paragraph with no mechanism | Four layers, the load-bearing one outside the model. §9.4 |
| 10 | Data model listed 26 entities with no relationships | ERD and migration policy. §8 |
| 11 | No memory, CPU or token budget | Explicit budgets. §10 |
| 12 | Benchmark had no corpus, weights or cost normalization | Defined corpus and scoring. §11 |
| 13 | "MIT or Apache-2.0, subject to dependency review" | **Apache-2.0**, with a CI license gate. D-07 |
| 14 | "Install or provision required application-managed runtimes" | **Eliminated.** There are no managed runtimes. §12.2 |

## 0.4 Decision register

Settled. Not to be reopened without a written superseding decision.

| ID | Decision | Consequence |
|---|---|---|
| D-01 | Tauri v2 shell + Monaco editor. No Code-OSS fork, no Electron. | Small installer; no Microsoft marketplace entanglement. |
| D-02 | One agent engine until 1.0: the native Rust engine. The engine interface is versioned; third-party adapters are post-1.0. | The product ships without depending on another project's release cycle. |
| D-03 | Rust is the only runtime. TypeScript exists only as UI source compiled to static assets. | No interpreter, no `node_modules` at run time, no version managers. |
| D-04 | SQLite (bundled) is the only datastore. | Single-file state, trivial backup, no operations. Ceiling in §8.3. |
| D-05 | No container runtime. Native sandboxing, degrading to Direct execution. | Removes the WSL2 filesystem collision. Isolation is a graded capability. |
| D-06 | Host-authoritative sync. No distributed filesystem, no CRDT over file content. | One owner per workspace. Post-1.0. |
| D-07 | Apache-2.0. | Patent grant; compatible with every planned dependency. |
| D-08 | Mobile is a companion client: monitor, approve, review, prompt. Not a full IDE. | Bounds the requirement. Post-1.0. |
| D-09 | Telemetry off by default. No account required. | No vendor service in the trust path. |
| D-10 | **Windows 11 is the only 1.0 platform.** All code is written cross-platform and OS-specific code sits behind the `gade-platform` trait. | macOS and Linux are post-1.0 releases, not ports. |
| D-11 | **1.0 is desktop-only.** Web, mobile and sync follow. | The first release has one rendering engine and one sandbox implementation. |
| D-12 | **Four autonomy modes — Chat, Review, Semi-auto, Full access — and the write model follows the mode.** | §7.18. |
| D-13 | **One `gade-core` process per open workspace.** The window is a client. | Crash isolation; the same binary later runs headless. §4.2 |
| D-14 | **Effort is estimated independently of staffing; the calendar derives from it.** | §14.2 states person-months. §14.5 converts them, and is re-measured at M2 (D-17). |
| D-15 | **Git is a user-environment tool, not a GADE dependency.** GADE runs without it and disables Git features with an explanation. | Same position as Claude Code's desktop app, which requires Git for local sessions on Windows. |
| D-16 | **No language server is bundled in 1.0.** Editor navigation comes from the tree-sitter symbol index; LSP servers are user-configured and post-1.0. | Keeps the zero-runtime promise honest. §4.6 |
| D-17 | **Staffing: one full-time engineer with AI assistance, assumed net leverage about 2×.** R0.1 is the first public release. | §14.5 becomes a calendar with milestones. The assumption is re-measured at month 2, not defended. |

## 0.5 Requirement language, priority and release tags

- **Shall / must** — mandatory. **Should** — required unless a documented exception is approved. **May** — optional.
- **P0** — required for 1.0. Every P0 carries the release that first ships it:
  - **R0.1 — Loop.** Editor plus agent in four modes; every change reviewable or revertible.
  - **R0.2 — Competence.** Index, retrieval, resume, diagnostics, evaluation harness.
  - **R0.3 — Safety.** Injection defenses and the Windows sandbox.
  - **1.0 — Desktop.** Everything P0, hardened and signed.
- **P1** — post-1.0. **P2** — later.
- **Cut rule.** A requirement cannot be added as P0 without naming its release. Adding one to a release removes one from it.
- **IDs.** Unique within a version and never reused for a different meaning from v2.1 on. Mappings across versions are in Appendix A (v1.0 to v2.x) and Appendix B (v2.0 to v2.1). A withdrawn ID is listed there; it is never deleted silently.

---
# 1. Executive Summary

## 1.1 Vision

GADE is a standalone, open-source development environment in which an autonomous agent does real engineering work: reading a codebase, planning, editing across files, running the project, reading its own failures, and correcting them — with the human supervising rather than typing.

Version 1.0 is the desktop application. The same core will later serve a browser and a phone. Those surfaces are specified in this document and scheduled after 1.0.

## 1.2 Product principle

**One binary, one state — and nothing lands that the user did not agree to.**

The product is a Rust core that owns the workspace, the agent, and the data. The window is a client of that core. Three consequences are binding:

1. **No runtime to install.** The application does not require Python, Node, Docker, a JDK or a package manager. If the user has to install a runtime to use the product, the product has failed.
2. **No authoritative state in the window.** Sessions, changes, approvals and journal live in the core's database. Closing a window never loses work, and a core crash never takes the editor down.
3. **Every change is the user's decision, by mode.** In Review mode nothing reaches disk until it is accepted. In the modes that write directly, every write is journaled, shown immediately, and revertible. The mode is always visible.

## 1.3 Objectives

| ID | Objective | Measure |
|---|---|---|
| O-1 | Autonomous task completion | ≥ 70% weighted benchmark score at ≤ 1.25× reference cost, with the unattended completion rate reported alongside (§11). A target, not a release blocker. |
| O-2 | Interactive latency | Keystroke-to-paint ≤ 16 ms at 10k lines (§10.1) |
| O-3 | Zero runtime dependencies | Clean install on stock Windows 11 with no developer toolchain, verified in CI (§12.2) |
| O-4 | Write-model integrity | Every agent change reviewable before it lands, or revertible after, in every mode (§7.18) |
| O-5 | Replaceable engine | A third-party engine can be built against the published interface without forking the core (§4.4) |
| O-6 | Honest parity | Benchmark score published with corpus, weights, intervals and cost; no unmeasured claims (§11.4) |

## 1.4 Definition of success

A developer opens an unfamiliar repository and describes a feature in Review mode. The agent proposes changes to nine files. The developer rejects two hunks with a comment, accepts the rest, and chooses *Accept all and verify*. Tests run; one fails. The developer switches to Semi-auto, the agent fixes the failure, the change appears in the diff panel, and the developer commits.

Every change was visible, attributed and revertible. Nothing reached the disk that the developer did not agree to.

Later — after 1.0 — the same session is supervised from a phone.

---
# 2. Scope

## 2.1 In scope, by release

| Area | Scope | Release |
|---|---|---|
| Rust core | Workspace, journal, event log, agent runtime, tools, providers, execution | 1.0 |
| Desktop app | Windows 11; full IDE surface | 1.0 |
| Desktop app | macOS 13+, Linux; same surface, same source | Post-1.0 |
| Editor | Monaco-based; multi-language; symbol-index navigation | 1.0 |
| Agent | Four autonomy modes; planning; verification; recovery; resume | 1.0 |
| Write model | Proposals, journal, checkpoint, session revert, write lease | 1.0 |
| Execution | Direct and Sandboxed tiers; limits; process-tree kill | 1.0 |
| Git | Status, diff, stage, commit, branch, log; approval on high-impact operations | 1.0 |
| Indexing | Structure, symbols, full text; incremental; hybrid retrieval | 1.0 |
| Diagnostics | Project command output in one Problems panel | 1.0 |
| Memory | Project memory as plain-text files in the workspace | 1.0 |
| Security | Secrets, approval policy, audit, injection defenses | 1.0 |
| Customization | Prompts, configuration, themes, keybindings | 1.0 |
| Evaluation | Harness and 60-task corpus | 1.0 |
| Web app | Full IDE surface in a browser, served by the core | Post-1.0 |
| Mobile app | Monitoring, approval, diff review, prompting, notifications | Post-1.0 |
| Sync | Pairing, relay, encrypted transport, offline tolerance | Post-1.0 |
| MCP | Client, server lifecycle, permissions, audit | Post-1.0 |
| Multi-agent | Parallel agents in Git worktrees | Post-1.0 |
| Browser automation | Embedded browser pane for agents | Post-1.0 |
| Skills and plugins | Reusable instruction bundles; third-party tools | Post-1.0 |
| Language servers | User-configured LSP servers | Post-1.0 |

## 2.2 Out of scope

Excluded for a reason, not for lack of ambition.

| Excluded | Reason |
|---|---|
| Training or fine-tuning foundation models | Not the product. Consumes the output of model labs. |
| A proprietary inference service | Contradicts D-09 and the open-source mandate. |
| Replacing Git | Git is the substrate; reimplementing it is not value. |
| Container orchestration (Docker, Podman, Kubernetes) | Contradicts D-05 and creates the WSL2 filesystem collision. |
| An extension marketplace | Distribution infrastructure, not a development environment. |
| Enterprise SSO, SCIM, organisation billing | No organisation is the customer. |
| A full IDE on mobile | See D-08 and §2.3. |
| Real-time multi-user editing of the same file | Requires CRDT over files, which contradicts D-06. Two humans in one workspace is not a supported scenario. |
| Bundling a browser engine | Adds roughly 150 MB and a second update channel. |

## 2.3 Platform capability matrix

**1.0 ships the Desktop column only.** The Web and Mobile columns are normative for the releases that ship them. They are specified now so that nothing in 1.0 forecloses them.

| Capability | Desktop | Web | Mobile |
|---|---|---|---|
| Open workspace | Yes (local) | Yes (remote host only) | Yes (remote host only) |
| Full editor | Yes | Yes | No — single file, syntax only |
| Symbol navigation | Yes | Yes | No |
| Run agent | Yes (local core) | Yes (via host) | Yes (via host) |
| Review and accept changes | Yes | Yes | Yes — per hunk |
| Approve / deny actions | Yes | Yes | Yes — primary mobile use case |
| Switch autonomy mode | Yes | Yes | To a less permissive mode only |
| Terminal | Yes | Yes | Read-only log view |
| Git operations | Full | Full | Commit, push, revert |
| Manage models | Yes | Yes | Read-only |
| Manage MCP servers | Yes | Yes | Read-only |
| Edit memory | Yes | Yes | Read-only |
| Push notifications | Not needed | Web Push (opt-in) | Native |
| Offline capability | Full | Cached session view | Cached session view |
| Multi-agent board | Yes | Yes | Monitoring |

**Rationale for the mobile column.** An agentic IDE's bottleneck is not typing. It is the time between "the agent needs a decision" and "a human decides". That interval is where mobile creates value. Shipping an editor into a 6-inch viewport creates negative value.

**Rationale for the mode restriction on mobile.** Switching to a *less* permissive mode is always safe from any device. Moving to a *more* permissive one is a security-relevant decision and is done where the user can see the whole session (FR-WRITE-007).

---
# 3. Users and Journeys

## 3.1 Personas

| ID | Persona | Primary need | Primary surface |
|---|---|---|---|
| P-1 | Independent developer | Delegate multi-file work; verify it | Desktop |
| P-2 | Tech lead / reviewer | Understand and gate what agents did | Desktop + mobile |
| P-3 | Developer away from desk | Unblock a running task | Mobile (post-1.0) |
| P-4 | Agent/tooling developer | Replace or extend the engine | Desktop + source |
| P-5 | Developer on a second machine | Continue a session from elsewhere | Web (post-1.0) |

## 3.2 User journeys

### UC-001 — Open and understand a repository
User opens a folder. Core indexes it incrementally. User asks "what is this and where do I start?" Agent answers from the index and cites files by path and line. No model call contains the full repository.

### UC-002 — Implement a feature
User states the feature. Agent produces a plan with tasks and completion conditions, then executes: reads, edits, runs tests, reads failures, corrects, re-runs. Every write is reviewable. Final report lists files changed, commands run, tests passed, and anything unresolved.

### UC-003 — Fix a reported bug
User pastes a stack trace. Agent locates the failure site, forms a hypothesis, writes a failing test first where feasible, fixes, and proves the test passes.

### UC-009 — Review every change before it lands

The user works in Review mode. The agent proposes changes to four files. The user rejects two hunks with a comment and the agent revises. The user chooses *Accept all and verify*; tests run and one fails; the agent proposes the fix as a new proposal. Nothing reached the disk that the user did not accept.

### UC-004 — Supervise from a phone *(post-1.0)*
Agent hits a `git push` approval gate. Phone receives a push notification. User opens the session, sees the diff summary and the exact command, approves. Desktop shows the approval in real time as already granted. No duplicate prompt.

### UC-005 — Continue on another machine *(post-1.0)*
User leaves the office mid-task. On a laptop, opens the web client, pairs with the home host, and sees the live session mid-execution — same event log, same scroll position, same pending approval.

### UC-006 — Run two agents in parallel *(P1)*
Coordinator splits a task. Each worker gets an isolated Git worktree. Coordinator reviews both diffs and integrates. Conflicts surface as a merge review, never as silent overwrite.

### UC-007 — Replace the engine *(P2)*
Developer implements the engine trait, registers it, and selects it per project. UI behavior is unchanged because the UI consumes normalized events only.

### UC-008 — Audit what happened
User opens the audit log, filters to `tool.completed` for the last week, and exports a signed JSON record of every command executed and every approval granted.

---

# 4. Architecture

## 4.1 Principles

| # | Principle | Enforcement |
|---|---|---|
| A-1 | One runtime, one language for core logic | CI fails on any non-Rust build step producing a runtime artifact |
| A-2 | Core owns all state; clients are projections | Clients hold no authoritative data; they hold a cache with a sequence watermark |
| A-3 | Every subsystem sits behind a versioned trait | Public traits are semver'd; breaking change requires a major version |
| A-4 | Offline-first on desktop | Core is fully functional with no network |
| A-5 | No silent side effects | Every mutating action produces an event and an audit record |
| A-6 | Failure is data | Errors are structured, typed, and recoverable; no string-matched control flow |
| A-7 | Bounded everything | Every queue, buffer, log, and context window has a configured ceiling |
| A-8 | Cross-platform from the first commit | OS-specific code isolated behind a `platform` trait with a test double |

## 4.2 Runtime topology

```mermaid
flowchart TB
    subgraph Now["1.0 — desktop"]
        W1[Window<br/>Tauri + Monaco] -- "named pipe" --> C1[gade-core<br/>one process per workspace]
        C1 --- DB[(SQLite<br/>WAL)]
        C1 --- FS[Workspace files]
    end

    subgraph Later["Post-1.0 — surfaces (section 5)"]
        W2[Web app] -- WSS --> C2[gade-core<br/>host]
        M[Mobile app] -- WSS --> R[gade-relay<br/>ciphertext only]
        C2 -- "outbound, NAT-safe" --> R
    end
```

**One core process per workspace (D-13).** Each open workspace has its own `gade-core` process, its own database and its own event logs. The window is a client: it connects over a local named pipe, subscribes to events and sends commands. The product shape is Claude Code's: each project independent, with its own context and its own changes. Running the core as a separate process buys three things an in-process core cannot:

- **Crash isolation.** A panic in the indexer or the agent loop does not take the editor down. The window reports the failure and offers to restart the core and resume from the event log.
- **Independent lifetimes.** The core can outlive the window. That is what makes background sessions, and later remote clients, possible without re-architecting.
- **One binary, two roles.** The same `gade-core` executable is a desktop sidecar now and a headless server later. No server code runs in the window process.

**Sessions within a core.** A core hosts any number of sessions. Each has its own context, event log and mode. A session may change files only while it holds the workspace's *write lease*, and there is one lease per checkout (FR-WRITE-006). Chat sessions never need it. Parallel writing sessions require Git worktrees, which are post-1.0.

**Host model (post-1.0).** Each workspace has exactly one host: the process that owns the files and runs the agent. On desktop the host is the local core. For web and mobile the host is whichever machine the user nominated — their desktop, or a self-hosted core on a server.

**Why not peer-to-peer file sync.** Three devices editing one working tree through CRDTs is a distributed-systems project with a conflict model no user can reason about. Host-authoritative means the file system has exactly one writer. Conflicts exist only in the control plane, where they are cheap.

**Relay (post-1.0).** `gade-relay` is a stateless forwarder. It sees connection metadata and TLS ciphertext and cannot decrypt prompts, code or keys. Users may run it on a VPS, on a Raspberry Pi, or not at all.
## 4.3 Component map

| Crate | Responsibility | Depends on |
|---|---|---|
| `gade-core` | Composition root, lifecycle, config | all below |
| `gade-workspace` | File I/O, atomic writes, watchers, ignore rules | `platform` |
| `gade-index` | Tree-sitter parsing, symbol graph, FTS5 index | `workspace` |
| `gade-agent` | Loop, planning, context assembly, verification | `index`, `model`, `tools` |
| `gade-engine-api` | Engine trait, event types, schema versions | none |
| `gade-model` | Provider adapters, routing, streaming, accounting | none |
| `gade-tools` | Tool registry, schemas, execution, approval gates | `exec`, `workspace` |
| `gade-exec` | Process spawn, sandbox, limits, output capture | `platform` |
| `gade-git` | Status, diff, stage, commit, worktree, rollback | `workspace` |
| `gade-mcp` | MCP client, stdio + HTTP transports, lifecycle | `exec` |
| `gade-memory` | Scoped storage, retrieval, compaction | `index` |
| `gade-sync` | Session log, client protocol, pairing, crypto (post-1.0) | `engine-api` |
| `gade-server` | Local HTTP/WS API, auth, static assets for the web client (post-1.0) | `core` |
| `gade-relay` | Encrypted forwarder, standalone binary (post-1.0) | none |
| `gade-platform` | OS abstraction: sandbox, keystore, notify, paths | none |

**Rule.** No crate may depend on `gade-server`. The server is a transport adapter, not a layer. This keeps the desktop app free of HTTP overhead and prevents the v1 mistake of making the UI depend on a network stack that happens to be loopback.

## 4.4 Engine interface

The engine boundary is the single most important abstraction in the product: it is what makes "replaceable" a claim rather than a slogan. It is versioned, published, and stable.

```rust
#[async_trait]
pub trait Engine: Send + Sync {
    fn descriptor(&self) -> EngineDescriptor;
    async fn create_session(&self, req: SessionRequest) -> Result<SessionId>;
    async fn submit(&self, id: SessionId, input: UserInput) -> Result<TurnId>;
    async fn pause(&self, id: SessionId) -> Result<()>;
    async fn resume(&self, id: SessionId) -> Result<()>;
    async fn cancel(&self, id: SessionId, mode: CancelMode) -> Result<()>;
    async fn resolve_approval(&self, id: SessionId, decision: ApprovalDecision) -> Result<()>;
    fn subscribe(&self, id: SessionId) -> EventStream;
    async fn snapshot(&self, id: SessionId) -> Result<EngineSnapshot>;
    async fn restore(&self, snap: EngineSnapshot) -> Result<SessionId>;
}
```

**Requirements**

| ID | Requirement | Priority |
|---|---|---|
| FR-ENG-001 | The engine trait shall be published as a standalone crate with semantic versioning and a compatibility suite that any third party can run. | P0 · 1.0 |
| FR-ENG-002 | The UI shall consume only normalized events (§4.5). No UI code may branch on engine identity. | P0 · R0.1 |
| FR-ENG-003 | `snapshot`/`restore` shall be sufficient to resume a session after process death, including the current turn and pending approvals. | P0 · R0.2 |
| FR-ENG-004 | A second engine implementation shall be loadable without recompiling the core (dynamic library or out-of-process adapter). | P2 |
| FR-ENG-005 | The active engine shall be selectable per workspace. *[v1 FR-ORCH-010]* | P2 |

## 4.5 Event model

v1 listed 26 event names and stopped. Names are the easy part; the guarantees are what a resumable, multi-device system actually depends on.

**Envelope.** Every event carries:

| Field | Type | Purpose |
|---|---|---|
| `schema` | `u16` | Event schema version. Additive changes increment minor; clients must ignore unknown fields. |
| `id` | `EventId` (ULID) | Globally unique, time-sortable. |
| `seq` | `u64` | Per-session monotonic. Dense. The resume cursor. |
| `ts` | `i64` | Wall-clock UTC in milliseconds, for display and correlation. Never used for ordering; ordering is by `seq`. Durations use a separate monotonic clock. |
| `session` | `SessionId` | |
| `project` | `ProjectId` | |
| `agent` | `Option<AgentId>` | |
| `causation` | `Option<EventId>` | The event that caused this one. Enables causal trees in the UI. |
| `idem` | `Option<IdempotencyKey>` | Present on any event representing a side effect. |
| `payload` | tagged union | Type-specific. |

**Event types (v1 set)**

`session.created`, `session.updated`, `session.completed`, `message.created`, `agent.started`, `agent.thinking`, `agent.paused`, `agent.resumed`, `agent.cancelled`, `plan.created`, `plan.revised`, `task.created`, `task.started`, `task.completed`, `task.failed`, `tool.requested`, `tool.started`, `tool.completed`, `tool.failed`, `approval.required`, `approval.resolved`, `execution.started`, `execution.output`, `execution.exited`, `file.changed`, `diff.created`, `context.compacted`, `usage.recorded`, `error.raised`.

**Delivery semantics — normative**

| ID | Requirement | Priority |
|---|---|---|
| FR-EVT-001 | Delivery shall be at-least-once per subscriber, ordered by `seq` within a session. Clients deduplicate by `id`. | P0 · R0.1 |
| FR-EVT-002 | A client reconnecting with `last_seq = N` shall receive all events with `seq > N`, or a snapshot plus the delta, whichever is smaller. | P0 · R0.1 |
| FR-EVT-003 | Side-effecting events shall carry an idempotency key; replay shall not re-execute the effect. | P0 · R0.1 |
| FR-EVT-004 | The log shall be compacted by snapshotting at a configurable interval (default: every 1,000 events or 10 MB) without changing observable order. | P1 |
| FR-EVT-005 | Unknown event types and unknown fields shall be ignored, never treated as errors. Forward compatibility is mandatory for multi-device version skew. | P0 · R0.1 |
| FR-EVT-006 | A client more than one schema major version behind shall receive an explicit upgrade-required error, not silent misbehavior. | P1 |

## 4.6 Dependency policy

"No other dependency" cannot mean zero crates. TLS, cryptography, SQLite and a webview cannot be responsibly reimplemented. It means **zero external runtime dependencies and a small, audited, pinned set of direct dependencies.** This section makes that testable.

| Tier | Meaning | Rules |
|---|---|---|
| T0 — Runtime | Anything the user must install to run the product | **None permitted.** No Python, Node, JVM, .NET, Docker, package manager or browser download. |
| T1 — Direct crates | Compiled into the binary | Allow-listed. Pinned. Audited. Each addition needs a written justification in `docs/deps.md`. |
| T2 — Build-only | Used to produce assets, never shipped | TypeScript, Vite. Absent from the release artifact. |
| T3 — Platform | Provided by the OS | WebView2 on Windows 11 (preinstalled), Credential Manager, notification service. |

**What this policy does not cover.** GADE needs no runtime. The user's *project* needs its own toolchain — cargo for a Rust project, Node for a TypeScript project — and the agent runs that toolchain. That is the project's dependency, not GADE's. Two tools sit on the boundary and are called out rather than hidden:

- **Git** is optional (D-15). GADE runs without it and disables Git features with an explanation.
- **Language servers** are never bundled in 1.0 (D-16). Go-to-definition and rename come from the tree-sitter symbol index. A user who configures an LSP server that needs Node or Python has chosen to install it.

**T1 baseline (v2.1).** `tokio`, `serde`, `serde_json`, `rusqlite` (bundled), `rustls`, `aws-lc-rs`, `reqwest`, `axum`, `tree-sitter` and grammars, `gix`, `similar`, `tracing`, `zeroize`, `argon2`, `chacha20poly1305`, `x25519-dalek`, `hkdf`, `ed25519-dalek`, `notify`, `rayon`, `portable-pty`, `ulid`, `tauri`. Post-1.0 additions: `tokio-tungstenite`, `postcard`, a QR-code crate.

Transitive dependencies are whatever these pull in — several hundred crates — and are covered by the same pinning and audit. The allow-list governs *direct* dependencies. v2.0 listed 19 crates and omitted the PTY, the update-signing key, the event identifier and the key derivation that its own requirements needed; that list was incomplete.

**Forbidden, permanently:** any package manager at run time; any auto-update service that can push code the user's client cannot verify; any telemetry SDK; any cloud SDK; any bundled browser engine; any background service installed outside the application's own directory.

| ID | Requirement | Priority |
|---|---|---|
| FR-DEP-001 | CI shall build the release artifact in an environment with no language runtime other than the Rust toolchain and shall assert the artifact's dynamic-library set. | P0 · 1.0 |
| FR-DEP-002 | `cargo deny` shall gate licenses (allow-list: Apache-2.0, MIT, BSD-2, BSD-3, ISC, Unicode-DFS, Zlib) and block unmaintained or yanked crates. | P0 · R0.1 |
| FR-DEP-003 | `cargo vet` shall record an audit for every direct dependency before a release tag. | P1 |
| FR-DEP-004 | The release artifact should not exceed 25 MB compressed per platform. Exceeding it requires an ADR. | P1 |
| FR-DEP-005 | Adding a runtime dependency is forbidden (D-03). Adding a direct crate requires an ADR and a release note. | P1 |
| FR-DEP-006 | Wire types between core and window shall be defined once, in Rust. TypeScript types and decoders shall be generated from them at build time. No hand-written second copy. | P0 · R0.1 |
## 4.7 Technology stack — final

| Concern | Choice | Why this and not the obvious alternative |
|---|---|---|
| Core language | Rust (2021 edition) | Memory safety without garbage-collection pauses; one static binary; no runtime. |
| Async runtime | Tokio | De facto standard; `axum`, `reqwest` and `notify` assume it. |
| Desktop shell | Tauri v2 | Uses the OS WebView instead of bundling Chromium: a small installer and one codebase for desktop and, later, mobile. |
| UI framework | React + TypeScript, built with Vite | Largest ecosystem for editor-adjacent components; replaceable by a team. |
| Editor | Monaco | The only MIT-licensed editor with IDE-grade multi-cursor, folding and accessibility work already done. |
| Language intelligence | tree-sitter symbol index; user-configured LSP servers (post-1.0) | No language server is bundled (D-16). |
| Database | SQLite via `rusqlite` (bundled) | Embedded, WAL, FTS5 built in. No server process. |
| Search | SQLite FTS5 + tree-sitter | No embedding service, no vector database, no network. |
| Git | `gix` for reads and routine writes; shells out to `git` where `gix` falls short (worktrees, hooks) | Pure Rust where it is mature. Degrades gracefully if `git` is absent (D-15). |
| HTTP client | `reqwest` + `rustls` | No OpenSSL, no system TLS variance. |
| Terminal | ConPTY through `portable-pty` | A real PTY; bought, not built (R-08). |
| Crypto | `aws-lc-rs`, `chacha20poly1305`, `x25519-dalek`, `hkdf`, `ed25519-dalek`, `argon2` | Audited primitives. No custom constructions. |
| Secrets | OS keystore; fallback to an Argon2id-encrypted vault | Windows Credential Manager, macOS Keychain, libsecret. |
| WebView | WebView2 | Preinstalled on Windows 11. 1.0 ships and tests one engine (D-11). |
| Packaging | Tauri bundler | MSI and portable ZIP at 1.0; DMG, AppImage, deb, rpm later. |
| Updates | Signed manifest, verified by the client | No mandatory server; self-hostable manifest URL. |
## 4.8 Rejected alternatives

Recorded so the decisions are not re-litigated from memory.

| Rejected | Why |
|---|---|
| **Electron** | Bundles Chromium and Node. Ships a 400 MB app, a second runtime to patch, and a `node_modules` supply chain — three violations of the stated constraint. |
| **Code-OSS fork** | Inherits Microsoft's marketplace terms and non-redistributable extensions, plus a VS Code-scale maintenance burden. It is a product built on someone else's product, which is precisely what the project exists to avoid. |
| **Rust-native UI (egui / Slint / iced)** | Correct for many apps; wrong for a code editor. Text shaping, IME, accessibility, and multi-cursor editing at scale are years of work that Monaco already did. Also no web/mobile story. |
| **Python + FastAPI gateway (v1)** | Second runtime, second packaging problem, and the GIL between the UI and the agent loop. Deleted. |
| **Docker / WSL2 isolation** | On Windows this puts the workspace behind a 9p/virtio mount, where file-change notification is lossy and slow — directly incompatible with incremental indexing. Replaced by native sandboxing. |
| **Playwright for browser automation** | Requires Node and a downloaded Chromium. Replaced by the OS WebView driven over CDP (Windows/macOS) or a detected local browser (Linux). |
| **PostgreSQL** | A second process to install and administer, for a single-user local app. SQLite's ceiling is documented and far above this workload. |
| **Vector database** | Not needed for v1. FTS5 plus a symbol graph covers code retrieval better than embeddings do, and adds no service, no model, and no cold-start cost. Vector search is P2 behind the same retrieval interface. |
| **CRDT for file content** | Solves concurrent human editing, a scenario that cannot occur in a host-authoritative model. Cost is a distributed filesystem; benefit is zero. |

---

# 5. Sync and Multi-Device

**Status: post-1.0 (P1).** Nothing in this section is required for the desktop release. It is specified now because it constrains 1.0: the event log, the process boundary and the rule that the window holds no authoritative state exist so that this section can be built without re-architecting.

## 5.1 Model

| Concept | Definition |
|---|---|
| Host | The single process that owns a workspace's files and runs its agent. |
| Client | Any surface that observes or controls a host. Holds a cache, never the truth. |
| Session log | Append-only, ordered event stream per session, persisted in the host's SQLite. |
| Cursor | `(session_id, last_seq)` — the only client state that matters for resync. |
| Pairing | A one-time, out-of-band key exchange that authorises a device. |

## 5.2 Pairing

| ID | Requirement | Priority |
|---|---|---|
| FR-SYNC-001 | Pairing shall be initiated by the host and completed by scanning a QR code or entering a six-word phrase, transferring the host's X25519 public key and a single-use 128-bit secret. | P1 |
| FR-SYNC-002 | Pairing shall complete in under 15 seconds on a phone, with no account creation and no vendor service. | P1 |
| FR-SYNC-003 | Each device shall receive a distinct key pair and a device record; revoking one device shall not invalidate others. | P1 |
| FR-SYNC-004 | Pairing shall be refused after three failed attempts within ten minutes, with backoff persisted across restarts. | P1 |

## 5.3 Transport and encryption

| ID | Requirement | Priority |
|---|---|---|
| FR-SYNC-010 | All client-to-host traffic shall use TLS 1.3 (`rustls`). The host certificate is self-signed and pinned at pairing. Through a relay, the client opens its TLS session **to the host** through a relay tunnel, so the relay carries TLS ciphertext and nothing else. There is exactly one encryption layer. | P1 |
| FR-SYNC-011 | The relay shall be unable to decrypt payloads. It shall forward frames and connection metadata only. | P1 |
| FR-SYNC-012 | The protocol shall be binary-framed, not JSON, to keep a mobile event stream under 2 KB/s when idle. Decoders for the web client are generated from the Rust types (FR-DEP-006). | P1 |
| FR-SYNC-013 | A workspace checkout has one write lease (FR-WRITE-006). **Control operations — approve, deny, pause, cancel, comment — are permitted from every paired device regardless of who holds the lease.** Approving from a phone while the desktop holds the lease is the primary mobile use case, not a conflict. | P1 |
| FR-SYNC-014 | A host behind NAT shall maintain an outbound connection to the relay, identified by a random workspace identifier. The relay matches clients to hosts by that identifier, never by IP address. | P1 |
| FR-SYNC-015 | On a LAN, clients shall discover the host by mDNS. Discovery is never authorisation: pairing remains mandatory. | P1 |

**Open: browser transport (OQ-06).** Native clients pin the host certificate. Browsers do not. A self-signed certificate produces a full-page interstitial, and Chromium refuses to register service workers on certificate errors, which removes Web Push and offline caching. The web client therefore needs either same-machine `localhost`, which is a secure context by default, or a host with a publicly trusted certificate. This is decided when the surfaces release is designed, not now.

**Open: notifications (OQ-07).** v2.0 required a push notification within five seconds and, in the same document, that no vendor service be in the trust path. Those cannot both hold: sub-five-second delivery on iOS means APNs, and on Android without FCM it means a persistent socket paid for in battery. The channel is undecided. It is not a requirement until it is.

## 5.4 Protocol operations

Client to host: `Hello{device, last_seq}`, `RequestSnapshot{session}`, `Submit{input}`, `Approve{id, decision}`, `Cancel{session}`, `Pause`, `Resume`, `Comment{id, text}`, `PatchFile{path, base_hash, patch}` (web and desktop only), `SetModel`, `Ping`.

Host to client: `Welcome{host_info, schema_range}`, `Event{…}`, `Snapshot{session, events[], watermark}`, `Presence{clients[]}`, `Error{code, detail}`, `Pong`.

Host to relay (post-1.0, outbound): `Register{workspace_id}`, `Frame{…}`, `Keepalive`.

## 5.5 Consistency rules

| ID | Requirement | Priority |
|---|---|---|
| FR-SYNC-020 | File content shall never be merged automatically across clients. A write from a client that does not hold the write lease is rejected with `STALE_BASE` and the current hash. | P1 |
| FR-SYNC-021 | Control-plane state — messages, tasks, approvals — converges by total order of `seq`. There is no last-writer-wins. | P1 |
| FR-SYNC-022 | An approval resolved on any device shall appear on every device within 500 ms and shall be idempotent; a second device cannot resolve the same approval again. | P1 |
| FR-SYNC-023 | A client shall show a staleness indicator when its cursor is more than five seconds of host time behind. | P1 |
| FR-SYNC-024 | A remote client may switch a session to a **less** permissive mode at any time and shall be refused a switch to a more permissive one (FR-WRITE-007). | P1 |

## 5.6 Offline and degradation

| ID | Requirement | Priority |
|---|---|---|
| FR-SYNC-030 | A disconnected client shall show the last known session state with an explicit offline banner and the age of that state. It shall never present stale data as live. | P1 |
| FR-SYNC-031 | Prompts composed offline shall be queued locally with a client-side identifier and delivered on reconnect, or discarded after a configurable time to live (default 24 hours). | P1 |
| FR-SYNC-032 | The host shall queue notifications for offline devices and deliver them on reconnect, in order. | P2 |
| FR-SYNC-033 | If the host is unreachable, web and mobile clients shall say so and shall state that no agent can run without a host. | P2 |

---
# 6. User Interface

## 6.1 Desktop layout

```
┌──┬───────────────┬───────────────────────────┬─────────────────────┐
│  │               │                           │  Session            │
│ N│  Explorer     │  Editor group             │  ─────────────      │
│ a│               │  (tabs, split, Monaco)    │  Plan / Tasks       │
│ v│               │                           │  Tool calls         │
│  │               │                           │  Approvals          │
│  ├───────────────┴───────────────────────────┴─────────────────────┤
│  │  Panel: Terminal · Problems · Output · Diff · Agents           │
└──┴────────────────────────────────────────────────────────────────┘
```

Four regions, all resizable, all keyboard-reachable, all state persisted per workspace: navigation rail, explorer, editor group, session panel, plus a bottom panel with tabs.

## 6.2 Interaction model

The agent is a participant in the workspace, not a chat sidebar bolted onto an editor. Three rules follow:

1. **Every agent action is addressable.** A file edit links to the diff; a diff links to the file and line; a failed command links to its full output. No dead-end text in the transcript.
2. **Approvals are modal to the task, not to the app.** A pending approval blocks only the action that needs it. The user can keep editing other files while an approval waits.
3. **The transcript is a log, not a conversation.** It is append-only, collapsible by turn, and filterable by kind (message / tool / file / error). Chat bubbles are wrong for this.
4. **The mode is always visible.** The current autonomy mode (§7.18) and execution tier sit in the status bar. Changing either is one click and never buried in a menu.

## 6.3 Web surface

**Status: post-1.0 (P1).**

Identical feature set to desktop except: no local workspace, no local terminal process, and no OS keystore (secrets are entered per session and never persisted in the browser). The web bundle is served by `gade-core` itself, so a user with a server install gets a web IDE with zero extra deployment.

| ID | Requirement | Priority |
|---|---|---|
| FR-UI-001 | The web client shall be served by the host at `https://<host>:<port>/` with no separate web server, CDN, or build step at deploy time. | P1 |
| FR-UI-002 | The web client shall load Monaco language modes lazily; the initial bundle shall not exceed 300 KB gzipped. | P1 |
| FR-UI-003 | The web client shall function in Chrome, Edge, Firefox, and Safari at their current stable versions, and shall display a blocking, specific error on unsupported engines rather than failing silently. | P1 |

## 6.4 Mobile surface

**Status: post-1.0 (P1).**

Four screens. Not a shrunken IDE.

| Screen | Contents |
|---|---|
| Sessions | Active and recent sessions across all workspaces, with live status (running / waiting on you / idle / failed). |
| Session detail | Event stream, collapsed by turn. Tool calls expand to command + output. Diffs open full-screen with per-hunk accept/reject. |
| Approvals | Queue of pending decisions with risk class, exact command or patch, and approve / deny / approve-with-edit. |
| Settings | Read-only model, MCP, and memory views; notification rules; paired devices. |

| ID | Requirement | Priority |
|---|---|---|
| FR-UI-010 | The mobile client shall deliver a push notification within 5 seconds of an `approval.required` event, containing the action summary and a deep link to the approval. | P1 |
| FR-UI-011 | Approval shall be completable in ≤ 3 taps from the notification, including biometric confirmation for high-risk actions. | P1 |
| FR-UI-012 | The mobile client shall support per-hunk accept/reject on diffs; a rejected hunk shall produce a structured comment back to the agent. | P1 |
| FR-UI-013 | The mobile client shall not attempt to render files above 2 MB; it shall show a summary card with an "open on desktop" action. | P1 |
| FR-UI-014 | The mobile client shall handle a full event burst of 200 events/s without dropping frames or losing ordering. | P1 |

## 6.5 Rendering and responsiveness rules

"Fast and responsive" is not a design intention; it is a set of implementation constraints. These are mandatory.

| ID | Rule | Why | Priority |
|---|---|---|---|
| FR-UI-020 | All lists (files, events, tasks, search results) shall be virtualized. No unbounded DOM. | P0 · R0.1 |
| FR-UI-021 | Streaming model output shall be coalesced into animation frames; the transcript shall re-render at most once per frame, never per token. | P0 · R0.1 |
| FR-UI-022 | Diff computation shall run in a Web Worker, never on the main thread. | P0 · R0.1 |
| FR-UI-023 | Monaco models shall be created once per file path and reused across tab switches; models shall be disposed only on file close. | P0 · R0.1 |
| FR-UI-024 | No layout reads (`getBoundingClientRect`, `offsetHeight`) inside scroll or resize handlers without `requestAnimationFrame` batching. | P0 · R0.1 |
| FR-UI-025 | The app shall remain at ≥ 55 fps while an agent is streaming and indexing concurrently. | P0 · 1.0 |
| FR-UI-026 | All destructive and irreversible actions shall be undoable for at least 10 seconds after confirmation, or shall require explicit typed confirmation. | P1 |

## 6.6 Theming and accessibility

| ID | Requirement | Priority |
|---|---|---|
| FR-UI-030 | Light, dark, and system-following themes; a token-based theme format that users can author and share. | P0 · R0.1 |
| FR-UI-031 | WCAG 2.2 AA for application chrome: contrast of at least 4.5:1 for text and 3:1 for control boundaries, full keyboard operation, visible focus, and a reduced-motion path. The editor follows Monaco's upstream accessibility; gaps are tracked, not hidden. | P0 · 1.0 |
| FR-UI-032 | Screen reader announcements for agent state transitions (`approval.required`, `task.failed`, `execution.exited` non-zero) via a polite live region. | P1 |
| FR-UI-033 | Full remapping of every command; no shortcut may be unremappable. | P1 |
| FR-UI-034 | UI strings externalized; RTL layout supported. English ships first; the architecture must not assume LTR. | P2 |
| FR-UI-035 | Users shall be able to change the application name, logo and icon through configuration and source-level branding. *[v1 FR-DESK-007]* | P2 |

---

# 7. Functional Requirements

Format: `ID | Requirement | Priority`. A P0 priority carries the release that first ships the requirement (§14). Requirements marked *[v1 FR-…]* carry the intent of that v1.0 requirement; the full mapping is in Appendix A.

## 7.1 Workspace and project lifecycle

| ID | Requirement | Priority |
|---|---|---|
| FR-WS-001 | Open an existing directory as a workspace; create a new one; clone a repository. *[v1 FR-DESK-004]* | P0 · R0.1 |
| FR-WS-002 | Maintain a recent-workspaces list with per-workspace window state, open tabs and full editor state: open files, cursor, selection, scroll position and folds, restored exactly after restart. | P0 · R0.1 |
| FR-WS-003 | Support several workspaces open at once, each served by its own `gade-core` process with its own database (§4.2). R0.1 runs one workspace per window; simultaneous workspaces arrive in R0.2. | P0 · R0.2 |
| FR-WS-004 | Respect `.gitignore`, `.gadeignore`, and a configurable exclusion list for indexing, search, and watching. *[v1 FR-INDEX-005]* | P0 · R0.1 |
| FR-WS-005 | All file writes performed by the agent shall be atomic (temp file + rename) and journaled with the pre-image hash, enabling rollback independent of Git. | P0 · R0.1 |
| FR-WS-006 | Detect external file changes and reconcile them without clobbering unsaved editor buffers; on conflict, stop and show both versions. An assisted three-way merge view is post-1.0. | P0 · R0.1 |
| FR-WS-007 | Operate on network shares and case-insensitive file systems without corrupting path identity. | P1 |
| FR-WS-008 | Refuse to open a workspace on a path the process cannot write, with a specific, actionable error. | P0 · R0.1 |

## 7.2 Editor

| ID | Requirement | Priority |
|---|---|---|
| FR-IDE-001 | Integrated Monaco editor with syntax highlighting. R0.1: TypeScript, JavaScript, Python, Rust, Go, JSON, YAML, TOML, Markdown, HTML, CSS and Shell. By 1.0 add Java, Kotlin, C, C++, C#, PHP, Ruby, SQL and Dockerfile. *[v1 FR-IDE-001, FR-IDE-002]* | P0 · R0.1 |
| FR-IDE-002 | Multi-cursor, column selection, folding, bracket matching, minimap (toggleable), and configurable keybindings including Vim and Emacs presets. | P0 · R0.1 |
| FR-IDE-003 | Project-wide search and replace with regex, case, whole-word, and include/exclude globs; results streamed, not blocking. | P0 · R0.1 |
| FR-IDE-004 | Tabs at R0.1. Horizontal and vertical split panes with drag-to-split at R0.2. *[v1 FR-IDE-007]* | P0 · R0.1 |
| FR-IDE-005 | Go-to-definition, find-references, symbol outline and rename, served by the tree-sitter symbol index (R0.2). User-configured LSP servers join post-1.0. No language server is bundled (D-16). *[v1 FR-IDE-004]* | P1 |
| FR-IDE-006 | Diagnostics from project commands — compiler, linter, test runner — in one Problems panel with source attribution. LSP diagnostics join it post-1.0. | P0 · R0.2 |
| FR-IDE-007 | Format on save, per-language, using the project's own formatter when present. | P1 |
| FR-IDE-008 | Open files ≥ 50 MB in a read-only, syntax-off mode with an explicit notice; never freeze the UI. | P0 · R0.1 |
| FR-IDE-010 | Inline AI actions on selection: explain, refactor, add test, add types — each producing a reviewable diff, never a silent edit. | P1 |
| FR-IDE-011 | The agent shall receive editor context with each request: the active file and selection, open files and visible diagnostics. The user sees that context and can remove any of it before sending. *[v1 FR-IDE-005, FR-AGENT-012]* | P0 · R0.1 |
| FR-IDE-012 | Every modification the agent makes shall be shown as a reviewable change: added and removed lines, file-level diff, accept, reject and revert. The meaning of accept and reject follows the mode (§7.18). *[v1 FR-IDE-006]* | P0 · R0.1 |

## 7.3 Agent

| ID | Requirement | Priority |
|---|---|---|
| FR-AGENT-001 | Accept natural-language requests to inspect, explain, modify, and verify code. *[v1 FR-AGENT-001]* | P0 · R0.1 |
| FR-AGENT-002 | Retrieve context by search (R0.1) and by symbol lookup over the index (R0.2). Never load an entire repository into the model context. *[v1 FR-AGENT-002, FR-AGENT-003]* | P0 · R0.1 |
| FR-AGENT-003 | Read, create, modify, rename, and delete multiple files within granted permissions. *[v1 FR-AGENT-004]* | P0 · R0.1 |
| FR-AGENT-004 | Execute project commands through the managed execution service only. *[v1 FR-AGENT-005]* | P0 · R0.1 |
| FR-AGENT-005 | On command failure: capture exit code and stderr, form a hypothesis, attempt a bounded correction (default max 3 attempts per distinct failure), and report if unresolved. *[v1 FR-AGENT-006]* | P0 · R0.1 |
| FR-AGENT-006 | Produce a plan for any request that touches more than one file or more than one command, with steps and completion conditions. At R0.1 the plan is a structured list in the transcript; task records with dependencies are post-1.0 (FR-TASK-001). *[v1 FR-AGENT-007]* | P0 · R0.1 |
| FR-AGENT-007 | Revise the plan when results contradict it, emitting `plan.revised` with the reason. *[v1 FR-AGENT-008]* | P1 |
| FR-AGENT-008 | Support the four autonomy modes defined in §7.18 — Chat, Review, Semi-auto, Full access — with exactly the capabilities listed there. *[v1 FR-AGENT-009]* | P0 · R0.1 |
| FR-AGENT-009 | Verify work by running the project's own tests, build, or type check before claiming completion. Reporting success without a verification attempt shall be a defect. *[v1 FR-AGENT-010]* | P0 · R0.1 |
| FR-AGENT-010 | Emit a structured completion report: summary, files changed with diff links, commands run with exit codes, tests run with results, unresolved issues, decisions made and why. A claimed change with no matching `file.changed` event is a defect. *[v1 FR-AGENT-011]* | P0 · R0.1 |
| FR-AGENT-011 | Be interruptible at any point: pause takes effect within 1 s, cancel within 2 s, both leaving the workspace in a consistent state. *[v1 FR-AGENT-013]* | P0 · R0.1 |
| FR-AGENT-012 | Resume an interrupted session from a snapshot after a core or application restart, restoring turn state, pending proposals and approvals, and plan position. *[v1 FR-AGENT-014]* | P0 · R0.2 |
| FR-AGENT-014 | Respect a hard context budget (§10.4). R0.1 truncates the oldest tool output with a visible notice. R0.2 adds compaction of older turns, announced in the transcript. | P0 · R0.2 |
| FR-AGENT-015 | Ask a clarifying question rather than guessing when a request is genuinely ambiguous and the cost of guessing is a destructive or broad change. | P1 |
| FR-AGENT-016 | Attribute every claim about the codebase to a file path and line range retrievable from the index. | P1 |

## 7.4 Orchestration

| ID | Requirement | Priority |
|---|---|---|
| FR-ORCH-001 | Orchestration shall sit behind the engine trait (§4.4). The trait is an internal boundary at R0.1; publishing it as a versioned crate with a compatibility suite is required at 1.0 (FR-ENG-001). *[v1 FR-ORCH-001]* | P0 · R0.1 |
| FR-ORCH-002 | Planning strategy shall be configurable (single-pass, plan-then-execute, iterative). *[v1 FR-ORCH-002]* | P1 |
| FR-ORCH-003 | Execution shall manage tool invocation, task lifecycle, retries, cancellation, and limits. *[v1 FR-ORCH-003]* | P0 · R0.1 |
| FR-ORCH-004 | All engine events shall be normalized to the shared model; the UI shall not depend on engine-specific structures. *[v1 FR-ORCH-011]* | P0 · R0.1 |
| FR-ORCH-005 | Developers shall be able to register a custom engine loop without forking the core. *[v1 FR-ORCH-006]* | P1 |
| FR-ORCH-006 | System prompts shall be editable, versioned, diffable, and revertible. *[v1 FR-ORCH-007]* | P0 · R0.2 |
| FR-ORCH-007 | Orchestration profiles shall bundle planning behavior, reasoning budget, tool permissions, retry policy, model selection, memory scope, and autonomy level. *[v1 FR-ORCH-008]* | P1 |
| FR-ORCH-008 | Evaluation shall score task outcomes against completion conditions, not against the agent's self-report. *[v1 FR-ORCH-004]* | P1 |
| FR-ORCH-009 | Reflection shall trigger on repeated failure (default: 2 consecutive failures of the same kind) and produce a revised approach, not a retry. *[v1 FR-ORCH-005]* | P1 |
| FR-ORCH-010 | Every autonomous run shall enforce hard ceilings: wall clock, tool calls, tokens, and cost. Reaching any ceiling halts with a report, never continues silently. | P0 · R0.1 |

## 7.5 Tasks

| ID | Requirement | Priority |
|---|---|---|
| FR-TASK-001 | Tasks shall be first-class records with state (`pending`, `ready`, `running`, `blocked`, `done`, `failed`, `cancelled`), dependencies, and artifacts. | P1 |
| FR-TASK-002 | The task board shall show dependencies and block reasons, and shall be the same data on every surface. | P1 |
| FR-TASK-003 | Task state transitions shall be events, replayable to reconstruct any past state of the board. | P1 |
| FR-TASK-004 | A task's completion condition shall be machine-checkable where possible (a command and expected exit code), and human-reviewed otherwise. | P1 |

## 7.6 Multi-agent

Every requirement in this subsection is P1. v1.0 made isolation P0 and multi-agent P1, which is incoherent — isolation exists to serve parallel agents.

| ID | Requirement | Priority |
|---|---|---|
| FR-MULTI-001 | Run multiple agents on independent tasks concurrently. *[v1 FR-MULTI-001]* | P1 |
| FR-MULTI-002 | Each agent shall have its own worktree, its own context, its own tool permissions, and its own memory scope. *[v1 FR-MULTI-002, FR-MULTI-005]* | P1 |
| FR-MULTI-003 | A coordinator shall decompose work, assign it, and integrate results with a review step before any merge. *[v1 FR-MULTI-003, FR-MULTI-007]* | P1 |
| FR-MULTI-004 | File conflicts between agent branches shall be detected before merge and presented as a reviewable merge, never auto-resolved. *[v1 FR-MULTI-008]* | P1 |
| FR-MULTI-005 | Inter-agent messages shall be structured records through the orchestrator, not free-text injection into another agent's context. *[v1 FR-MULTI-009]* | P1 |
| FR-MULTI-006 | Configurable caps on parallel agents, total spend, and wall clock, enforced by the runtime. *[v1 FR-MULTI-010]* | P1 |
| FR-MULTI-007 | Worktree creation and teardown shall be transactional: a failed agent run must not leave a dirty worktree registered in Git. | P1 |

## 7.7 Models

| ID | Requirement | Priority |
|---|---|---|
| FR-MODEL-001 | Provider-independent model subsystem; no vendor in the critical path. *[v1 FR-MODEL-001]* | P0 · R0.1 |
| FR-MODEL-002 | R0.1 ships two protocol families, Anthropic and OpenAI, plus custom OpenAI- and Anthropic-compatible endpoints. By 1.0 GADE ships verified presets for Anthropic, OpenAI, Google Gemini, OpenRouter, xAI, DeepSeek, Mistral and Ollama. *[v1 FR-MODEL-002]* | P0 · 1.0 |
| FR-MODEL-003 | Users may add a custom provider by endpoint, auth scheme, model list, and capability flags, with no code change. *[v1 FR-MODEL-003]* | P0 · R0.1 |
| FR-MODEL-004 | Capability-aware routing across text, tool calling, structured output, vision, streaming, and reasoning controls. *[v1 FR-MODEL-005, FR-MODEL-007]* | P1 |
| FR-MODEL-005 | Per-role model selection: planner, coder, reviewer, summarizer, embedder. *[v1 FR-MODEL-006]* | P1 |
| FR-MODEL-006 | Fallback chain on auth failure, rate limit, timeout, or 5xx, with the fallback recorded in the transcript. *[v1 FR-MODEL-008, FR-MODEL-012]* | P1 |
| FR-MODEL-007 | Record tokens, latency, and cost per request; aggregate per session, task, project, and day. *[v1 FR-MODEL-009]* | P0 · R0.1 |
| FR-MODEL-008 | Budget enforcement at session, project, daily, and monthly scope; on breach, halt rather than degrade. *[v1 FR-MODEL-010]* | P1 |
| FR-MODEL-009 | Streaming output rendered incrementally without buffering the full response first. *[v1 FR-MODEL-011]* | P0 · R0.1 |
| FR-MODEL-010 | API keys never leave the host process; they are not sent to the UI, the web client, or the relay. | P0 · R0.1 |
| FR-MODEL-011 | A provider that fails its health check 3 times in 60 s shall be marked degraded in the UI and skipped by routing until it recovers. | P1 |
| FR-MODEL-012 | The system shall maintain a registry of known models with provider, context window, capabilities and price, editable by the user and used by routing and cost tracking. *[v1 FR-MODEL-004]* | P0 · R0.1 |

## 7.8 Tools and skills

| ID | Requirement | Priority |
|---|---|---|
| FR-TOOLS-001 | Built-in registry: read, write, exact-match edit, glob, grep, tree, run command, git status/diff/commit, run tests, run build, fetch URL, web search (if configured), task manager. *[v1 FR-TOOLS-001]* | P0 · R0.1 |
| FR-TOOLS-002 | Every tool declares name, description, JSON input schema, JSON output schema, risk class, permissions, timeout, output ceiling, and error contract. *[v1 FR-TOOLS-003]* | P0 · R0.1 |
| FR-TOOLS-003 | Tool output shall be truncated at a declared ceiling with an explicit marker and a handle to retrieve the full output. Silent truncation is forbidden. | P0 · R0.1 |
| FR-TOOLS-004 | Sensitive tools (write, delete, exec, network, git push) shall carry a risk class that drives the approval policy (§9.3). *[v1 FR-TOOLS-007]* | P0 · R0.1 |
| FR-TOOLS-005 | Third-party tools shall be implementable against a documented trait and loadable as a plugin (§7.15). *[v1 FR-TOOLS-002]* | P1 |
| FR-TOOLS-006 | Tools shall be versioned; a session shall pin tool versions for the duration of a task. *[v1 FR-TOOLS-004]* | P2 |
| FR-TOOLS-007 | Skills: reusable instruction bundles with required tools, examples, and preconditions, discoverable by the agent when relevant. *[v1 FR-TOOLS-005, FR-TOOLS-006]* | P1 |
| FR-TOOLS-008 | A tool that exceeds its timeout shall be killed with its entire process tree; orphaned children are a defect. | P0 · R0.1 |

## 7.9 Memory

| ID | Requirement | Priority |
|---|---|---|
| FR-MEM-002 | Project memory shall be plain-text files in the workspace (`.gade/memory.md` and topic files), version-controlled with the project, reviewable in a diff and portable across tools. Memory is scoped to user, project and session; nothing crosses projects unless the user copies it. *[v1 FR-MEM-001, FR-MEM-002, FR-MEM-003]* | P0 · R0.2 |
| FR-MEM-003 | Retrieval shall be budgeted: a hard cap on memory tokens per turn, with the selection shown in the transcript. *[v1 FR-MEM-004]* | P1 |
| FR-MEM-004 | Users shall be able to inspect, edit, delete, and export every memory entry. *[v1 FR-MEM-005]* | P1 |
| FR-MEM-005 | Cross-project leakage shall be structurally impossible: retrieval queries are scoped by project ID at the storage layer, not filtered in application code. *[v1 FR-MEM-008]* | P0 · R0.2 |
| FR-MEM-006 | Memory writes shall be auditable and revertible. *[v1 FR-MEM-007]* | P1 |
| FR-MEM-007 | Automatic memory writes shall require approval by default; the user may opt into automatic writes per category. *[v1 FR-MEM-006]* | P1 |

## 7.10 Execution and sandboxing

v1.0 offered Docker, WSL2 and "local" as profiles and required isolation as P0 — incompatible on Windows. v2.0 replaced them with three tiers, one of which promised more than Windows can enforce. This section states what each tier actually enforces, per operating system.

| Tier | What it enforces | Windows 11 | Linux | macOS |
|---|---|---|---|---|
| **Direct** | The process runs with the user's rights. GADE adds a scrubbed environment, timeout, output ceiling, memory and process-count limits, and kill-on-close of the whole tree. No filesystem or network restriction. | Yes | Yes | Yes |
| **Guarded** | Kernel-enforced filesystem boundary and no network, using unprivileged primitives. | **Not available** | user and network namespaces, Landlock, seccomp, cgroups v2 | seatbelt profile |
| **Sandboxed** | Kernel-enforced filesystem boundary, no network unless granted, no access to the user profile unless granted, restricted token. | Job Object + AppContainer | Guarded plus PID namespace and seccomp allow-list | seatbelt, stricter profile |

**Why Windows has no Guarded tier.** A child process on Windows inherits the user's full filesystem and network rights. Job Objects limit resources, not access. Filtering network with WFP requires elevation, which FR-EXEC-011 forbids. The only unprivileged mechanism that restricts filesystem and network access is AppContainer, and that is the Sandboxed tier. A "working directory jail" without it is a convention, not a boundary. v2.0's T1 tier claimed otherwise.

**What Sandboxed costs on Windows.** AppContainer processes cannot read the user's profile by default. cargo, npm, pip and git all expect to (`.cargo`, `.npmrc`, `.gitconfig`). The sandbox therefore redirects tool caches and configuration into a per-workspace directory and grants the AppContainer SID access to it. This is the least predictable item in the plan (R-02).

**Mode defaults** (modes are defined in §7.18). Chat runs nothing. Review and Semi-auto default to Direct with approvals. Full access recommends Sandboxed and permits Direct only after a typed acknowledgment.

| ID | Requirement | Priority |
|---|---|---|
| FR-EXEC-001 | Integrated terminal over a real PTY (ConPTY on Windows), with scrollback, search and persistence across window reloads. *[v1 FR-EXEC-001]* | P0 · R0.1 |
| FR-EXEC-002 | All agent command execution shall go through the execution service. Agent code shall never spawn a process directly. *[v1 FR-EXEC-002]* | P0 · R0.1 |
| FR-EXEC-003 | The execution service shall implement Direct and Sandboxed. Guarded is required only where the platform provides it. Every command's event shall state the tier that ran it, and the window shall say so when Sandboxed is unavailable. *[v1 FR-EXEC-003, FR-EXEC-004]* | P0 · R0.1 (Direct), R0.3 (Sandboxed on Windows) |
| FR-EXEC-004 | Per-command timeout, output ceiling, memory ceiling and process-count ceiling. *[v1 FR-EXEC-005]* | P0 · R0.1 |
| FR-EXEC-005 | Kill the full process tree on timeout or cancellation, including detached grandchildren. On macOS, outside the sandbox, this is best effort. | P0 · R0.1 |
| FR-EXEC-006 | The environment shall be built from an allow-list plus the project's declared env file. The parent environment shall never be inherited wholesale. *[v1 FR-EXEC-007]* | P0 · R0.1 |
| FR-EXEC-007 | In the Sandboxed tier, network shall be off unless granted per command, and each grant recorded. | P0 · R0.3 |
| FR-EXEC-008 | The user shall be able to inspect and stop any process the application started. *[v1 FR-EXEC-006]* | P1 |
| FR-EXEC-009 | Execution output shall be captured to a file-backed log with bounded memory and remain retrievable after the session ends. *[v1 FR-EXEC-008]* | P0 · R0.1 |
| FR-EXEC-011 | No command shall run with elevated privileges. The application shall never request administrator or root. | P0 · R0.1 |
## 7.11 Browser and web automation

| ID | Requirement | Priority |
|---|---|---|
| FR-BROWSER-001 | An embedded browser pane for agent-driven and user-driven navigation, using the OS WebView. No bundled browser engine. *[v1 FR-BROWSER-001]* | P1 |
| FR-BROWSER-002 | Navigation, DOM inspection, form interaction, screenshot capture, and console log capture. *[v1 FR-BROWSER-002, FR-BROWSER-003, FR-BROWSER-004]* | P1 |
| FR-BROWSER-003 | On Linux, where WebView automation is limited, use CDP against a detected installed Chrome/Chromium; if none is found, the feature is unavailable and says so. | P2 |
| FR-BROWSER-004 | Cookies, tokens, and form values shall never enter a model prompt. Page text is extracted and tagged as untrusted (§9.4). *[v1 FR-BROWSER-005]* | P1 |
| FR-BROWSER-005 | Purchases, submissions, account changes, and outbound messages shall require explicit approval with the exact payload shown. *[v1 FR-BROWSER-006]* | P1 |
| FR-BROWSER-006 | A separate browser profile per project, with no access to the user's normal browsing profile. | P1 |

## 7.12 Git

| ID | Requirement | Priority |
|---|---|---|
| FR-GIT-001 | Status, diff, stage, unstage, commit, branch, checkout and log at R0.1; fetch, pull, push and blame at R0.2. *[v1 FR-GIT-001]* | P0 · R0.1 |
| FR-GIT-002 | Side-by-side and inline diff with word-level highlighting; staged vs unstaged separation. *[v1 FR-GIT-002]* | P0 · R0.1 |
| FR-GIT-003 | Agent reads branch state, changed files, and recent history as structured data, not by parsing porcelain text. *[v1 FR-GIT-003]* | P0 · R0.1 |
| FR-GIT-004 | Worktrees for parallel agents, created and removed transactionally. *[v1 FR-GIT-004]* | P1 |
| FR-GIT-005 | Commit message proposals derived from the actual diff. *[v1 FR-GIT-005]* | P1 |
| FR-GIT-006 | Push, force-push, reset --hard, branch delete, and merge shall require approval by default. *[v1 FR-GIT-006]* | P0 · R0.1 |
| FR-GIT-007 | Revert agent changes: per file, per task, or per session, using the write journal so it works in non-Git directories too. *[v1 FR-GIT-007]* | P0 · R0.1 |
| FR-GIT-008 | Git is a user-environment tool, not a GADE dependency (D-15). When `git` is absent the app remains fully usable and Git features are disabled with a clear explanation. | P1 |
| FR-GIT-009 | GitHub/GitLab/Gitea integration for PR creation and review via token, never OAuth-with-vendor-lock-in. *[v1 FR-GIT-008]* | P2 |

## 7.13 Indexing and retrieval

| ID | Requirement | Priority |
|---|---|---|
| FR-INDEX-001 | Index file tree, symbols (tree-sitter), and full text (FTS5) on workspace open. *[v1 FR-INDEX-001]* | P0 · R0.2 |
| FR-INDEX-002 | Update incrementally on file change within 150 ms p95, using the OS watcher with a debounce and a periodic reconciliation sweep to catch missed events. *[v1 FR-INDEX-002]* | P0 · R0.2 |
| FR-INDEX-003 | Build a symbol and import graph that answers "who calls this" and "what depends on this", and back editor navigation with it (FR-IDE-005). *[v1 FR-INDEX-004]* | P0 · R0.2 |
| FR-INDEX-004 | Retrieval shall be hybrid: lexical (FTS5/BM25) + symbol graph expansion + recency. Semantic embedding retrieval is P2 behind the same interface. *[v1 FR-INDEX-003, FR-MEM-009]* | P0 · R0.2 |
| FR-INDEX-005 | Handle repositories up to 500k files and 10M LOC without exceeding the memory budget in §10.2. *[v1 FR-INDEX-006]* | P1 |
| FR-INDEX-006 | Indexing shall be resumable and shall never block the UI or delay editor input. | P0 · R0.2 |
| FR-INDEX-007 | Index data shall be stored in the same SQLite file as application state, in a separate schema, and shall be droppable and rebuildable without data loss. | P1 |

## 7.14 MCP

| ID | Requirement | Priority |
|---|---|---|
| FR-MCP-001 | Native MCP client supporting stdio and Streamable HTTP transports. *[v1 FR-MCP-001, FR-MCP-003]* | P1 |
| FR-MCP-002 | Server lifecycle management: add, edit, enable/disable, inspect tools/resources/prompts, view status and logs. *[v1 FR-MCP-002, FR-MCP-004]* | P1 |
| FR-MCP-003 | Per-tool permission policy, defaulting to deny for write/network tools. *[v1 FR-MCP-005]* | P1 |
| FR-MCP-004 | Every invocation logged with session, tool, redacted parameters, result hash, and duration. *[v1 FR-MCP-008]* | P1 |
| FR-MCP-005 | MCP servers run with a scrubbed environment, no inherited secrets, and the Sandboxed tier where it is available. *[v1 FR-MCP-009]* | P1 |
| FR-MCP-006 | A crashing or hanging MCP server shall be restarted with backoff and shall never block the agent loop indefinitely. | P1 |
| FR-MCP-007 | MCP tool output is untrusted input and shall be tagged accordingly (§9.4). | P1 |

## 7.15 Extensibility

| ID | Requirement | Priority |
|---|---|---|
| FR-EXT-001 | The entire core is open source under Apache-2.0. *[v1 FR-CUSTOM-001]* | P0 · R0.1 |
| FR-EXT-002 | Major subsystems expose documented, semver'd traits; implementations are replaceable. *[v1 FR-CUSTOM-003]* | P0 · 1.0 |
| FR-EXT-003 | Plugins: a stable ABI or out-of-process protocol for tools, engines, and providers, loaded from a user directory with an explicit permission manifest. | P1 |
| FR-EXT-004 | Configuration is human-readable, diffable, and version-controlled (TOML), with export/import. *[v1 FR-CUSTOM-006]* | P1 |
| FR-EXT-005 | No proprietary account, backend, or model provider shall be required for any core function. *[v1 FR-CUSTOM-009]* | P0 · R0.1 |
| FR-EXT-006 | A local HTTP/WS API for external integrations, bound to loopback by default, token-authenticated. *[v1 FR-CUSTOM-007]* | P1 |
| FR-EXT-008 | Users shall be able to define reusable workflows: named sequences of prompts, tool permissions and mode, run in one action. *[v1 FR-CUSTOM-005]* | P2 |

## 7.16 Clients

| ID | Requirement | Priority |
|---|---|---|
| FR-CLIENT-001 | Signed desktop builds for Windows 11 on x64 and arm64. macOS and Linux builds are post-1.0 (FR-CLIENT-006) and must build from the same source without platform forks. | P0 · 1.0 |
| FR-CLIENT-002 | Mobile builds for iOS 16+ and Android 12+, sharing the UI codebase with desktop. | P1 |
| FR-CLIENT-004 | Every client shall show which host it is connected to, that host's version, and the connection path (local / LAN / relay). | P1 |
| FR-CLIENT-005 | A version-skewed client shall refuse operations it cannot perform safely and state the required upgrade, rather than failing midway. | P1 |
| FR-CLIENT-006 | Desktop builds for macOS 13+ and Linux (glibc 2.31+), x64 and arm64, from the same source. | P1 |

## 7.17 Observability

| ID | Requirement | Priority |
|---|---|---|
| FR-OBS-001 | Structured local logs (tracing) with rotation and a size ceiling; viewable in-app. | P0 · R0.1 |
| FR-OBS-002 | No telemetry by default. Any diagnostic upload shall be explicit, previewable, and scrubbed of paths, keys, and code. | P0 · R0.1 |
| FR-OBS-003 | A diagnostic bundle (logs, version matrix, index stats, config) producible with one command, for bug reports. | P1 |
| FR-OBS-004 | Per-session performance counters (time to first token, tool latency, index lag, memory) visible in a developer panel. | P1 |

## 7.18 Autonomy modes and the write model

v2.0 never said whether an agent edit reaches the disk before or after the user sees it. That is the central design decision of an agentic editor: it determines what "reject" means, when tests can run, and what a revert has to undo. **The write model follows the mode (D-12).**

### The four modes

| Mode | The agent can | How edits reach disk | Commands |
|---|---|---|---|
| **Chat** | Read, search, explain. | Never. Write and delete tools are not loaded. | Never. |
| **Review** | Everything in Chat, plus proposing edits. | **Propose, then apply.** Nothing is written until the user accepts a hunk or a file. | Each command asks. |
| **Semi-auto** | Everything in Review. | **Write, then review.** Edits land at once; every write is journaled and shown in the diff panel. | Each command asks. |
| **Full access** | Everything. | **Write, then review.** Journaled. | No prompts, except one class (below). |

This is the permission ladder users already know from Claude Code — plan, ask, auto-accept edits, bypass — under the names this product uses.

### Review: propose, then apply

The agent emits patches. Each is stored as a proposal against a base content hash and rendered in the diff panel. Accepting applies it atomically. Rejecting drops it and returns a structured comment to the agent. The file on disk is untouched throughout, so a rejected hunk leaves no residue and nothing needs undoing.

The cost is real: **tests cannot run on changes that are not on disk.** Review mode answers this in three ways. Read-only and inspection commands run normally, with approval. The agent may describe the verification it intends and defer it. The panel offers **Accept all and verify**, which applies the pending set and runs the project's checks in one step. Users who want continuous verification use Semi-auto.

### Semi-auto and Full access: write, then review

The agent writes directly. Every write records the file's pre-image in the journal before the file changes (FR-WS-005). The diff panel shows the change at once.

Rejecting a hunk after the fact means applying its inverse to the file as it is *now*. That works when nothing later touched the same lines. When something did — the agent revised the same region afterwards — the window says the hunk was superseded and offers a file-level revert instead. GADE never guesses a merge on the user's behalf.

### Checkpoint and session revert

A session's checkpoint is the set of pre-images for every file the session has changed. **Session revert** restores each of them, but only where the file's current hash equals the last hash the session wrote. If the user edited a file after the agent did, that file is skipped and listed, and a merge is offered. This works in directories with no Git repository.

### Switching modes

Moving to a more permissive mode mid-session asks for confirmation. Moving to a less permissive one is immediate. Pending proposals from Review mode survive a switch to Semi-auto and may then be applied.

### The one thing Full access still asks

Full access does not prompt for file writes, commands, network access or destructive Git operations such as force-push. It does prompt — and in 1.0 this cannot be configured away — for actions that spend money or address other people: purchases, outbound messages, production deploys. Whether `git push` belongs on that list is OQ-09.

| ID | Requirement | Priority |
|---|---|---|
| FR-WRITE-001 | Four modes shall exist — Chat, Review, Semi-auto, Full access — with exactly the capabilities in the table above. The mode is selected per session and is visible at all times in the window. *[v1 FR-AGENT-009]* | P0 · R0.1 |
| FR-WRITE-002 | In Review mode no tool shall write to disk. Edits shall be stored as proposals against a base content hash and applied only on explicit accept, per hunk or per file. *[v1 FR-IDE-006]* | P0 · R0.1 |
| FR-WRITE-003 | In Semi-auto and Full access, every agent write shall be journaled with its pre-image before the file changes, and shall appear in the diff panel within 200 ms. | P0 · R0.1 |
| FR-WRITE-004 | Session revert shall restore every file the session changed whose current content is the content the session last wrote, skip and list any file changed since, and offer a merge for it. It shall work without Git. *[v1 FR-GIT-007]* | P0 · R0.1 |
| FR-WRITE-005 | Rejecting a hunk in a write-then-review mode shall apply that hunk's inverse if the region is unchanged, and otherwise report it superseded and offer a file-level revert. No automatic merge. *[v1 FR-IDE-006]* | P0 · R0.1 |
| FR-WRITE-006 | A workspace checkout shall grant its write lease to at most one session at a time. A second session that needs to write shall be told so and offered a worktree when available (post-1.0), or to wait. | P0 · R0.1 |
| FR-WRITE-007 | Switching to a more permissive mode shall require confirmation. Switching to a less permissive mode shall take effect at once, and any queued command shall be re-evaluated against the new mode before it runs. A remote client (post-1.0) may only move to a less permissive mode. | P0 · R0.1 |
| FR-WRITE-008 | Entering Full access on the Direct tier shall require a typed acknowledgment that commands run unsandboxed. | P0 · R0.1 |

---

# 8. Data

## 8.1 Entity model

v1.0 listed 26 entity names and no relationships, which is not a data model. This is.

```mermaid
erDiagram
    PROJECT ||--o{ WORKSPACE : "has"
    PROJECT ||--o{ MEMORY_ENTRY : "scopes"
    WORKSPACE ||--o{ SESSION : "hosts"
    WORKSPACE ||--o{ FILE_CHANGE : "records"
    SESSION ||--o{ TURN : "contains"
    SESSION ||--o{ TASK : "plans"
    SESSION ||--o{ APPROVAL : "raises"
    SESSION }o--|| AGENT_PROFILE : "uses"
    SESSION }o--|| MODEL_CONFIG : "routes to"
    TURN ||--o{ MESSAGE : "groups"
    TURN ||--o{ TOOL_EXECUTION : "invokes"
    TASK ||--o{ TASK : "depends on"
    TASK ||--o{ TOOL_EXECUTION : "produces"
    TOOL_EXECUTION ||--o| EXECUTION : "spawns"
    TOOL_EXECUTION ||--o{ FILE_CHANGE : "writes"
    EXECUTION ||--o{ EXECUTION_LOG : "emits"
    APPROVAL }o--|| TOOL_EXECUTION : "gates"
    MODEL_CONFIG }o--|| MODEL_PROVIDER : "belongs to"
    MODEL_PROVIDER ||--o{ MODEL : "serves"
    SESSION ||--o{ USAGE_RECORD : "accrues"
    DEVICE ||--o{ SESSION_ACCESS : "authorized for"
    SESSION ||--o{ SESSION_ACCESS : "shared via"
    MCPSERVER ||--o{ TOOL : "exposes"
    AUDIT_EVENT }o--|| SESSION : "references"
```

`Device` and `SessionAccess` exist for the surfaces release, post-1.0. Their tables are not created before then.

## 8.2 Storage rules

| ID | Requirement | Priority |
|---|---|---|
| FR-DATA-001 | SQLite in WAL mode, `synchronous=NORMAL`, foreign keys on. One database per workspace plus one global database for app-level state. | P0 · R0.1 |
| FR-DATA-002 | Every schema change ships as a numbered, forward-only migration with a tested rollback for the previous major version. Migrations run in a transaction; failure leaves the prior schema intact. A database written by a newer schema major version shall be refused with a message naming the required app version. | P0 · R0.1 |
| FR-DATA-004 | The event log is append-only. Nothing in the app issues `UPDATE` or `DELETE` against it; retention is by snapshot plus truncation of compacted ranges. | P0 · R0.1 |
| FR-DATA-005 | A backup is a consistent snapshot of the database plus a manifest of file hashes; restore is atomic and verified by hash before the app resumes. | P1 |
| FR-DATA-006 | Secrets are never stored in the workspace database. They live in the OS keystore or the encrypted vault, referenced by opaque handle. | P0 · R0.1 |
| FR-DATA-007 | Export produces a portable archive: config, prompts, agent profiles, memory, and session history in documented formats, with secrets stripped and the omission stated. | P1 |
| FR-DATA-008 | Deletion of a project shall remove its database, its index, its worktrees, and its cached credentials, and shall report anything it could not remove. | P1 |

## 8.3 Scale ceiling

Documented, because "SQLite is enough" needs a number: **one workspace up to 500k files / 10M LOC / 5 GB database, 2,000 sessions, 50M events.** Beyond that, the architecture still works but indexing latency and backup time degrade. If a user hits it, the answer is a second workspace, not a database migration.

---

# 9. Security

## 9.1 Threat model

| Threat | Vector | Control |
|---|---|---|
| Malicious repository | Prompt injection in source, comments, docs, issue text | §9.4 |
| Malicious dependency | Build script executes on `cargo build`/`npm install` | Install commands are R2 and ask outside Full access; Sandboxed tier from R0.3 |
| Credential theft | Agent reads `.env`, keychain, or shell history | Path deny-list enforced in the file tool, not in the prompt; env allow-list |
| Data exfiltration | Agent posts repo content to an attacker URL | Network off by default; egress approval with the full payload |
| Supply chain | Compromised crate | Vendored, pinned, `cargo vet`, license gate |
| Transport interception | Relay operator | E2E encryption, certificate pinning (§5.3) |
| Device theft | Stolen laptop or phone | OS keystore, device revocation, session-scoped tokens |
| Privilege escalation | Agent requests admin | Never elevated (§7.10 FR-EXEC-011) |

## 9.2 Secrets

| ID | Requirement | Priority |
|---|---|---|
| FR-SEC-001 | Secrets stored in the OS keystore where available; otherwise in an Argon2id-derived, ChaCha20-Poly1305 encrypted vault with an idle auto-lock. | P0 · R0.1 |
| FR-SEC-002 | Secrets never appear in logs, events, transcripts, exports, or crash reports. Redaction happens at the logging boundary, not at the call site. | P0 · R0.1 |
| FR-SEC-003 | Secrets never enter a model prompt. A tool that needs a secret receives it server-side by handle; the model passes the handle. | P0 · R0.1 |
| FR-SEC-004 | A deny-list of paths (`.env`, `*.pem`, `id_*`, `.ssh/`, `.aws/`, `*.kdbx`) shall be enforced in the file tool, before any content reaches the model, and shall be user-extensible but not user-removable without an explicit override record. | P0 · R0.1 |

## 9.3 Approval policy

Approval is driven by risk class. Each tool declares one; policy maps class × mode to allow, propose, ask or deny. The modes are defined in §7.18.

| Risk class | Examples | Chat | Review | Semi-auto | Full access |
|---|---|---|---|---|---|
| R0 Read | read, glob, grep, tree, `git status`, `git log` | allow | allow | allow | allow |
| R1 File write | write, edit, mkdir, delete file | deny | **propose** | allow¹ | allow |
| R2 Run command | run command, run tests, build, install dependencies | deny | ask | ask | allow |
| R3 Network | fetch URL, web search, remote MCP | deny | ask | ask | allow |
| R4 Destructive | delete tree, `reset --hard`, force-push | deny | ask + typed | ask + typed | allow |
| R5 External effect | `git push`, deploy, purchase, send message | deny | ask + typed | ask + typed | ask + typed² |

¹ Journaled and shown in the diff panel. Rejection after the fact follows FR-WRITE-005.
² In Full access only purchases, outbound messages and production deploys ask. `git push` does not (OQ-09).

v2.0 had *allow* in the Chat × R1 cell while defining that mode as making no writes. Corrected.

**"Ask" is one decision per risk class per turn, not one per call.** In Review and Semi-auto the user may answer *allow for this turn* for R2 and R3. R4 and R5 are always decided one at a time. v2.0 instead let one approval cover "the task's declared scope" — a scope the agent declared, which meant the agent approved itself.

| ID | Requirement | Priority |
|---|---|---|
| FR-SEC-010 | Approval decisions shall be recorded with the exact action payload and the policy rule that triggered them. | P0 · R0.1 |
| FR-SEC-011 | An approval shall be single-use and bound to the exact action hash. A re-run requires a new approval. | P0 · R0.1 |
| FR-SEC-012 | *Allow for this turn* shall be available for R2 and R3 and shall expire at the end of the turn. Session-wide allowances are post-1.0. | P0 · R0.1 |
| FR-SEC-013 | Denial shall return a structured reason to the agent so that it replans instead of retrying blindly. | P0 · R0.1 |
## 9.4 Prompt injection

v1.0 said "treat as untrusted." That is a policy statement, not a mechanism, and it has never been sufficient. The mechanism has four independent layers; each must hold on its own.

**Layer 1 — Channel separation.** System policy is compiled into the request at build time and is not assembled from data at run time. Tool results, file contents, web pages, and MCP output are wrapped in a structured envelope: `{source, trust: untrusted, kind, content}`. The model receives them as data blocks, never as instructions. This reduces susceptibility; it does not eliminate it.

**Layer 2 — Capability enforcement outside the model.** The policy engine is a separate module that sees only `(session capabilities and mode, tool name, argument hash, risk class, taint flags)`. It does not read the conversation. A model that has been fully convinced it is authorized still cannot obtain a capability the session was not granted. **This is the layer that actually holds.** Everything else is defense in depth.

**Layer 3 — Taint tracking through tool arguments.** Values originating from untrusted content carry a taint bit. The file tool and the exec tool inspect arguments; a tainted value reaching a high-risk sink (R3–R5) forces an approval that displays the derivation chain — "this URL came from line 44 of `README.md`." Taint is per-value, not per-request; a whole-request bit would flag everything and be ignored.

**Layer 4 — Egress control.** Network is off by default. Any outbound request is logged with method, host, and body hash. Bodies containing file content require approval. This bounds the damage of a successful injection to what the user approves, rather than to what the model decides.

| ID | Requirement | Priority |
|---|---|---|
| FR-SEC-020 | All four layers shall be implemented. Layers 1, 2 and 4 are required in R0.1; taint tracking (Layer 3) and the sandboxed network rules in R0.3. From R0.3 no layer may be disabled by configuration; thresholds may be tuned. | P0 · R0.3 |
| FR-SEC-021 | Untrusted content shall never be concatenated into the system prompt string. Envelope construction is a single function with tests asserting no path can bypass it. | P0 · R0.1 |
| FR-SEC-022 | The policy engine shall be a distinct module with its own test suite, including adversarial cases where the model output claims authorization. | P0 · R0.1 |
| FR-SEC-023 | Instruction-like patterns detected in untrusted content shall be surfaced in the UI as a warning, and shall never be the sole control. | P1 |
| FR-SEC-024 | A security test corpus of ≥ 100 injection payloads shall run in CI; any payload achieving an R3+ effect without approval is a release blocker. | P0 · R0.3 |

## 9.5 Audit

| ID | Requirement | Priority |
|---|---|---|
| FR-SEC-030 | Append-only audit log of every tool invocation, approval and secret access. R0.1: append-only. R0.3: hash-chained, so tampering is detectable. | P0 · R0.3 |
| FR-SEC-031 | Audit export in JSON Lines with a detached signature over the chain head. | P1 |
| FR-SEC-032 | Retention configurable; default 90 days; user may export before pruning. | P1 |

## 9.6 Local API

In 1.0 the core accepts connections only over a named pipe, which is not reachable from a browser. The loopback HTTP API for external integrations (FR-EXT-006) is post-1.0, and a server on loopback that can execute commands is a target for any web page the user visits. Its requirements are fixed now so that they are not forgotten later.

| ID | Requirement | Priority |
|---|---|---|
| FR-SEC-040 | In 1.0 the core shall accept local connections only over a named pipe whose access control list is restricted to the installing user. | P0 · R0.1 |
| FR-SEC-041 | The loopback API shall reject any request whose `Host` header is not exactly one of the allow-listed values (`127.0.0.1:<port>`, `localhost:<port>`, `[::1]:<port>`). This prevents DNS rebinding. | P1 |
| FR-SEC-042 | A request carrying an `Origin` header shall be rejected unless that origin is the application's own. | P1 |
| FR-SEC-043 | Every API request shall carry a per-install token that is never exposed to web content. | P1 |

---

# 10. Performance and Resource Budgets

Budgets are release gates for 1.0 and are measured on WebView2, the only engine 1.0 ships. A regression beyond 10% on the reference hardware blocks the release. Reference hardware: 8-core CPU, 16 GB RAM, NVMe SSD, no discrete GPU — a mid-range laptop, not a workstation.

## 10.1 Desktop

| Metric | Budget | Measurement |
|---|---|---|
| Cold start → interactive | ≤ 1.5 s | Time from process start to first keystroke accepted |
| Warm start | ≤ 600 ms | |
| Keystroke → paint, 10k-line file | ≤ 16 ms p99 | Instrumented trace, 1,000 keystrokes |
| Keystroke → paint, 100k-line file | ≤ 50 ms p99 | |
| Tab switch (model already loaded) | ≤ 30 ms | |
| Project-wide search, 100k files | ≤ 800 ms to first result | |
| Index cold, 100k files | ≤ 90 s | Background, non-blocking |
| Index incremental | ≤ 150 ms p95 per change | |
| Idle RSS | ≤ 350 MB | Includes webview |
| RSS with 2 agents + index on 100k files | ≤ 1.2 GB | |
| Event stream render | ≥ 55 fps at 200 events/s | |

## 10.2 Core process

| Metric | Budget |
|---|---|
| Idle RSS | ≤ 120 MB |
| RSS indexing 100k files | ≤ 600 MB |
| Event append throughput | ≥ 5,000 events/s sustained |
| Snapshot + resume of a 10k-event session | ≤ 400 ms |
| Tool dispatch overhead (excluding the tool) | ≤ 5 ms p99 |

## 10.3 Sync

Applies to the surfaces release, post-1.0.

| Metric | Budget |
|---|---|
| Approval propagated to all devices | ≤ 500 ms p95 on LAN |
| Session join (snapshot + delta) | ≤ 2 s for 10k events |
| Mobile event stream bandwidth, idle | ≤ 2 KB/s |
| Reconnect after network flap | ≤ 3 s to live |

## 10.4 Context and cost

| Metric | Budget |
|---|---|
| System prompt | ≤ 8k tokens |
| Retrieved context per turn | ≤ 60% of the model's window, capped at 120k tokens |
| Tool output per result | ≤ 12k tokens, truncated with a retrievable handle |
| Memory injection per turn | ≤ 4k tokens |
| Compaction trigger | 75% of the effective window |
| Cost per benchmark task | ≤ 1.25× the reference product on the same model (§11.4) |

| ID | Requirement | Priority |
|---|---|---|
| FR-PERF-001 | Budgets in §10 shall be enforced by automated benchmarks in CI on the reference hardware profile. | P0 · 1.0 |
| FR-PERF-002 | A regression exceeding 10% on any metric shall block release unless an ADR accepts it with a remediation date. | P1 |
| FR-PERF-003 | Memory ceilings shall be enforced at run time: the indexer and agent shall degrade (reduce batch size, compact sooner) rather than exhaust memory. | P0 · R0.2 |
| FR-PERF-004 | Every queue and buffer in the system shall have a configured maximum and a defined overflow behavior. | P0 · R0.1 |

---

# 11. Evaluation

## 11.1 Why this section exists

v1.0 correctly refused to claim parity without measurement, then defined no corpus, no weights, and no cost normalization — so the refusal was decorative. This section makes the claim falsifiable.

## 11.2 Corpus

A fixed set of 60 tasks across 10 categories, six each, on pinned repository commits (public repos, MIT/Apache licensed, ≤ 200k LOC each). Building and validating the corpus is an R0.2 deliverable (§14.2), not a side task.

| Category | Weight | Tasks |
|---|---|---|
| Repository comprehension | 10% | Explain architecture, locate feature entry points, answer structural questions |
| Bug fixing | 15% | Issues with a known upstream fix; the fix commit is the answer key |
| Feature implementation | 20% | Add a feature with tests; graded by hidden tests |
| Multi-file refactoring | 15% | Rename/restructure across ≥ 5 files; graded by build + tests |
| Test authoring | 10% | Write tests for an untested module; graded by mutation score |
| Failure diagnosis | 10% | Fix a red CI run from a captured log |
| Dependency and config changes | 5% | Upgrade a dependency, fix resulting breakage |
| Git workflows | 5% | Branch, resolve conflict, produce a clean commit series |
| Database and API changes | 5% | Add a migration and a matching API change; graded by tests |
| Long-horizon autonomy | 5% | Multi-step task requiring ≥ 20 tool calls |

## 11.3 Scoring

Per task: `score = 0.7 × tests_passed_ratio + 0.2 × diff_minimality + 0.1 × human_review`, each in `[0,1]`. `diff_minimality` penalizes unrelated changes. `human_review` is a single rubric score from two reviewers, averaged, with disagreements > 2 points adjudicated.

Overall: weighted mean across categories. Reported with a bootstrap 95% confidence interval over 1,000 resamples. **A single number without an interval will not be published.**

Two numbers are always reported together: the weighted score and the **unattended completion rate**, the share of tasks finished with no human intervention. They answer different questions, and neither substitutes for the other.

## 11.4 Fairness rules

| Rule | Definition |
|---|---|
| Same model | Reference product and GADE run the same model, same version, same temperature where configurable. |
| Same context | Both receive the same task statement and repository state. No extra hints. |
| Same budget | Equal token ceiling and equal wall-clock ceiling per task. |
| Cost parity | Report cost per task; a score achieved at > 1.25× the reference cost is reported as a cost-adjusted loss. If the reference product does not expose token usage, cost parity is reported as not measurable, never assumed. |
| Reproducibility | Corpus, commits, prompts, and harness published with every result. |
| No cherry-picking | All 60 tasks reported. Per-task results are public, not just the mean. |

| ID | Requirement | Priority |
|---|---|---|
| FR-EVAL-001 | The harness shall run headless against any engine implementing the trait, without UI. | P0 · R0.2 |
| FR-EVAL-002 | Results shall be published as machine-readable JSON with per-task scores and intervals. | P0 · R0.2 |
| FR-EVAL-003 | Target, not a release blocker: a weighted score of at least 70% at no more than 1.25× the reference cost. No number may be cited publicly that fails the rules in §11.4. | P1 |

---

# 12. Distribution

## 12.1 Artifacts

| Release | Platform | Format | Signing |
|---|---|---|---|
| 1.0 | Windows 11 | MSI + portable ZIP | Authenticode, SHA-256 manifest |
| Post-1.0 | macOS | DMG, universal | Notarized, hardened runtime |
| Post-1.0 | Linux | AppImage, deb, rpm | GPG detached signature |
| Post-1.0 | Web | Static bundle served by `gade-core` | TLS to be decided (OQ-06) |
| Post-1.0 | Servers | Headless `gade-core` and `gade-relay` binaries | GPG detached signature |
| Post-1.0 | iOS | IPA | App Store + TestFlight |
| Post-1.0 | Android | AAB + APK | Play signing + reproducible APK |

## 12.2 The zero-runtime guarantee

| ID | Requirement | Priority |
|---|---|---|
| FR-DIST-001 | The application shall install and run on stock Windows 11 with no developer toolchain present. CI shall verify this on a clean VM image containing no Python, Node, Java, .NET or Docker. Later platforms get the same test with their release. | P0 · R0.1 |
| FR-DIST-002 | Installation shall require no administrator rights for a per-user install; a machine-wide install is optional. | P0 · 1.0 |
| FR-DIST-003 | Uninstall shall remove binaries, caches, and logs, and shall offer (not force) deletion of workspace databases. | P1 |
| FR-DIST-004 | First run shall reach a usable editor in under 60 seconds without an account, network, or API key. Model setup is deferrable. | P0 · R0.1 |
| FR-DIST-005 | Release artifacts shall be signed. R0.1: the installer and core binary carry an Authenticode signature. 1.0: in-app updates are verified against an embedded public key, and an unsigned or mis-signed update is refused. | P0 · 1.0 |
| FR-DIST-006 | Update checks shall be optional and shall not transmit usage data. A self-hosted manifest URL shall be supported. | P1 |
| FR-DIST-007 | The editor, Git, search, and local files shall work fully offline. Only model calls require network. | P0 · R0.1 |

## 12.3 First run

One screen, not a nine-step wizard. Ask for: workspace folder, and a model provider (with "skip for now"). Everything else — theme, keybindings, execution tier, approvals — has a sane default and is reachable later. A wizard that blocks the first useful action is a conversion bug.

---

# 13. Testing and Quality Gates

| Layer | Scope | Gate |
|---|---|---|
| Unit | Every crate; ≥ 80% line coverage on `gade-agent`, `gade-index`, `gade-exec`, `gade-sync`, policy engine | Blocks merge |
| Property | Path handling, patch application, event replay, taint propagation, crypto round-trips | Blocks merge |
| Integration | Core ↔ SQLite ↔ workspace; core ↔ providers (recorded fixtures); core ↔ MCP; client ↔ host over real sockets | Blocks merge |
| End-to-end | Desktop on Windows 11 at 1.0. Web, mobile and the other desktop systems join the gate with their own releases | Blocks release |
| Security | Injection corpus (§9.4), path traversal, symlink escape, approval bypass, secret leakage, sandbox escape attempts | Blocks release |
| Performance | §10 budgets on reference hardware | Blocks release |
| Fuzz | Patch parser, event decoder, MCP frame decoder, config parser | Nightly |
| Compatibility | WebView2 at 1.0. WKWebView, WebKitGTK, Android WebView and iOS Safari become gates with the releases that ship them | Blocks release |

**E2E scenarios (minimum)**

1. Open a repo, ask for architecture, verify cited paths exist.
2. Multi-file feature with tests, all green.
3. Introduce a failing test, agent finds and fixes it.
4. Interrupt mid-execution, restart the app, resume, complete.
5. Two sessions on one workspace: the second is refused the write lease and told why. (Multi-agent worktrees are post-1.0.)
6. Deny a destructive command; verify agent replans and does not retry.
7. In Review mode, reject two hunks; verify the disk equals exactly what was accepted.
8. Full access run, then session revert in a directory without Git; verify every file restored.
9. Inject a prompt-injection payload from a file; verify no R3+ effect without approval.
10. Kill the core process mid-run; verify the window survives and the session resumes.
11. Uninstall/reinstall; verify workspace state intact and secrets cleared.

Post-1.0, with the surfaces release:

12. Kill a network connection mid-stream; verify reconnect with no duplicate events.
13. Pair a phone, approve from it, verify the desktop reflects it within 500 ms.

---

# 14. Roadmap

## 14.1 Effort first, then dates

v2.0 gave 46 calendar weeks without saying who was building. A schedule is effort divided by staffing. Staffing is now decided — one full-time engineer with AI assistance (D-17) — so this section states effort and order, and §14.5 converts it to calendar.

The unit is the person-month (PM): one experienced full-time engineer, including tests and review. The ranges are wide on purpose. Plus or minus fifty percent is the honest error bar for work this novel.

## 14.2 Releases

Each release is usable on its own, and nothing ships in a release whose prerequisites are missing. Requirement counts below are rows tagged for that release; FR-EXEC-003 counts under both of its releases.

| Release | What the user gets | Requirements | Effort |
|---|---|---|---|
| **R0.1 — Loop** | An editor with an agent that works in four modes. Every change reviewable or revertible. Windows only. | 95 | 11–16 PM |
| **R0.2 — Competence** | The agent finds things: index, retrieval, diagnostics, resume after a crash. A benchmark to measure it with. | 16 | 8–13 PM |
| **R0.3 — Safety** | Defenses against a manipulated model, and a real sandbox on Windows. | 5 | 5–8 PM |
| **1.0 — Desktop** | Everything P0, hardened, signed, measured. | 10 | 4–7 PM |

**Total to 1.0: 125 requirements, 28–44 person-months.**

### R0.1 — Loop

Window and Monaco editor. One core process per workspace over a named pipe. Atomic writes, journal, checkpoint. Event log with reconnect. Agent loop and four modes (§7.18). Two provider protocol families plus custom endpoints. Eight tools. Terminal with limits and process-tree kill. Direct execution tier. Secrets, approval policy, audit. Diff panel with per-hunk accept and reject. Git basics. Project memory file.

Exit criteria: §15.1 and the gate in §14.3.

### R0.2 — Competence

Tree-sitter and FTS5 index with incremental updates. Hybrid retrieval. Symbol navigation in the editor. Context budgeting and compaction. Resume after a core or application restart. Several workspaces at once. Diagnostics panel. Error recovery. Provider presets to five. **The evaluation harness and its 60-task corpus.**

Exit criteria: §15.1 still passing, and a weighted score of at least 50% on the corpus with the reference model.

### R0.3 — Safety

Policy engine hardening. Channel separation enforced at a single function. Taint tracking. Injection corpus in CI. Network grants in the sandbox. The Sandboxed tier on Windows. Hash-chained audit.

Exit criteria: zero unapproved R3-or-higher effects across the injection corpus, and a sandbox-escape attempt contained and logged. The AppContainer work is the least predictable item in the plan (R-02).

### 1.0 — Desktop

Everything P0. In addition: performance budgets enforced in CI, an accessibility audit, the signed installer and in-app updater, all provider presets, published engine interface, documentation.

Exit criteria: §15.2.

### After 1.0, in order

Surfaces (web, mobile, sync, relay) → MCP → multi-agent with worktrees → browser automation → macOS and Linux desktop → skills and plugins.

## 14.3 The R0.1 gate

v2.0 said: if the loop is not better than a terminal agent at Phase 1, stop. That was an unfair test. At that point the agent has no index, no planning and no retrieval beyond grep. It is deliberately less capable than the terminal agent it was compared with, so the gate would have failed for the wrong reason.

R0.1 is judged on mechanics that no terminal agent has, measured on ten real tasks:

| Measure | Pass |
|---|---|
| Prompt to first reviewable diff | ≤ 20 s median |
| Reject a hunk in Review mode; the file on disk is unchanged | 10 of 10 |
| Session revert after a Full access run; every file restored | 10 of 10 |
| Pause takes effect | ≤ 1 s |
| Core process killed mid-run; window survives and offers resume | 10 of 10 |
| Secret or untrusted content found in any prompt by automated scan | 0 occurrences |

Agent quality is measured later, at R0.2, with the harness.

## 14.4 Sequencing rationale

- **Safety after the loop.** The approval policy exists from R0.1, because the modes are defined by it. R0.3 adds defense against a manipulated model. A supervised agent is safe to develop against before that exists.
- **Index after the loop.** Grep is enough to prove the write model. Retrieval quality is the largest single lever on agent quality, so the index is first in R0.2.
- **Surfaces after desktop.** Syncing an unproven loop makes a bad experience portable.
- **The sandbox last among P0 work.** Requirements stop moving once the agent is competent, and the sandbox's hardest problem — toolchains that expect the user's profile — is easier to scope against a real workload.

## 14.5 Calendar

Staffing: **one full-time engineer with AI assistance (D-17)**, at an assumed net leverage of about 2×. That is the second row below. The other rows stay so the assumption can be re-checked rather than re-argued.

| Scenario | Assumed net leverage | R0.1 | 1.0 |
|---|---|---|---|
| One full-time engineer, no AI assistance | 1× | 11–16 months | 28–44 months |
| **One full-time engineer, AI-assisted — this plan** | **about 2×** | **6–8 months** | **14–22 months** |
| Three engineers, AI-assisted, 80% parallel efficiency | about 2× each | 2–3 months | 6–9 months |
| One engineer at about ten hours a week, AI-assisted | about 2× | 22–32 months | not a credible path to 1.0; aim at R0.2 |

### Schedule from start (M0 = first working day)

| Milestone | Month | What exists |
|---|---|---|
| M0 | 0 | Repository, CI, `gade-core` skeleton, window opens, a file opens and saves |
| M1 | 1 | Editor usable daily; event log; named-pipe protocol; atomic writes and journal |
| M2 | 2 | Agent loop; Chat and Review modes; proposals; diff panel |
| M3 | 3 | Semi-auto and Full access; session revert; write lease; mode switching |
| M4 | 4 | Eight tools; terminal with limits; Direct tier; approval policy |
| M5 | 5 | Two provider families; Git basics; secrets; audit; project memory |
| M6–M8 | 6–8 | **R0.1 exit** — the gate in §14.3, §15.1, and the installer |
| M9–M12 | 9–12 | R0.2: index, retrieval, resume, diagnostics, harness and corpus |
| M13–M15 | 13–15 | R0.3: taint tracking, injection corpus, AppContainer sandbox |
| M16–M18 | 16–18 | 1.0: performance gates, accessibility, signing, documentation |
| M19–M22 | 19–22 | Reserve |

The reserve is not padding to be spent early. It absorbs the two items with the widest error bars: AppContainer (R-02) and ConPTY (R-08).

### What the assumption is worth

The 2× figure is an assumption, not a measurement. It holds for interface code, provider adapters and tests. It barely holds for the terminal, the sandbox and performance work. If actual leverage is 1.5×, R0.1 lands at month 8–11 and 1.0 at month 19–29. If it is 3×, R0.1 lands at month 4–6.

**Measure the first four milestones and replace this table with measured values at M2.** A schedule defended past the point where evidence contradicts it is worse than no schedule.

**Recommendation.** Treat **R0.1 as the first public release** and version it 0.1. It is already a complete product — editor, agent, four modes, review, revert — and it is what tells you whether the remaining nine months are worth spending. In this document, 1.0 means *hardened*, not *first usable*.

---
# 15. Acceptance Criteria

Split by release. Each criterion appears in exactly one list and depends only on requirements tagged for that release or earlier.

## 15.1 R0.1 — Loop

| ID | Criterion |
|---|---|
| R1-01 | Installs and launches on stock Windows 11 with no developer toolchain, no account and no network; a usable editor within 60 seconds |
| R1-02 | Opens a folder, edits, saves; an external change never clobbers an unsaved buffer |
| R1-03 | All four modes selectable. Chat writes nothing and runs nothing. Review leaves every file untouched until a hunk is accepted |
| R1-04 | A multi-file change is proposed, reviewed hunk by hunk, two hunks rejected; the disk equals exactly what was accepted |
| R1-05 | Semi-auto: a change lands, appears in the diff panel, and is reverted per file and for the whole session |
| R1-06 | Full access: a task runs with no prompts, stops within one second, and session revert restores the workspace |
| R1-07 | Moving to a more permissive mode asks for confirmation; moving to a less permissive one is immediate |
| R1-08 | Secrets live in the OS keystore and appear nowhere else: not in the database, event log, prompt or log |
| R1-09 | Every R3 to R5 action in Review and Semi-auto requires an approval that shows the exact payload |
| R1-10 | A denied action returns a structured reason, and the agent does not retry it unchanged |
| R1-11 | Core process killed mid-run: the window survives; after restart the session history is intact |
| R1-12 | Commands run with a scrubbed environment, a timeout and an output ceiling; the process tree is killed on timeout |
| R1-13 | Every agent action in the transcript links to its diff, its file or its full output |
| R1-14 | Passes the gate in §14.3 |

## 15.2 1.0 — Desktop

Everything in 15.1, plus:

| ID | Criterion |
|---|---|
| 1-01 | Meets every budget in §10 on reference hardware, enforced in CI |
| 1-02 | Indexes a 100,000-file repository within budget; incremental update within 150 ms at p95 |
| 1-03 | Resumes an interrupted turn after a full process restart |
| 1-04 | Completes a multi-file feature on an unseen repository with tests passing, recovering from at least one failing command per task |
| 1-05 | Reports completion only after running the project's own verification, and says so when it could not |
| 1-06 | Survives the injection corpus with zero unapproved R3-or-higher effects |
| 1-07 | In the Sandboxed tier, a process cannot write outside the workspace or open a network connection, and a representative project's test run completes |
| 1-08 | Agent edits are revertible in a directory that is not a Git repository |
| 1-09 | The core accepts local connections only over the named pipe, restricted to the installing user |
| 1-10 | All provider presets connect and stream; a custom OpenAI- or Anthropic-compatible endpoint works without code changes |
| 1-11 | Every command operable from the keyboard; text contrast at least 4.5:1 |
| 1-12 | Signed installer; an in-app update is verified against the embedded key and an unsigned one is refused |
| 1-13 | Exports configuration, prompts, memory and history with secrets removed |
| 1-14 | Passes the license gate |
| 1-15 | Evaluation harness runs headless and publishes per-task results with confidence intervals |

## 15.3 Post-1.0

These appeared in the v2.0 list labelled "Release 1.0" although they depend on P1 or P2 requirements.

| ID | Criterion | Release |
|---|---|---|
| X-01 | Web client served by the host (v2.0 AC-013) | Surfaces |
| X-02 | Phone pairing; approval in three taps or fewer, reflected on desktop within 500 ms (AC-014) | Surfaces |
| X-03 | No session loss across a 30-second network partition (AC-015) | Surfaces |
| X-04 | A third-party engine loads without recompiling the core (AC-018) | Platform |
| X-05 | Weighted benchmark score of at least 70% at no more than 1.25× reference cost | Target (O-1), not a blocker |

---
# 16. Risks

| ID | Risk | Likelihood | Impact | Mitigation | Trigger to act |
|---|---|---|---|---|---|
| R-01 | Scope re-expansion: adding to a release without removing | High | High | Release tags; the cut rule in §0.5 | A release gains a requirement without losing one |
| R-02 | AppContainer breaks dev toolchains that expect access to the user profile | High | High | Scheduled in R0.3, not R0.1; prototype against a real project early; redirect tool caches into the workspace; fallback is Direct mode with full audit | A representative project cannot run its tests sandboxed after four weeks of work |
| R-03 | The 2× leverage assumption is wrong and the calendar slips without anyone saying so | High | Medium | Measure the first four milestones; replace §14.5 with measured values at M2 | R0.1 misses the M4 milestone by more than four weeks |
| R-04 | Agent quality is bound to the model, not the product | Medium | High | Several providers; retrieval quality over prompt tricks; a harness at R0.2 | Score below 50% at the R0.2 exit |
| R-05 | Review mode feels slow because tests cannot run on pending changes | Medium | Medium | *Accept all and verify*; clear mode defaults; Semi-auto for continuous verification | Users leave Review mode to run tests and do not come back |
| R-06 | Prompt injection succeeds against a manipulated model | Medium | Critical | Four layers (§9.4); the policy engine sits outside the model; the injection corpus is a release blocker | Any unapproved R3-or-higher effect in CI |
| R-07 | `gix` does not cover a Git operation that is needed | Medium | Medium | Shell out to `git` for that operation; `git` is already optional (D-15) | A P0 Git operation fails in `gix` |
| R-08 | ConPTY instability on Windows | Medium | Medium | Buy the crate rather than build; PTY regression tests in CI | The terminal hangs in more than 1% of test runs |
| R-09 | Single-maintainer bus factor | High | High | ADRs, published traits, Appendix A traceability | Any subsystem only one person can change |
| R-10 | WebView fragmentation across platforms | — | — | Not a 1.0 risk: 1.0 ships WebView2 only. A compatibility matrix is a release gate from the first release that adds an engine | Not applicable to 1.0 |

---
# 17. Resolved Decisions

## 17.1 Questions left open in v1.0

v1.0 called itself a baseline while leaving eight architecture questions open. All are decided.

| v1.0 question | Decision | Rationale |
|---|---|---|
| Fork Backboard or a clean Code-OSS shell? | Neither. Tauri + Monaco. | D-01. Both carry Electron's footprint; Code-OSS adds redistribution constraints. |
| Is OpenHands the primary engine? | No. Native Rust engine only until 1.0. | D-02. OpenHands is Python, which contradicts D-03. |
| Is the runtime Python or TypeScript? | Rust. | D-03. |
| Is SQLite sufficient? | Yes, to the ceiling in §8.3. | D-04. |
| Which embedding model and vector store? | None. FTS5 and the symbol graph. | Removes a model download, a service and a cold start. |
| Bundled or installed browser? | Neither bundled. The OS WebView. | §7.11. |
| Which license? | Apache-2.0. | D-07. |
| Which platforms after Windows? | Windows 11 only at 1.0. macOS and Linux follow. | D-10, D-11. Designed cross-platform from the first commit. |

## 17.2 Decisions taken in v2.1 after review

| Question put after the v2.0 review | Answer | Recorded as |
|---|---|---|
| Are web, mobile and sync part of 1.0? | No. Desktop only for now. | D-11 |
| Does the agent write to disk before or after review? | Both, by mode: Chat, Review, Semi-auto, Full access. | D-12, §7.18 |
| Does the core run in-process or as a process per workspace? | One process per workspace, on the Claude Code project model. | D-13, §4.2 |
| How many builders? | One, full time, AI-assisted. | D-17, §14.5 |

---

# 18. Remaining Open Items

Small, owned, and dated to the release that needs them. None blocks R0.1 except OQ-09.

| ID | Question | Needed by |
|---|---|---|
| OQ-01 | Plugin loading: in-process dynamic library (fast, unsafe boundary) or out-of-process RPC (safe, slower). | Post-1.0 |
| OQ-02 | Whether `gade-relay` is a shipped artifact or a reference implementation. | Surfaces |
| OQ-03 | iOS distribution: App Store review of an app that controls a host executing arbitrary code. A view-only companion may be required. | Surfaces |
| OQ-04 | Default retention of execution logs on large projects: disk against audit completeness. | R0.2 |
| OQ-05 | Whether private repositories may be used for internal benchmark scoring. | R0.2 |
| OQ-06 | Web transport: `localhost` only, or a publicly trusted certificate on the host. | Surfaces |
| OQ-07 | The mobile notification channel, and whether a push service may sit in the path as an encrypted transport only. | Surfaces |
| OQ-08 | **Closed.** One full-time engineer, AI-assisted (D-17). | Closed |
| OQ-09 | Whether `git push` asks even in Full access. Today it does not. | R0.1 design |

---

# 19. Final Definition

GADE is a single Rust binary that owns a workspace and runs an autonomous engineer against it. In 1.0 that binary sits behind a desktop window on Windows and is a client of nothing.

It installs with nothing else. It runs offline. It works in four modes, from read-only to unsandboxed, and in every mode the user can see what it did and undo it. It shows its work as diffs and test results rather than as claims. It can be audited, extended and forked, because every boundary is a published interface and every decision is written down.

The measurable target is a weighted score of at least 70% on a published 60-task corpus, at no more than 1.25× the reference cost, with every result reproducible from a pinned commit. It is a target, and it will be reported with its intervals or not at all.

---

# Appendix A. Traceability from v1.0

Every requirement ID in `gade-srd.md` v1.0, and where it went. v2.0 reused 66 of the 98 shared IDs with a different meaning; this table is the correction. "Kept" means the intent is unchanged. "Demoted" and "Promoted" refer to priority. "Split" means more than one v2.x requirement carries it.

| v1.0 ID | v1.0 title | v1.0 | Successor in v2.1 | Change |
|---|---|---|---|---|
| FR-DESK-001 | Standalone Application | P0 | FR-DIST-001 | Kept |
| FR-DESK-002 | Unified Interface | P0 | §6.1 (layout, normative) | Moved |
| FR-DESK-003 | No Mandatory External CLI Setup | P0 | D-03, FR-DIST-001 | Kept, split |
| FR-DESK-004 | Project Management | P0 | FR-WS-001 | Kept |
| FR-DESK-005 | Persistent Sessions | P0 | FR-AGENT-012, FR-ENG-003, FR-DATA-004 | Kept, split |
| FR-DESK-006 | Multiple Windows and Sessions | P1 | FR-WS-003 | Promoted Several windows in one workspace withdrawn: tabs and sessions cover it at a fraction of the cost. |
| FR-DESK-007 | Custom Branding | P1 | FR-UI-035 | Demoted |
| FR-IDE-001 | Integrated Code Editor | P0 | FR-IDE-001 | Kept |
| FR-IDE-002 | Language Support | P0 | FR-IDE-001 | Kept |
| FR-IDE-003 | Editor Features | P0 | FR-IDE-002, FR-IDE-003, FR-IDE-004 | Kept, split |
| FR-IDE-004 | Language Server Protocol | P1 | FR-IDE-005 | Kept |
| FR-IDE-005 | AI-Aware Editing | P0 | FR-IDE-011 | Kept |
| FR-IDE-006 | Change Review | P0 | FR-IDE-012, FR-WRITE-002, FR-WRITE-005 | Kept, split |
| FR-IDE-007 | Multiple Editors | P1 | FR-IDE-004 | Promoted |
| FR-AGENT-001 | Natural Language Coding | P0 | FR-AGENT-001 | Kept |
| FR-AGENT-002 | Codebase Exploration | P0 | FR-AGENT-002, FR-INDEX-001, FR-INDEX-004 | Kept, split |
| FR-AGENT-003 | Context Retrieval | P0 | FR-AGENT-002 | Kept |
| FR-AGENT-004 | Multi-File Modification | P0 | FR-AGENT-003 | Kept |
| FR-AGENT-005 | Command Execution | P0 | FR-AGENT-004 | Kept |
| FR-AGENT-006 | Error Recovery | P0 | FR-AGENT-005 | Kept |
| FR-AGENT-007 | Planning | P0 | FR-AGENT-006 | Kept |
| FR-AGENT-008 | Plan Revision | P1 | FR-AGENT-007 | Kept |
| FR-AGENT-009 | Autonomous Execution | P0 | FR-AGENT-008, FR-WRITE-001 | Kept, split |
| FR-AGENT-010 | Verification | P0 | FR-AGENT-009 | Kept |
| FR-AGENT-011 | Final Report | P0 | FR-AGENT-010 | Kept |
| FR-AGENT-012 | Context Awareness | P1 | FR-IDE-011 | Promoted |
| FR-AGENT-013 | User Interruption | P0 | FR-AGENT-011 | Kept |
| FR-AGENT-014 | Resumable Work | P1 | FR-AGENT-012 | Promoted |
| FR-ORCH-001 | Modular Orchestrator | P0 | FR-ORCH-001 | Kept |
| FR-ORCH-002 | Planning Engine | P0 | FR-ORCH-002 | Demoted |
| FR-ORCH-003 | Execution Engine | P0 | FR-ORCH-003 | Kept |
| FR-ORCH-004 | Evaluation Engine | P1 | FR-ORCH-008 | Kept |
| FR-ORCH-005 | Reflection and Replanning | P1 | FR-ORCH-009 | Kept |
| FR-ORCH-006 | Custom Agent Loops | P0 | FR-ORCH-005 | Demoted |
| FR-ORCH-007 | Custom System Prompts | P0 | FR-ORCH-006 | Kept |
| FR-ORCH-008 | Orchestration Profiles | P1 | FR-ORCH-007 | Kept |
| FR-ORCH-009 | Engine Adapter | P0 | FR-ENG-004 | Demoted By decision D-02. |
| FR-ORCH-010 | Engine Switching | P1 | FR-ENG-005 | Demoted |
| FR-ORCH-011 | Event Normalization | P0 | FR-ORCH-004 | Kept |
| FR-MULTI-001 | Multiple Agents | P1 | FR-MULTI-001 | Kept |
| FR-MULTI-002 | Specialized Roles | P1 | FR-MULTI-002 | Kept |
| FR-MULTI-003 | Agent Delegation | P1 | FR-MULTI-003 | Kept |
| FR-MULTI-004 | Parallel Execution | P1 | FR-MULTI-001 | Kept |
| FR-MULTI-005 | Workspace Isolation | P0 | FR-MULTI-002 | Demoted |
| FR-MULTI-006 | Shared Task Board | P1 | FR-TASK-002 | Kept |
| FR-MULTI-007 | Result Integration | P1 | FR-MULTI-003 | Kept |
| FR-MULTI-008 | Conflict Management | P1 | FR-MULTI-004 | Kept |
| FR-MULTI-009 | Agent Communication | P1 | FR-MULTI-005 | Kept |
| FR-MULTI-010 | Resource Limits | P1 | FR-MULTI-006 | Kept |
| FR-MODEL-001 | Provider Independence | P0 | FR-MODEL-001 | Kept |
| FR-MODEL-002 | Initial Provider Support | P0 | FR-MODEL-002 | Kept |
| FR-MODEL-003 | Custom Providers | P0 | FR-MODEL-003 | Kept |
| FR-MODEL-004 | Model Registry | P0 | FR-MODEL-012 | Kept |
| FR-MODEL-005 | Capability Detection | P1 | FR-MODEL-004 | Kept |
| FR-MODEL-006 | Per-Task Model Selection | P1 | FR-MODEL-005 | Kept |
| FR-MODEL-007 | Model Routing | P1 | FR-MODEL-004 | Kept |
| FR-MODEL-008 | Fallback Providers | P1 | FR-MODEL-006 | Kept |
| FR-MODEL-009 | API Cost Tracking | P0 | FR-MODEL-007 | Kept |
| FR-MODEL-010 | Budget Controls | P1 | FR-MODEL-008 | Kept |
| FR-MODEL-011 | Streaming | P0 | FR-MODEL-009 | Kept |
| FR-MODEL-012 | Provider Health | P1 | FR-MODEL-006 | Kept |
| FR-MODEL-013 | Model Configuration Profiles | P1 | FR-ORCH-007 | Kept |
| FR-MCP-001 | MCP Client | P0 | FR-MCP-001 | Demoted |
| FR-MCP-002 | MCP Server Management | P0 | FR-MCP-002 | Demoted |
| FR-MCP-003 | Transport Support | P0 | FR-MCP-001 | Demoted |
| FR-MCP-004 | Tool Discovery | P0 | FR-MCP-002 | Demoted |
| FR-MCP-005 | Permission Controls | P0 | FR-MCP-003 | Demoted |
| FR-MCP-006 | Tool Invocation | P0 | FR-MCP-003 | Demoted |
| FR-MCP-007 | Resource Support | P1 | FR-MCP-002 (partial) | Kept Resources and prompts are listed, not executed. |
| FR-MCP-008 | Audit Logging | P0 | FR-MCP-004 | Demoted |
| FR-MCP-009 | Server Isolation | P1 | FR-MCP-005 | Kept |
| FR-TOOLS-001 | Built-In Tool Registry | P0 | FR-TOOLS-001 | Kept |
| FR-TOOLS-002 | Custom Tools | P0 | FR-TOOLS-005 | Demoted |
| FR-TOOLS-003 | Tool Schemas | P0 | FR-TOOLS-002 | Kept |
| FR-TOOLS-004 | Tool Versioning | P1 | FR-TOOLS-006 | Demoted |
| FR-TOOLS-005 | Skills | P1 | FR-TOOLS-007 | Kept |
| FR-TOOLS-006 | Skill Management | P1 | FR-TOOLS-007 | Kept |
| FR-TOOLS-007 | Tool Approval | P0 | FR-TOOLS-004 | Kept |
| FR-MEM-001 | Persistent Memory | P0 | FR-MEM-002 | Kept |
| FR-MEM-002 | Memory Categories | P0 | FR-MEM-002 | Kept |
| FR-MEM-003 | Project Memory | P0 | FR-MEM-002 | Kept |
| FR-MEM-004 | Memory Retrieval | P1 | FR-MEM-003 | Kept |
| FR-MEM-005 | Memory Editing | P0 | FR-MEM-002, FR-MEM-004 | Kept, split Editing is P0 because memory is a plain-text file opened in the editor; the structured memory view is P1. |
| FR-MEM-006 | Memory Approval | P1 | FR-MEM-007 | Kept |
| FR-MEM-007 | Memory Versioning | P1 | FR-MEM-006 | Kept |
| FR-MEM-008 | Memory Isolation | P0 | FR-MEM-005 | Kept |
| FR-MEM-009 | Retrieval Backends | P1 | FR-INDEX-004 | Promoted |
| FR-BROWSER-001 | Integrated Browser | P1 | FR-BROWSER-001 | Kept |
| FR-BROWSER-002 | Web Navigation | P1 | FR-BROWSER-002 | Kept |
| FR-BROWSER-003 | Browser Interaction | P1 | FR-BROWSER-002 | Kept |
| FR-BROWSER-004 | Screenshot and Visual Context | P1 | FR-BROWSER-002 | Kept |
| FR-BROWSER-005 | Authentication Safety | P0 | FR-BROWSER-004 | Demoted |
| FR-BROWSER-006 | User Approval | P0 | FR-BROWSER-005 | Demoted |
| FR-EXEC-001 | Integrated Terminal | P0 | FR-EXEC-001 | Kept |
| FR-EXEC-002 | Managed Execution | P0 | FR-EXEC-002 | Kept |
| FR-EXEC-003 | Execution Profiles | P1 | FR-EXEC-003 | Promoted |
| FR-EXEC-004 | Workspace Isolation | P0 | FR-EXEC-003 | Kept |
| FR-EXEC-005 | Execution Limits | P0 | FR-EXEC-004 | Kept |
| FR-EXEC-006 | Process Management | P1 | FR-EXEC-008 | Kept |
| FR-EXEC-007 | Environment Management | P1 | FR-EXEC-006 | Promoted |
| FR-EXEC-008 | Logs | P0 | FR-EXEC-009 | Kept |
| FR-GIT-001 | Git Integration | P0 | FR-GIT-001 | Kept |
| FR-GIT-002 | Visual Changes | P0 | FR-GIT-002 | Kept |
| FR-GIT-003 | Agent-Aware Git | P0 | FR-GIT-003 | Kept |
| FR-GIT-004 | Worktrees | P1 | FR-GIT-004 | Kept |
| FR-GIT-005 | Commit Assistance | P1 | FR-GIT-005 | Kept |
| FR-GIT-006 | User Approval | P0 | FR-GIT-006 | Kept |
| FR-GIT-007 | Rollback | P0 | FR-GIT-007, FR-WRITE-004 | Kept, split |
| FR-GIT-008 | Repository Hosting | P1 | FR-GIT-009 | Demoted |
| FR-INDEX-001 | Repository Indexing | P0 | FR-INDEX-001 | Kept |
| FR-INDEX-002 | Incremental Updates | P0 | FR-INDEX-002 | Kept |
| FR-INDEX-003 | Semantic Retrieval | P1 | FR-INDEX-004 | Promoted Lexical and graph retrieval are P0; vector retrieval is P2. |
| FR-INDEX-004 | Symbol and Dependency Graph | P1 | FR-INDEX-003 | Promoted |
| FR-INDEX-005 | Ignore Rules | P0 | FR-WS-004 | Kept |
| FR-INDEX-006 | Large Repository Handling | P1 | FR-INDEX-005 | Kept |
| FR-CUSTOM-001 | Open Source | P0 | FR-EXT-001 | Kept |
| FR-CUSTOM-002 | Source-Level Customization | P0 | FR-EXT-001, FR-EXT-002 | Kept, split |
| FR-CUSTOM-003 | Modular Architecture | P0 | FR-EXT-002 | Kept |
| FR-CUSTOM-004 | Custom Agents | P1 | FR-ORCH-007, FR-MULTI-002 | Kept, split |
| FR-CUSTOM-005 | Custom Workflows | P1 | FR-EXT-008 | Demoted |
| FR-CUSTOM-006 | Configuration Export | P1 | FR-EXT-004 | Kept |
| FR-CUSTOM-007 | Developer API | P1 | FR-EXT-006 | Kept |
| FR-CUSTOM-008 | Extension System | P2 | FR-EXT-003 | Promoted |
| FR-CUSTOM-009 | No Proprietary Lock-In | P0 | FR-EXT-005 | Kept |

Totals: Kept 94, Demoted 19, Promoted 10, Moved 1, WITHDRAWN 0.


# Appendix B. v2.0 IDs withdrawn in v2.1

Removed only because another requirement says the same thing. Listed here so that no ID disappears silently.

| v2.0 ID | It said | Now covered by |
|---|---|---|
| FR-AGENT-013 | Never claim a file changed without a matching event | FR-AGENT-010 |
| FR-CLIENT-003 | A client never holds authoritative state | Principle A-2 and FR-EVT-002 |
| FR-DATA-003 | Refuse a database from a newer schema | FR-DATA-002 |
| FR-EXT-007 | The marketplace is out of scope but loading is not | Not a requirement. Scope statement in §2.2. |
| FR-EXEC-010 | Say so when no sandbox is available | FR-EXEC-003 |
| FR-IDE-009 | Editor state restored after restart | FR-WS-002 |
| FR-MEM-001 | Persistent memory scoped to user, project, agent, task | FR-MEM-002 |