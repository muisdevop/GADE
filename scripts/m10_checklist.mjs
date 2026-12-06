#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m10-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const wsArg = ws.replace(/\\/g, "/");
const ACK = "I understand commands run unsandboxed";

function rpc(lines) {
  return new Promise((resolve, reject) => {
    const child = spawn(core, [], {
      env: { ...process.env, GADE_DATA_DIR: dataDir },
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.on("close", () => {
      resolve(out.split("\n").filter(Boolean).map((l) => JSON.parse(l)));
    });
    child.on("error", reject);
    child.stdin.write(lines.join("\n") + "\n");
    child.stdin.end();
  });
}

const by = (rows) => Object.fromEntries(rows.filter((r) => "ok" in r).map((r) => [r.id, r]));
const fail = (m, x) => {
  console.error("M10 FAIL:", m, x ?? "");
  process.exit(1);
};

const propose = JSON.stringify({
  tool: "propose",
  path: "src/main.rs",
  content: "fn main() { m10 }\n",
});

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({
    id: 2,
    method: "mode.set",
    params: { mode: "full", confirm: true, direct_ack: ACK },
  }),
  JSON.stringify({ id: 3, method: "agent.send", params: { text: propose } }),
  JSON.stringify({ id: 4, method: "journal.list", params: {} }),
  JSON.stringify({
    id: 5,
    method: "tool.call",
    params: {
      name: "exec",
      args: { command: "ping -n 5 127.0.0.1 >nul", timeout_secs: 1 },
    },
  }),
  JSON.stringify({ id: 6, method: "agent.history", params: {} }),
]);

const r = by(rows);
if (!r[3]?.ok || !r[3].result.proposals?.[0]?.applied) fail("write", r[3]);
if (!r[3].result.links?.some((l) => l.kind === "file")) fail("links", r[3]);
if (!r[4]?.ok || !(r[4].result.entries?.length >= 1)) fail("journal.list", r[4]);
if (!r[5]?.ok || r[5].result.timed_out !== true) fail("timeout", r[5]);
if (r[5].result.tree_kill !== true) fail("tree_kill expected true", r[5]);
const msgs = r[6]?.result?.messages ?? [];
const last = msgs[msgs.length - 1];
if (!last?.meta?.links) fail("message meta links", last);
console.log("M10 checklist: journal.list + timeout tree_kill + transcript links — OK");
