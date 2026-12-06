#!/usr/bin/env node
/** M1 daily-editor flows over stdio (pipe-equivalent protocol). */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = [path.join(root, "target/debug/gade-core.exe"), path.join(root, "target/debug/gade-core")].find(
  (p) => fs.existsSync(p),
);
if (!core) {
  console.error("build gade-core first");
  process.exit(1);
}

const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m1-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/a.rs"), "fn a() {}\n");
fs.writeFileSync(path.join(ws, "src/b.rs"), "fn b() { hello }\n");
fs.writeFileSync(path.join(ws, ".gitignore"), "ignored.txt\n");
fs.writeFileSync(path.join(ws, "ignored.txt"), "secret\n");

const wsArg = ws.replace(/\\/g, "/");
const hash = (s) => "sha256:" + createHash("sha256").update(s).digest("hex");

function rpc(lines) {
  return new Promise((resolve, reject) => {
    const child = spawn(core, [], {
      env: { ...process.env, GADE_DATA_DIR: dataDir },
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.on("close", () => {
      const rows = out
        .split("\n")
        .filter(Boolean)
        .map((l) => JSON.parse(l));
      resolve(rows);
    });
    child.on("error", reject);
    child.stdin.write(lines.join("\n") + "\n");
    child.stdin.end();
  });
}

function responses(rows) {
  return Object.fromEntries(
    rows.filter((r) => Object.prototype.hasOwnProperty.call(r, "ok")).map((r) => [r.id, r]),
  );
}

const fail = (m) => {
  console.error("M1 checklist FAIL:", m);
  process.exit(1);
};

const aHash = hash("fn a() {}\n");
const rows = await rpc([
  `{"id":1,"method":"hello","params":{}}`,
  `{"id":2,"method":"workspace.open","params":{"path":"${wsArg}"}}`,
  `{"id":3,"method":"draft.save","params":{"path":"src/a.rs","content":"fn a() { draft }\\n"}}`,
  `{"id":4,"method":"file.read","params":{"path":"src/a.rs"}}`,
  `{"id":5,"method":"keymap.set","params":{"mode":"vim"}}`,
  `{"id":6,"method":"keymap.get","params":{}}`,
  `{"id":7,"method":"search.start","params":{"query":"hello"}}`,
  `{"id":8,"method":"dir.list","params":{"path":""}}`,
  `{"id":9,"method":"editor.state.save","params":{"tabs":["src/a.rs","src/b.rs"],"active":"src/a.rs","minimap":false}}`,
  `{"id":10,"method":"editor.state.load","params":{"path":"${wsArg}"}}`,
  `{"id":11,"method":"file.write","params":{"path":"src/a.rs","content":"fn a() { saved }\\n","expected_hash":"${aHash}","idem":"m1-save"}}`,
  `{"id":12,"method":"events.subscribe","params":{"last_seq":0}}`,
]);

const by = responses(rows);
const events = rows.filter((r) => r.seq != null && !("ok" in r));

if (!by[1]?.ok) fail("hello");
if (!by[2]?.ok) fail("open");
if (!by[4]?.ok || by[4].result.draft !== "fn a() { draft }\n") fail("draft restore on read");
if (!by[6]?.ok || by[6].result.mode !== "vim") fail("keymap vim");
if (!by[7]?.ok || by[7].result.hits < 1) fail("search hits");
const names = (by[8].result.entries || []).map((e) => e.name);
if (names.includes("ignored.txt")) fail("gitignore hide");
if (!by[10]?.ok || !by[10].result.state?.tabs?.includes("src/a.rs")) fail("editor state restore");
if (!by[11]?.ok) fail("save");
if (!by[12]?.ok) fail("subscribe");
if (!events.some((e) => e.type === "search.hit")) fail("search.hit event");
if (!events.some((e) => e.type === "file.changed")) fail("file.changed event");

// Conflict: stale expected_hash
const rows2 = await rpc([
  `{"id":1,"method":"workspace.open","params":{"path":"${wsArg}"}}`,
  `{"id":2,"method":"file.write","params":{"path":"src/b.rs","content":"x","expected_hash":"sha256:dead"}}`,
]);
const by2 = responses(rows2);
if (by2[2]?.ok !== false || by2[2]?.error?.code !== "CONFLICT") fail("conflict");

console.log("M1 checklist: drafts, keymap, search, ignore, editor state, journal write, conflict — OK");
