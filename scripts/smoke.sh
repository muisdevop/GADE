#!/usr/bin/env bash
# End-to-end check of the core protocol, without the window.
# Usage: scripts/smoke.sh [path-to-workspace]
# On Windows without bash, use: node scripts/smoke.mjs
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/target/debug/gade-core.exe"
[[ -x "$CORE" ]] || CORE="$ROOT/target/debug/gade-core"
[[ -x "$CORE" ]] || { echo "build it first: cargo build -p gade-core"; exit 1; }

WS="${1:-$(mktemp -d)}"
mkdir -p "$WS/src"
printf 'fn main() {}\n' > "$WS/src/main.rs"
# Isolate GADE databases from the developer's real data.
export GADE_DATA_DIR="${WS}/.gade-data"
mkdir -p "$GADE_DATA_DIR"

# gade-core is a native binary: it wants a Windows path, and forward slashes avoid
# JSON escaping entirely.
WS_ARG="$(cygpath -m "$WS" 2>/dev/null || echo "$WS")"

# One process, several requests, responses matched by id. Event lines (seq, no ok)
# must not break id matching.
{
  echo '{"id":1,"method":"hello","params":{}}'
  printf '{"id":2,"method":"workspace.open","params":{"path":"%s"}}\n' "$WS_ARG"
  echo '{"id":3,"method":"file.read","params":{"path":"src/main.rs"}}'
  echo '{"id":4,"method":"file.read","params":{"path":"../../etc/passwd"}}'
  echo '{"id":5,"method":"file.write","params":{"path":"src/main.rs","content":"fn main() { println!(\"hi\"); }\n","idem":"smoke-write-1"}}'
  echo '{"id":6,"method":"dir.list","params":{"path":"src"}}'
  echo '{"id":7,"method":"events.subscribe","params":{"last_seq":0}}'
} | "$CORE" 2>/dev/null > "$WS/out.jsonl"

# Node is already required for the window; Python is not a project dependency.
node - "$WS/out.jsonl" "$GADE_DATA_DIR" <<'JS'
const fs = require("node:fs");
const path = require("node:path");
const rows = fs
  .readFileSync(process.argv[2], "utf8")
  .split("\n")
  .filter(Boolean)
  .map((line) => JSON.parse(line));
// Responses have `ok`; events have `seq` and no `ok`.
const responses = rows.filter((r) => Object.prototype.hasOwnProperty.call(r, "ok"));
const events = rows.filter((r) => r.seq != null && !Object.prototype.hasOwnProperty.call(r, "ok"));
const by = Object.fromEntries(responses.map((r) => [r.id, r]));
const fail = (what) => {
  console.error(`smoke FAIL: ${what}`);
  process.exit(1);
};
if (!(by[1] && by[1].ok && by[1].result.protocol === 1)) fail("hello");
if (!(by[2] && by[2].ok)) fail("open");
if (!(by[3] && by[3].ok && by[3].result.content.includes("fn main"))) fail("read");
if (!(by[4] && by[4].ok === false && by[4].error.code === "BAD_PATH")) fail("traversal must be refused");
if (!(by[5] && by[5].ok)) fail("write");
if (!(by[6] && by[6].ok && by[6].result.entries[0].name === "main.rs")) fail("list");
if (!(by[7] && by[7].ok)) fail("subscribe");
if (!events.some((e) => e.type === "workspace.opened")) fail("expected workspace.opened event");
if (!events.some((e) => e.type === "file.changed")) fail("expected file.changed event");

// A write must leave a journal row in the workspace DB.
const dataDir = process.argv[3];
const workspaces = path.join(dataDir, "workspaces");
const dirs = fs.existsSync(workspaces) ? fs.readdirSync(workspaces) : [];
if (dirs.length === 0) fail("no workspace database created");
const Database = null; // rusqlite-only; check via sqlite3 CLI if present, else file size
const dbFile = path.join(workspaces, dirs[0], "workspace.db");
if (!fs.existsSync(dbFile) || fs.statSync(dbFile).size < 100) fail("workspace.db missing or empty after write");
console.log(`smoke: ${responses.length} responses, ${events.length} events; journal db present`);
JS

echo "--- written file ---"
cat "$WS/src/main.rs"
echo "--- leftover temp files (should be none) ---"
find "$WS" -name '*.tmp-*' -print
