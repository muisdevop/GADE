# GADE

An open-source autonomous development environment. One Rust core owns a workspace and
runs an agent against it; the desktop window is a client of that core.

**Status: M0.** The window opens a folder, lists it, opens a file, edits it and saves it
through the core process. There is no agent yet. See `gade-srd-v2.md` for what is being
built and in what order; §14.5 is the schedule.

## What exists

```
crates/gade-platform   OS abstraction: atomic writes, content hashing
crates/gade-core       the workspace host: protocol, dispatch, file operations
apps/desktop           Tauri window (React + Monaco) and the core bridge
```

## Prerequisites

- Rust (stable, MSVC toolchain) and the Visual Studio C++ build tools
- Node 20+ for the window
- WebView2, which ships with Windows 11

## Run it

```sh
cargo build -p gade-core          # the window spawns this binary
cd apps/desktop
npm install
npm run tauri dev
```

`Ctrl+O` opens a folder, `Ctrl+S` saves the open file.

## Test it

```sh
cargo test                        # core and platform, no window needed
bash scripts/smoke.sh             # the protocol end to end, no window
cd apps/desktop && npm run build  # type-check and bundle the window
```

The core is testable on its own: it is a line protocol over stdin/stdout, so

```sh
echo '{"id":1,"method":"hello","params":{}}' | cargo run -q -p gade-core
```

prints its version and protocol number.

## The rule that keeps this honest

The window holds no authoritative state and never touches the file system. Every read
and write goes through the core, over a pipe. If the core crashes, the window stays up.
That boundary is why the agent, the journal and the later remote clients are possible
without re-architecting (SRS §4.2).

## Licence

Apache-2.0.
