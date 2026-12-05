#!/usr/bin/env bash
# End-to-end check of the core protocol, without the window.
# Usage: scripts/smoke.sh [path-to-workspace]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/target/debug/gade-core.exe"
[[ -x "$CORE" ]] || CORE="$ROOT/target/debug/gade-core"
[[ -x "$CORE" ]] || { echo "build it first: cargo build -p gade-core"; exit 1; }

WS="${1:-$(mktemp -d)}"
mkdir -p "$WS/src"
printf 'fn main() {}\n' > "$WS/src/main.rs"
# gade-core is a native binary: it wants a Windows path, and forward slashes avoid
# JSON escaping entirely.
WS_ARG="$(cygpath -m "$WS" 2>/dev/null || echo "$WS")"

# One process, several requests, responses matched by id. The core must stay alive
# between lines: that is the whole point of a process that owns a workspace.
{
  echo '{"id":1,"method":"hello","params":{}}'
  printf '{"id":2,"method":"workspace.open","params":{"path":"%s"}}\n' "$WS_ARG"
  echo '{"id":3,"method":"file.read","params":{"path":"src/main.rs"}}'
  echo '{"id":4,"method":"file.read","params":{"path":"../../etc/passwd"}}'
  echo '{"id":5,"method":"file.write","params":{"path":"src/main.rs","content":"fn main() { println!(\"hi\"); }\n"}}'
  echo '{"id":6,"method":"dir.list","params":{"path":"src"}}'
} | "$CORE" 2>/dev/null > "$WS/out.jsonl"

# Node is already required for the window; Python is not a project dependency.
node - "$WS/out.jsonl" <<'JS'
const fs = require("node:fs");
const rows = fs
  .readFileSync(process.argv[2], "utf8")
  .split("\n")
  .filter(Boolean)
  .map((line) => JSON.parse(line));
const by = Object.fromEntries(rows.map((r) => [r.id, r]));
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
console.log("smoke: 6/6 requests behaved");
JS

echo "--- written file ---"
cat "$WS/src/main.rs"
echo "--- leftover temp files (should be none) ---"
find "$WS" -name '*.tmp-*' -print
