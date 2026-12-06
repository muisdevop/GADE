#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m4-"));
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
  console.error("M4 FAIL:", m, x ?? "");
  process.exit(1);
};

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "tools.list", params: {} }),
  JSON.stringify({ id: 3, method: "exec.tier", params: {} }),
  JSON.stringify({ id: 4, method: "mode.set", params: { mode: "review", confirm: true } }),
  JSON.stringify({
    id: 5,
    method: "agent.send",
    params: { text: JSON.stringify({ tool: "exec", command: "echo gade-m4" }) },
  }),
]);

const r = by(rows);
if (!r[2]?.ok || r[2].result.tools?.length !== 8) fail("tools.list", r[2]);
if (!r[3]?.ok || r[3].result.tier !== "direct") fail("exec.tier", r[3]);
if (!r[5]?.ok || !r[5].result.approval?.id) fail("approval pending", r[5]);

const aid = r[5].result.approval.id;
const rows2 = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review", confirm: true } }),
  JSON.stringify({
    id: 3,
    method: "agent.send",
    params: { text: JSON.stringify({ tool: "exec", command: "echo gade-m4-b" }) },
  }),
]);
const r2 = by(rows2);
const aid2 = r2[3]?.result?.approval?.id;
if (!aid2) fail("second approval", r2[3]);

const rows3 = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({
    id: 2,
    method: "approval.list",
    params: { status: "pending" },
  }),
  JSON.stringify({
    id: 3,
    method: "approval.resolve",
    params: { id: aid2, decision: "allow" },
  }),
  JSON.stringify({
    id: 4,
    method: "mode.set",
    params: { mode: "full", confirm: true, direct_ack: ACK },
  }),
  JSON.stringify({
    id: 5,
    method: "agent.send",
    params: { text: JSON.stringify({ tool: "exec", command: "echo full-direct" }) },
  }),
]);

// reopen for chat deny in a clean mode switch
const rows4 = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "mode.set", params: { mode: "chat" } }),
  JSON.stringify({
    id: 3,
    method: "agent.send",
    params: { text: JSON.stringify({ tool: "exec", command: "echo chat-no" }) },
  }),
]);

const r3 = by(rows3);
const r4 = by(rows4);
if (!r3[3]?.ok || r3[3].result.result?.tier !== "direct") fail("resolve allow", r3[3]);
if (!String(r3[3].result.result?.stdout || "").toLowerCase().includes("gade-m4-b")) {
  fail("stdout", r3[3]);
}
if (!r3[4]?.ok) fail("full+ack", r3[4]);
if (!r3[5]?.ok || !String(r3[5].result.tool?.stdout || "").toLowerCase().includes("full-direct")) {
  fail("full exec", r3[5]);
}
if (!r4[3]?.ok || !r4[3].result.tool?.denied) fail("chat deny", r4[3]);
void aid;
console.log("M4 checklist: 8 tools + Direct exec + approvals — OK");
