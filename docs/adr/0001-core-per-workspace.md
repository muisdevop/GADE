# ADR 0001 — One core process per workspace

- Status: accepted
- Date: 2026-12-05
- Supersedes: the in-process core implied by SRS v2.0 §4.2
- Recorded as: D-13

## Context

v2.0's diagram showed the window talking to the core "in-process", while FR-WS-003
required "its own host process and database" for each workspace. Those are different
products. In-process means a panic in the indexer takes the editor down and the core can
never outlive the window. Separate processes mean an IPC boundary on every call and a
lifecycle to manage.

## Decision

Each open workspace is served by its own `gade-core` process. The window spawns it,
speaks newline-delimited JSON over its stdin/stdout, and owns its lifetime. M1 replaces
stdio with a named pipe; the protocol does not change.

## Consequences

- A core crash is a restart, not a lost editor. The window reports it and can resume
  from the event log.
- The core can outlive the window, which is what makes background sessions and the
  post-1.0 remote clients possible without re-architecting.
- The same binary runs headless on a server later. No server code enters the window.
- Cost: every UI action crosses a pipe. Measured budget is 5 ms p99 of dispatch overhead
  (SRS §10.2), which JSON lines meet comfortably at this size.
- Cost: one more process to supervise. The bridge kills it on drop so no orphan survives
  the window.
