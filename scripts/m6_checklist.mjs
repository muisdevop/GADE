#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m6-"));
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
  console.error("M6 FAIL:", m, x ?? "");
  process.exit(1);
};

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({
    id: 2,
    method: "mode.set",
    params: { mode: "full", confirm: true, direct_ack: ACK },
  }),
  JSON.stringify({
    id: 3,
    method: "terminal.run",
    params: { command: "echo pty-m6", pty: true },
  }),
  JSON.stringify({
    id: 4,
    method: "providers.configure",
    params: {
      id: "stub-openai",
      family: "openai",
      endpoint: "https://api.openai.com/v1",
      model: "gpt-4.1",
      api_key: "sk-not-used-in-checklist",
      secret_name: `m6-${process.pid}`,
    },
  }),
  JSON.stringify({ id: 5, method: "providers.set_default", params: { id: "stub-openai" } }),
  JSON.stringify({ id: 6, method: "providers.list", params: {} }),
  JSON.stringify({ id: 7, method: "secrets.delete", params: { name: `m6-${process.pid}` } }),
]);

const r = by(rows);
if (!r[2]?.ok) fail("full mode", r[2]);
if (!r[3]?.ok || r[3].result.pty !== true) fail("pty terminal", r[3]);
if (!String(r[3].result.stdout || "").toLowerCase().includes("pty-m6")) fail("pty stdout", r[3]);
if (!r[4]?.ok) fail("configure", r[4]);
if (!r[5]?.ok || r[5].result.default !== "stub-openai") fail("set_default", r[5]);
if (!r[6]?.ok || r[6].result.default !== "stub-openai") fail("list default", r[6]);
console.log("M6 checklist: ConPTY terminal + default provider — OK");
