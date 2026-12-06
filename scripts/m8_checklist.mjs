#!/usr/bin/env node
/** R1-04 style: multi-file propose, accept one, reject one. */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m8-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/a.rs"), "a0\n");
fs.writeFileSync(path.join(ws, "src/b.rs"), "b0\n");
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
  console.error("M8 FAIL:", m, x ?? "");
  process.exit(1);
};

const proposeA = JSON.stringify({ tool: "propose", path: "src/a.rs", content: "a1\n" });
const proposeB = JSON.stringify({ tool: "propose", path: "src/b.rs", content: "b1\n" });

const rows = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review", confirm: true } }),
  JSON.stringify({ id: 3, method: "agent.send", params: { text: proposeA } }),
  JSON.stringify({ id: 4, method: "agent.send", params: { text: proposeB } }),
  JSON.stringify({ id: 5, method: "proposal.list", params: { status: "pending" } }),
]);

const r = by(rows);
if (!r[3]?.ok || !r[3].result.proposals?.[0]?.id) fail("propose a", r[3]);
if (!r[4]?.ok || !r[4].result.proposals?.[0]?.id) fail("propose b", r[4]);
const idA = r[3].result.proposals[0].id;
const idB = r[4].result.proposals[0].id;
if ((r[5].result.proposals?.length ?? 0) < 2) fail("pending count", r[5]);

const rows2 = await rpc([
  JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
  JSON.stringify({ id: 2, method: "proposal.accept", params: { id: idA } }),
  JSON.stringify({ id: 3, method: "proposal.reject", params: { id: idB, comment: "nope" } }),
  JSON.stringify({ id: 4, method: "file.read", params: { path: "src/a.rs" } }),
  JSON.stringify({ id: 5, method: "file.read", params: { path: "src/b.rs" } }),
]);

const r2 = by(rows2);
if (!r2[2]?.ok) fail("accept a", r2[2]);
if (!r2[3]?.ok) fail("reject b", r2[3]);
if (r2[4]?.result?.content !== "a1\n") fail("a content", r2[4]);
if (r2[5]?.result?.content !== "b0\n") fail("b untouched", r2[5]);
console.log("M8 checklist: multi-file accept/reject — OK");
