#!/usr/bin/env node
/** End-to-end stdio flow: open a workspace, send a turn, read rewards, create an invite, compact. */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = [path.join(root, "target/debug/gade-core.exe"), path.join(root, "target/debug/gade-core")].find((p) =>
  fs.existsSync(p),
);
if (!core) {
  console.error("e2e FAIL: build gade-core first");
  process.exit(1);
}

const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-e2e-"));
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(dataDir, { recursive: true });
const wsArg = ws.replace(/\\/g, "/");
const requests = [
  '{"id":1,"method":"hello","params":{}}',
  `{"id":2,"method":"workspace.open","params":{"path":"${wsArg}"}}`,
  '{"id":3,"method":"agent.send","params":{"text":"search main"}}',
  '{"id":4,"method":"rewards.status","params":{}}',
  '{"id":5,"method":"invite.create","params":{}}',
  '{"id":6,"method":"invite.list","params":{}}',
  '{"id":7,"method":"context.compact","params":{}}',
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
  const rows = out.split("\n").filter(Boolean).map((line) => JSON.parse(line));
  const by = Object.fromEntries(rows.filter((r) => "ok" in r).map((r) => [r.id, r]));
  const fail = (what) => {
    console.error(`e2e FAIL: ${what}`);
    process.exit(1);
  };
  if (!by[1]?.ok) fail("hello");
  if (!by[2]?.ok) fail("open");
  if (!by[3]?.ok) fail("send");
  if (!(by[4]?.ok && by[4].result.turns === 1 && by[4].result.points === 10)) fail("rewards");
  if (!(by[5]?.ok && String(by[5].result.code).startsWith("gade-"))) fail("invite create");
  if (!(by[6]?.ok && by[6].result.invites.some((row) => row.code === by[5].result.code))) fail("invite list");
  if (!(by[7]?.ok && by[7].result.ok === true)) fail("compact");
  if (!fs.existsSync(path.join(ws, ".gade", "invites.json"))) fail("invite file");
  console.log("e2e: rewards, invite, and compact passed");
});
