#!/usr/bin/env node
/** M2: Chat/Review modes, propose, accept. */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = [path.join(root, "target/debug/gade-core.exe"), path.join(root, "target/debug/gade-core")].find(
  (p) => fs.existsSync(p),
);
if (!core) {
  console.error("build gade-core first");
  process.exit(1);
}

const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m2-"));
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
      resolve(
        out
          .split("\n")
          .filter(Boolean)
          .map((l) => JSON.parse(l)),
      );
    });
    child.on("error", reject);
    child.stdin.write(lines.join("\n") + "\n");
    child.stdin.end();
  });
}

const by = (rows) =>
  Object.fromEntries(rows.filter((r) => "ok" in r).map((r) => [r.id, r]));
const fail = (m) => {
  console.error("M2 FAIL:", m);
  process.exit(1);
};

const rows = await rpc([
  `{"id":1,"method":"workspace.open","params":{"path":"${wsArg}"}}`,
  `{"id":2,"method":"mode.get","params":{}}`,
  `{"id":3,"method":"mode.set","params":{"mode":"review"}}`,
  `{"id":4,"method":"mode.set","params":{"mode":"review","confirm":true}}`,
  `{"id":5,"method":"agent.send","params":{"text":${JSON.stringify(
    JSON.stringify({
      tool: "propose",
      path: "src/main.rs",
      content: "fn main() { println!(\"m2\"); }\n",
    }),
  )}}}`,
  `{"id":6,"method":"proposal.list","params":{"status":"pending"}}`,
]);

const r = by(rows);
if (!r[1]?.ok) fail("open");
if (r[2]?.result?.mode !== "chat") fail("default chat");
if (r[3]?.ok !== false || r[3]?.error?.code !== "CONFIRM_REQUIRED") fail("confirm required");
if (!r[4]?.ok || r[4].result.mode !== "review") fail("review mode");
if (!r[5]?.ok || !r[5].result.proposals?.[0]?.id) fail("propose");
const pid = r[5].result.proposals[0].id;
if (!r[6]?.ok || r[6].result.proposals.length < 1) fail("list");

const rows2 = await rpc([
  `{"id":1,"method":"workspace.open","params":{"path":"${wsArg}"}}`,
  `{"id":2,"method":"proposal.accept","params":{"id":"${pid}"}}`,
]);
const r2 = by(rows2);
if (!r2[2]?.ok) fail("accept " + JSON.stringify(r2[2]));
const body = fs.readFileSync(path.join(ws, "src/main.rs"), "utf8");
if (!body.includes("m2")) fail("disk not updated");
console.log("M2 checklist: chat default, confirm upgrade, propose, accept — OK");
