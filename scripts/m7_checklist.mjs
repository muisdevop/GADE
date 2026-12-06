#!/usr/bin/env node
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m7-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const wsArg = ws.replace(/\\/g, "/");
const ACK = "I understand commands run unsandboxed";

spawnSync("git", ["init"], { cwd: ws, stdio: "ignore" });
spawnSync("git", ["config", "user.email", "gade@test"], { cwd: ws, stdio: "ignore" });
spawnSync("git", ["config", "user.name", "gade"], { cwd: ws, stdio: "ignore" });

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
  console.error("M7 FAIL:", m, x ?? "");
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
    method: "tool.call",
    params: { name: "exec", args: { command: "echo job-tree" } },
  }),
  JSON.stringify({ id: 4, method: "git.status", params: {} }),
  JSON.stringify({ id: 5, method: "git.stage", params: { paths: ["src/main.rs"] } }),
  JSON.stringify({ id: 6, method: "git.commit", params: { message: "m7 checklist" } }),
  JSON.stringify({ id: 7, method: "git.log", params: { limit: 5 } }),
  JSON.stringify({
    id: 8,
    method: "providers.build_request",
    params: { family: "anthropic", model: "claude-test", text: "hi" },
  }),
]);

const r = by(rows);
if (!r[3]?.ok) fail("exec", r[3]);
if (!("tree_kill" in (r[3].result || {}))) fail("tree_kill field", r[3]);
if (!r[4]?.ok || r[4].result.repo !== true) fail("git.status", r[4]);
if (!r[5]?.ok) fail("git.stage", r[5]);
if (!r[6]?.ok) fail("git.commit", r[6]);
if (!r[7]?.ok || !(r[7].result.commits?.length >= 1)) fail("git.log", r[7]);
if (!r[8]?.ok) fail("anthropic body", r[8]);
console.log("M7 checklist: job-tree exec + git stage/commit + anthropic body — OK");
