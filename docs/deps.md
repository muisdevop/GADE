# Direct dependencies

SRS §4.6 requires a written justification for every direct dependency. This file is that
record. Transitive dependencies are whatever these pull in; they are pinned by
`Cargo.lock` and covered by the same audit.

## Rust

| Crate | Version | Why | Tier |
|---|---|---|---|
| `serde` | 1 | Wire types and config. Deriving them by hand is busywork. | T1 |
| `serde_json` | 1 | The core's wire protocol is JSON lines. | T1 |
| `sha2` | 0.10 | Content hashes for conflict detection and the journal. Pure Rust, no C. | T1 |
| `windows-sys` | 0.59 | `MoveFileExW` for an atomic replace on Windows. Scoped to `cfg(windows)`. | T3 (platform binding) |
| `tauri` | 2 | Window, WebView2 host, IPC. Replaces Electron (D-01). | T1 |
| `tauri-build` | 2 | Build-time glue for Tauri. | T2 |
| `tauri-plugin-dialog` | 2 | Native folder picker. Writing one is a Win32 project. | T1 |

## JavaScript (build only)

| Package | Why |
|---|---|
| `react`, `react-dom` | The window's UI. |
| `monaco-editor`, `@monaco-editor/react` | The editor. MIT, and the only one with IDE-grade editing already solved. |
| `@tauri-apps/api`, `@tauri-apps/plugin-dialog` | Typed bridge to the commands above. |
| `vite`, `@vitejs/plugin-react`, `typescript` | Build only. Nothing here reaches the release artifact. |

## Not used, and why

- **Electron** — bundles Chromium and Node; violates D-03.
- **`libgit2` / `git2`** — a C dependency; `gix` is pure Rust.
- **`tokio`** — not needed yet. The core is a single-threaded line loop at M0. It arrives
  with the event stream in M1, and only then.
- **`tempfile`** — `atomic_write` builds its own temp path, so the crate would be a
  dependency for one `format!`.
