#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m9-"));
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
  console.error("M9 FAIL:", m, x ?? "");
  process.exit(1);
};

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review", confirm: true } }),
  JSON.stringify({ id: 3, method: "mode.set", params: { mode: "chat" } }),
  JSON.stringify({
    id: 4,
    method: "mode.set",
    params: { mode: "full", confirm: true, direct_ack: ACK },
  }),
  JSON.stringify({ id: 5, method: "agent.cancel", params: {} }),
  JSON.stringify({
    id: 6,
    method: "tool.call",
    params: { name: "exec", args: { command: "echo should-deny" } },
  }),
  JSON.stringify({
    id: 7,
    method: "agent.send",
    params: { text: JSON.stringify({ tool: "exec", command: "echo after-reset" }) },
  }),
]);

const r = by(rows);
if (!r[3]?.ok || r[3].result.mode !== "chat") fail("downgrade", r[3]);
if (!r[4]?.ok) fail("full", r[4]);
if (!r[5]?.ok || !r[5].result.cancelled) fail("cancel", r[5]);
if (r[6]?.ok) fail("tool after cancel should fail", r[6]);
if (r[6]?.error?.code !== "DENIED") fail("deny code", r[6]);
if (!r[7]?.ok) fail("send clears cancel", r[7]);
console.log("M9 checklist: mode downgrade + agent.cancel — OK");
