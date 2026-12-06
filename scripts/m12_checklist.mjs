#!/usr/bin/env node
// M12: session snapshot/restore, context compaction, diagnostics, error.raised.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ACK = "I understand commands run unsandboxed";

function fail(message, extra) {
  console.error("M12 FAIL:", message, extra ?? "");
  process.exit(1);
}

function connect(dataDir) {
  const child = spawn(core, [], {
    env: { ...process.env, GADE_DATA_DIR: dataDir },
    stdio: ["pipe", "pipe", "pipe"],
  });
  let buf = "";
  let stderr = "";
  const pending = new Map();
  const events = [];
  child.stderr.on("data", (d) => (stderr += d.toString()));
  child.stdout.on("data", (d) => {
    buf += d.toString();
    let idx;
    while ((idx = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, idx).trim();
      buf = buf.slice(idx + 1);
      if (!line) continue;
      let msg;
      try {
        msg = JSON.parse(line);
      } catch {
        continue;
      }
      if (typeof msg.ok === "boolean" && pending.has(msg.id)) {
        pending.get(msg.id)(msg);
        pending.delete(msg.id);
      } else if (msg.type) {
        events.push(msg);
      }
    }
  });
  let next = 1;
  function call(method, params = {}, ms = 20000) {
    const id = next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`timeout ${method}\n${stderr.slice(-600)}`));
      }, ms);
      pending.set(id, (msg) => {
        clearTimeout(timer);
        resolve(msg);
      });
      child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
    });
  }
  return {
    call,
    events,
    close() {
      return new Promise((resolve) => {
        child.once("close", () => resolve());
        child.stdin.end();
      });
    },
  };
}

const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m12-"));
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\n");
const wsArg = ws.replace(/\\/g, "/");

const first = connect(dataDir);
const opened = await first.call("workspace.open", { path: wsArg });
if (!opened.ok || opened.result?.snapshot?.available !== false) fail("open snapshot", opened);
const mode = await first.call("mode.set", { mode: "review", confirm: true });
if (!mode.ok) fail("mode", mode);
const propose = JSON.stringify({
  tool: "propose",
  path: "src/main.rs",
  content: "fn main() { m12_resume }\n",
});
const sent = await first.call("agent.send", { text: propose });
if (!sent.ok || sent.result?.proposals?.[0]?.applied !== false) fail("propose", sent);
const snap = await first.call("session.snapshot", {});
if (!snap.ok || snap.result?.mode !== "review" || !(snap.result.pending_proposals >= 1)) fail("snapshot", snap);
await first.call("agent.cancel", {});
const denied = await first.call("tool.call", { name: "exec", args: { command: "echo m12" } });
if (denied.ok) fail("cancel should deny exec", denied);
await first.close();

const second = connect(dataDir);
const reopened = await second.call("workspace.open", { path: wsArg });
if (!reopened.ok || reopened.result?.snapshot?.available !== true) fail("reopen snapshot", reopened);
const restored = await second.call("session.restore", {});
if (!restored.ok || restored.result?.restored !== true || restored.result?.cancelled !== false) {
  fail("restore", restored);
}
if (restored.result?.mode !== "review") fail("restored mode", restored.result);
const proposals = restored.result?.pending_proposals ?? [];
if (proposals.length !== 1) fail("duplicate or missing proposal", proposals);
if (!JSON.stringify(restored.result?.messages ?? []).includes("m12_resume") &&
    !JSON.stringify(restored.result?.messages ?? []).includes("propose")) {
  fail("history missing", restored.result?.messages);
}
const listed = await second.call("proposal.list", { status: "pending" });
if (!listed.ok || listed.result?.proposals?.length !== 1) fail("proposal.list", listed);

await second.call("mode.set", {
  mode: "full",
  confirm: true,
  direct_ack: ACK,
});
await second.call("agent.cancel", {});
const stillDenied = await second.call("tool.call", {
  name: "exec",
  args: { command: "echo m12-denied" },
});
if (stillDenied.ok) fail("cancel still armed", stillDenied);
const again = await second.call("session.restore", {});
if (!again.ok || again.result?.cancelled !== false) fail("restore clears cancel", again);
const ran = await second.call("tool.call", { name: "exec", args: { command: "echo m12-ok" } });
if (!ran.ok || !String(ran.result?.stdout || "").toLowerCase().includes("m12-ok")) fail("exec after restore", ran);

const big = "Z".repeat(8000);
const one = await second.call("agent.send", { text: `${big} COMPACT-ONE` });
if (!one.ok) fail("compact one", one);
const two = await second.call("agent.send", { text: `${big} COMPACT-TWO` });
if (!two.ok) fail("compact two", two);
if (!second.events.some((e) => e.type === "context.compacted")) fail("context.compacted", second.events.map((e) => e.type));
const hist = await second.call("agent.history", {});
const messages = hist.result?.messages ?? [];
if (!messages.some((m) => m.role === "summary")) fail("summary message", messages.map((m) => m.role));
if (!messages.some((m) => m.role !== "summary" && String(m.content).includes("COMPACT-TWO"))) {
  fail("kept latest turn", messages.map((m) => m.role));
}
const raised = second.events.find((e) => e.type === "error.raised");
if (raised && !raised.payload?.actions?.includes("resume")) fail("error actions shape", raised);
await second.close();

const diagWs = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m12-diag-"));
const diagData = path.join(diagWs, ".gade-data");
fs.mkdirSync(path.join(diagWs, "src"), { recursive: true });
fs.mkdirSync(diagData, { recursive: true });
fs.writeFileSync(
  path.join(diagWs, "Cargo.toml"),
  `[package]\nname = "m12diag"\nversion = "0.0.1"\nedition = "2021"\n`,
);
fs.writeFileSync(path.join(diagWs, "src/main.rs"), "fn main() { let _x: i32 = \"nope\"; }\n");
const diag = connect(diagData);
const dopen = await diag.call("workspace.open", { path: diagWs.replace(/\\/g, "/") });
if (!dopen.ok) fail("diag open", dopen);
const ranDiag = await diag.call(
  "diagnostics.run",
  { command: "cargo check --message-format=short --color=never" },
  45000,
);
if (!ranDiag.ok) fail("diagnostics.run", ranDiag);
const diags = ranDiag.result?.diagnostics ?? [];
if (!diags.some((d) => String(d.path).replace(/\\/g, "/").endsWith("src/main.rs") && d.kind === "error" && d.line >= 1)) {
  fail("parsed diagnostic", diags);
}
const listedDiag = await diag.call("diagnostics.list", {});
if (!listedDiag.ok || !(listedDiag.result?.diagnostics?.length >= 1)) fail("diagnostics.list", listedDiag);
if (!diag.events.some((e) => e.type === "diagnostics.updated")) fail("diagnostics.updated event");
const bad = await diag.call("diagnostics.run", { command: "gade-m12-missing-tool" });
if (bad.ok) fail("missing tool should fail", bad);
const errEv = diag.events.find((e) => e.type === "error.raised");
if (!errEv || !errEv.payload?.actions?.includes("restart") || !errEv.payload?.actions?.includes("resume")) {
  fail("error.raised", diag.events.filter((e) => e.type === "error.raised"));
}
await diag.close();
console.log("M12 checklist: snapshot/restore + compaction + diagnostics — OK");
