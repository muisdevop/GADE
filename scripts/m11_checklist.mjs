#!/usr/bin/env node
// M11: background FTS5 + tree-sitter index, hybrid retrieve, secret exclusion, incremental p95.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m11-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/a.rs"), "fn hybrid_marker_alpha() {}\n");
fs.writeFileSync(path.join(ws, "src/b.rs"), "fn uses() { hybrid_marker_alpha(); }\n");
fs.writeFileSync(path.join(ws, "src/app.py"), "def greet(name):\n    return name\n");
fs.writeFileSync(path.join(ws, "src/app.ts"), "export function ping(): void { return; }\n");
fs.writeFileSync(path.join(ws, "src/app.js"), "function jsMarker() { return 1; }\n");
fs.writeFileSync(path.join(ws, "src/app.json"), "{\"marker_key\": 1}\n");
fs.writeFileSync(path.join(ws, "notes.txt"), "plain_text_marker lives here\n");
fs.writeFileSync(path.join(ws, ".env"), "API_KEY=supersecretvalue\n");
fs.writeFileSync(path.join(ws, ".gadeignore"), "*.log\n");
fs.writeFileSync(path.join(ws, "skip.log"), "should_not_index_log\n");
for (let i = 0; i < 40; i++) {
  fs.writeFileSync(path.join(ws, "src", `extra_${i}.rs`), `fn extra_${i}() {}\n`);
}
const wsArg = ws.replace(/\\/g, "/");

function fail(message, extra) {
  console.error("M11 FAIL:", message, extra ?? "");
  process.exit(1);
}

function connect() {
  const child = spawn(core, [], {
    env: { ...process.env, GADE_DATA_DIR: dataDir },
    stdio: ["pipe", "pipe", "pipe"],
  });
  let buf = "";
  let stderr = "";
  const pending = new Map();
  const events = [];
  child.stderr.on("data", (d) => (stderr += d.toString()));
  child.stdout.on("data", (d) => {
    buf += d.toString();
    let idx;
    while ((idx = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, idx).trim();
      buf = buf.slice(idx + 1);
      if (!line) continue;
      let msg;
      try {
        msg = JSON.parse(line);
      } catch {
        continue;
      }
      if (typeof msg.ok === "boolean" && pending.has(msg.id)) {
        pending.get(msg.id)(msg);
        pending.delete(msg.id);
      } else if (msg.type) {
        events.push(msg);
      }
    }
  });
  let next = 1;
  function call(method, params = {}, ms = 20000) {
    const id = next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`timeout ${method}\n${stderr.slice(-800)}`));
      }, ms);
      pending.set(id, (msg) => {
        clearTimeout(timer);
        resolve(msg);
      });
      child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
    });
  }
  return {
    call,
    events,
    stderr: () => stderr,
    close() {
      child.stdin.end();
      child.kill();
    },
  };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const rpc = connect();

const tOpen = Date.now();
const opened = await rpc.call("workspace.open", { path: wsArg });
const openMs = Date.now() - tOpen;
if (!opened.ok) fail("workspace.open", opened);
if (opened.result?.index !== "background") fail("index not background", opened.result);
if (openMs > 1500) fail(`workspace.open blocked indexing (${openMs}ms)`);
const read = await rpc.call("file.read", { path: "src/a.rs" });
if (!read.ok || !String(read.result?.content || "").includes("hybrid_marker_alpha")) {
  fail("file.read during index", read);
}

const waited = await rpc.call("index.wait", { timeout_ms: 20000 }, 25000);
if (!waited.ok || waited.result?.ready !== true) fail("index.wait", waited);
if (!rpc.events.some((e) => e.type === "index.ready" || e.type === "index.progress")) {
  fail("missing index.progress/ready", rpc.events.map((e) => e.type));
}

const sym = await rpc.call("index.symbols", { path: "src/a.rs" });
if (!sym.ok || !sym.result.symbols?.some((s) => s.name === "hybrid_marker_alpha" && s.kind === "function")) {
  fail("rust symbol", sym);
}
for (const [file, name] of [
  ["src/app.py", "greet"],
  ["src/app.ts", "ping"],
  ["src/app.js", "jsMarker"],
  ["src/app.json", "marker_key"],
]) {
  const row = await rpc.call("index.symbols", { path: file, query: name });
  if (!row.ok || !row.result.symbols?.some((s) => s.name === name)) fail(`symbol ${file}`, row);
}

const defs = await rpc.call("index.definition", { name: "hybrid_marker_alpha" });
if (!defs.ok || !defs.result.definitions?.some((d) => d.path === "src/a.rs")) fail("definition", defs);
const refs = await rpc.call("index.references", { name: "hybrid_marker_alpha" });
if (!refs.ok || !refs.result.references?.some((r) => r.path === "src/b.rs" && r.kind === "call")) {
  fail("references", refs);
}

const hits = await rpc.call("index.retrieve", { query: "hybrid_marker_alpha", limit: 8 });
if (!hits.ok) fail("retrieve", hits);
const paths = (hits.result.hits ?? []).map((h) => h.path);
if (!paths.includes("src/a.rs") || !paths.includes("src/b.rs")) fail("hybrid hits", hits.result);
if (!(hits.result.hits ?? []).some((h) => (h.reasons ?? []).includes("symbol") || (h.reasons ?? []).includes("graph") || (h.reasons ?? []).includes("fts"))) {
  fail("hybrid reasons", hits.result);
}
const plain = await rpc.call("index.retrieve", { query: "plain_text_marker" });
if (!plain.ok || !(plain.result.hits ?? []).some((h) => h.path === "notes.txt")) fail("plain fts", plain);
const secret = await rpc.call("index.retrieve", { query: "supersecretvalue" });
if (!secret.ok || (secret.result.hits ?? []).length !== 0) fail("secret leaked into index", secret);
const logged = await rpc.call("index.retrieve", { query: "should_not_index_log" });
if (!logged.ok || (logged.result.hits ?? []).length !== 0) fail(".gadeignore leaked", logged);

const sent = await rpc.call("agent.send", { text: "Where is hybrid_marker_alpha defined?" });
if (!sent.ok || !String(sent.result?.reply || "").includes("src/a.rs")) fail("agent retrieve", sent.result?.reply);

// Warm the incremental path, then take p95 of single-file updates.
await rpc.call("file.write", { path: "src/a.rs", content: "fn hybrid_marker_alpha() {}\nfn warm() {}\n" });
for (let n = 0; n < 30; n++) {
  const row = await rpc.call("index.symbols", { path: "src/a.rs", query: "warm" });
  if (row.result?.symbols?.some((s) => s.name === "warm")) break;
  await sleep(10);
}

const samples = [];
for (let i = 0; i < 20; i++) {
  const name = `incremental_marker_${i}`;
  const body = `fn hybrid_marker_alpha() {}\nfn ${name}() {}\n`;
  const t0 = Date.now();
  const wrote = await rpc.call("file.write", { path: "src/a.rs", content: body });
  if (!wrote.ok) fail("incremental write", wrote);
  let seen = false;
  for (let n = 0; n < 40; n++) {
    const row = await rpc.call("index.symbols", { path: "src/a.rs", query: name });
    if (row.result?.symbols?.some((s) => s.name === name)) {
      seen = true;
      break;
    }
    await sleep(5);
  }
  const dt = Date.now() - t0;
  if (!seen) fail(`incremental miss ${name} after ${dt}ms`, rpc.stderr());
  samples.push(dt);
}
samples.sort((a, b) => a - b);
const p95 = samples[Math.ceil(samples.length * 0.95) - 1];
if (p95 > 150) fail(`incremental p95 ${p95}ms`, samples.join(","));

const rebuilt = await rpc.call("index.rebuild", {});
if (!rebuilt.ok || rebuilt.result?.queued !== true) fail("rebuild", rebuilt);
const again = await rpc.call("index.wait", { timeout_ms: 20000 }, 25000);
if (!again.ok || again.result?.ready !== true) fail("rebuild wait", again);
const status = await rpc.call("index.status", {});
if (!status.ok || status.result?.ready !== true || !(status.result.symbols > 0)) fail("status", status);

rpc.close();
console.log(`M11 checklist: index + hybrid retrieve + incremental p95 ${p95}ms — OK`);
