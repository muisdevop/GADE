#!/usr/bin/env node
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m5-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const wsArg = ws.replace(/\\/g, "/");
const secret = `m5-${process.pid}`;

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
  console.error("M5 FAIL:", m, x ?? "");
  process.exit(1);
};

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "memory.set", params: { content: "# M5\n" } }),
  JSON.stringify({ id: 3, method: "memory.get", params: {} }),
  JSON.stringify({ id: 4, method: "git.status", params: {} }),
  JSON.stringify({ id: 5, method: "providers.list", params: {} }),
  JSON.stringify({
    id: 6,
    method: "providers.configure",
    params: {
      id: "local-openai",
      family: "openai",
      endpoint: "https://api.openai.com/v1",
      model: "gpt-4.1",
      api_key: "sk-never-in-audit",
      secret_name: secret,
    },
  }),
  JSON.stringify({
    id: 7,
    method: "providers.build_request",
    params: { family: "anthropic", model: "claude-test", text: "ping" },
  }),
  JSON.stringify({ id: 8, method: "secrets.get", params: { name: secret } }),
  JSON.stringify({ id: 9, method: "audit.list", params: { limit: 50 } }),
  JSON.stringify({ id: 10, method: "secrets.delete", params: { name: secret } }),
]);

const r = by(rows);
if (!r[2]?.ok) fail("memory.set", r[2]);
if (!r[3]?.ok || !String(r[3].result.content || "").includes("# M5")) fail("memory.get", r[3]);
if (!r[4]?.ok || r[4].result.repo !== false) fail("git.status non-repo", r[4]);
const presetIds = (r[5]?.result?.builtins ?? []).map((b) => b.id);
if (!r[5]?.ok || presetIds.length !== 6) fail("providers", r[5]);
for (const id of ["anthropic", "openai", "qwencloud", "qwencloud-anthropic", "openrouter", "ollama"]) {
  if (!presetIds.includes(id)) fail(`missing preset ${id}`, presetIds);
}
if (!r[6]?.ok) fail("configure", r[6]);
if (!r[7]?.ok || !r[7].result.body?.messages) fail("build_request", r[7]);
if (!r[8]?.ok || r[8].result.present !== true) fail("secrets present", r[8]);
if (JSON.stringify(r[8].result).includes("sk-never")) fail("secret leaked in get", r[8]);
if (!r[9]?.ok) fail("audit", r[9]);
if (JSON.stringify(r[9].result).includes("sk-never")) fail("secret leaked in audit", r[9]);
if (!fs.existsSync(path.join(ws, ".gade", "memory.md"))) fail("memory file missing");
console.log("M5 checklist: memory + git + providers + secrets + audit — OK");
