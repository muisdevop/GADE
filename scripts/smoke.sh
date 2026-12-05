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

python - "$WS/out.jsonl" <<'PY'
import json, sys, pathlib
lines = [json.loads(l) for l in pathlib.Path(sys.argv[1]).read_text(encoding="utf-8").splitlines() if l.strip()]
by_id = {r["id"]: r for r in lines}
assert by_id[1]["ok"] and by_id[1]["result"]["protocol"] == 1, "hello"
assert by_id[2]["ok"], "open"
assert by_id[3]["ok"] and "fn main" in by_id[3]["result"]["content"], "read"
assert not by_id[4]["ok"] and by_id[4]["error"]["code"] == "BAD_PATH", "traversal must be refused"
assert by_id[5]["ok"], "write"
assert by_id[6]["ok"] and by_id[6]["result"]["entries"][0]["name"] == "main.rs", "list"
print("smoke: 6/6 requests behaved")
PY

echo "--- written file ---"
cat "$WS/src/main.rs"
echo "--- leftover temp files (should be none) ---"
find "$WS" -name '*.tmp-*' -print
