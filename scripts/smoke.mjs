#!/usr/bin/env node
/** End-to-end check of the core protocol (Windows-friendly). */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const coreCandidates = [
  path.join(root, "target/debug/gade-core.exe"),
  path.join(root, "target/debug/gade-core"),
];
const core = coreCandidates.find((p) => fs.existsSync(p));
if (!core) {
  console.error("build it first: cargo build -p gade-core");
  process.exit(1);
}

const ws = process.argv[2] || fs.mkdtempSync(path.join(os.tmpdir(), "gade-smoke-"));
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(dataDir, { recursive: true });

const wsArg = ws.replace(/\\/g, "/");
const requests = [
  '{"id":1,"method":"hello","params":{}}',
  `{"id":2,"method":"workspace.open","params":{"path":"${wsArg}"}}`,
  '{"id":3,"method":"file.read","params":{"path":"src/main.rs"}}',
  '{"id":4,"method":"file.read","params":{"path":"../../etc/passwd"}}',
  '{"id":5,"method":"file.write","params":{"path":"src/main.rs","content":"fn main() { println!(\\"hi\\"); }\\n","idem":"smoke-write-1"}}',
  '{"id":6,"method":"dir.list","params":{"path":"src"}}',
  '{"id":7,"method":"events.subscribe","params":{"last_seq":0}}',
].join("\n") + "\n";

const child = spawn(core, [], {
  env: { ...process.env, GADE_DATA_DIR: dataDir },
  stdio: ["pipe", "pipe", "pipe"],
});

let out = "";
child.stdout.on("data", (d) => {
  out += d.toString();
});
child.stderr.on("data", () => {});
child.stdin.write(requests);
child.stdin.end();

child.on("close", () => {
  const rows = out
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
  const responses = rows.filter((r) => Object.prototype.hasOwnProperty.call(r, "ok"));
  const events = rows.filter(
    (r) => r.seq != null && !Object.prototype.hasOwnProperty.call(r, "ok"),
  );
  const by = Object.fromEntries(responses.map((r) => [r.id, r]));
  const fail = (what) => {
    console.error(`smoke FAIL: ${what}`);
    process.exit(1);
  };
  if (!(by[1]?.ok && by[1].result.protocol === 1)) fail("hello");
  if (!by[2]?.ok) fail("open");
  if (!(by[3]?.ok && by[3].result.content.includes("fn main"))) fail("read");
  if (!(by[4]?.ok === false && by[4].error.code === "BAD_PATH")) fail("traversal");
  if (!by[5]?.ok) fail("write");
  if (!(by[6]?.ok && by[6].result.entries[0].name === "main.rs")) fail("list");
  if (!by[7]?.ok) fail("subscribe");
  if (!events.some((e) => e.type === "workspace.opened")) fail("workspace.opened event");
  if (!events.some((e) => e.type === "file.changed")) fail("file.changed event");
  const workspaces = path.join(dataDir, "workspaces");
  const dirs = fs.existsSync(workspaces) ? fs.readdirSync(workspaces) : [];
  if (!dirs.length) fail("no workspace database");
  const dbFile = path.join(workspaces, dirs[0], "workspace.db");
  if (!fs.existsSync(dbFile) || fs.statSync(dbFile).size < 100) fail("workspace.db missing");
  const written = fs.readFileSync(path.join(ws, "src/main.rs"), "utf8");
  if (!written.includes("println")) fail("file not written");
  console.log(`smoke: ${responses.length} responses, ${events.length} events; journal db present`);
});
