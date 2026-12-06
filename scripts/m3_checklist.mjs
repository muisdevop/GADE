#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m3-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const wsArg = ws.replace(/\\/g, "/");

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
  console.error("M3 FAIL:", m, x ?? "");
  process.exit(1);
};

const propose = JSON.stringify({
  tool: "propose",
  path: "src/main.rs",
  content: "fn main() { full }\n",
});

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({
    id: 2,
    method: "mode.set",
    params: {
      mode: "full",
      confirm: true,
      direct_ack: "I understand commands run unsandboxed",
    },
  }),
  JSON.stringify({ id: 3, method: "agent.send", params: { text: propose } }),
  JSON.stringify({ id: 4, method: "lease.status", params: {} }),
  JSON.stringify({ id: 5, method: "session.revert", params: {} }),
]);

const r = by(rows);
if (!r[2]?.ok) fail("full mode", r[2]);
if (!r[3]?.ok || !r[3].result.proposals?.[0]?.applied) fail("full write", r[3]);
if (!r[4]?.result?.lease) fail("lease", r[4]);
if (!r[5]?.result?.restored?.includes("src/main.rs")) fail("revert", r[5]);
if (fs.readFileSync(path.join(ws, "src/main.rs"), "utf8") !== "fn main() {}\n") fail("body");
console.log("M3 checklist: full write + lease + session revert — OK");
