#!/usr/bin/env node
// R0.2 exit: R0.1 acceptance still passes, and the stub corpus score is at least 0.50.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const stubOut = path.join(root, "target/r02-acceptance-stub.json");
const liveOut = path.join(root, "target/r02-acceptance-qwen.json");

function run(cmd, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { cwd: root, stdio: "inherit" });
    child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`${args[0]} exited ${code}`))));
    child.on("error", reject);
  });
}

await run(process.execPath, [path.join(root, "scripts/r01_acceptance.mjs")]);

const evalBin = path.join(root, "target/debug/gade-eval.exe");
await run(evalBin, ["--engine", "stub", "--out", stubOut]);
const body = JSON.parse(fs.readFileSync(stubOut, "utf8"));
if (body.score_kind !== "harness_oracle" || body.agent !== null) {
  console.error("R0.2 FAIL: stub score must be harness_oracle only", body.score_kind, body.agent);
  process.exit(1);
}
if (
  !(body.weighted_score >= 0.5) ||
  body.harness_oracle?.weighted_score !== body.weighted_score ||
  body.tasks_total !== 60 ||
  !Array.isArray(body.ci95)
) {
  console.error("R0.2 FAIL: stub grader", body.weighted_score, body.ci95);
  process.exit(1);
}

await retrievalFixture();
await resumeNoDoubleApply();

await new Promise((resolve, reject) => {
  const child = spawn(evalBin, ["--engine", "qwencloud", "--out", liveOut, "--limit", "1"], {
    cwd: root,
    stdio: "inherit",
  });
  child.on("close", (code) => {
    if (code === 0 || code === 3) resolve();
    else reject(new Error(`qwencloud engine exited ${code}`));
  });
  child.on("error", reject);
});

const live = JSON.parse(fs.readFileSync(liveOut, "utf8"));
if (!live.skipped && live.score_kind !== "agent") {
  console.error("R0.2 FAIL: live score_kind", live.score_kind);
  process.exit(1);
}
const liveNote = live.skipped ? "qwencloud skipped (no key)" : `qwencloud agent ${live.weighted_score}`;
console.log(
  `R0.2 acceptance: stub grader ${body.weighted_score} (harness_oracle only, not agent competence) ci95 [${body.ci95.join(", ")}] ${liveNote} — OK`,
);

async function retrievalFixture() {
  const core = path.join(root, "target/debug/gade-core.exe");
  const fixture = path.join(root, "corpus/fixtures/comprehension");
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "gade-r02-retrieve-"));
  const child = spawn(core, [], {
    env: { ...process.env, GADE_DATA_DIR: dataDir },
    stdio: ["pipe", "pipe", "pipe"],
  });
  let buf = "";
  const pending = new Map();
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
      }
    }
  });
  let next = 1;
  const call = (method, params = {}) => {
    const id = next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`timeout ${method}`)), 20000);
      pending.set(id, (msg) => {
        clearTimeout(timer);
        resolve(msg);
      });
      child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
    });
  };
  try {
    const opened = await call("workspace.open", { path: fixture.replace(/\\/g, "/") });
    if (!opened.ok) throw new Error(`open ${JSON.stringify(opened)}`);
    const waited = await call("index.wait", { timeout_ms: 20000 });
    if (!waited.ok) throw new Error(`index.wait ${JSON.stringify(waited)}`);
    const hits = await call("index.retrieve", { query: "route_request", limit: 5 });
    const rows = hits.result?.hits ?? [];
    const found = rows.some(
      (h) =>
        String(h.path).replace(/\\/g, "/").endsWith("src/app.py") &&
        (`${h.signature || ""} ${h.snippet || ""}`.includes("route_request")),
    );
    if (!hits.ok || !found) {
      throw new Error(`route_request not in top-5: ${JSON.stringify(rows)}`);
    }
  } catch (err) {
    console.error("R0.2 FAIL: retrieval fixture", err);
    process.exit(1);
  } finally {
    child.kill();
  }
}

async function resumeNoDoubleApply() {
  const core = path.join(root, "target/debug/gade-core.exe");
  const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-r02-resume-"));
  fs.mkdirSync(path.join(ws, "src"), { recursive: true });
  const original = "fn main() {}\n";
  fs.writeFileSync(path.join(ws, "src/main.rs"), original);
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), "gade-r02-resume-data-"));
  const child = spawn(core, [], {
    env: { ...process.env, GADE_DATA_DIR: dataDir },
    stdio: ["pipe", "pipe", "pipe"],
  });
  let buf = "";
  const pending = new Map();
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
      }
    }
  });
  let next = 1;
  const call = (method, params = {}) => {
    const id = next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`timeout ${method}`)), 20000);
      pending.set(id, (msg) => {
        clearTimeout(timer);
        resolve(msg);
      });
      child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
    });
  };
  try {
    const opened = await call("workspace.open", { path: ws.replace(/\\/g, "/") });
    if (!opened.ok) throw new Error(`open ${JSON.stringify(opened)}`);
    const mode = await call("mode.set", { mode: "review", confirm: true });
    if (!mode.ok) throw new Error(`mode ${JSON.stringify(mode)}`);
    const proposed = await call("agent.send", {
      text: JSON.stringify({
        tool: "propose",
        path: "src/main.rs",
        content: "fn main() { applied_twice }\n",
      }),
    });
    if (!proposed.ok) throw new Error(`propose ${JSON.stringify(proposed)}`);
    const snap = await call("session.snapshot", {});
    if (!snap.ok) throw new Error(`snapshot ${JSON.stringify(snap)}`);
    const first = await call("session.restore", {});
    const second = await call("session.restore", {});
    if (!first.ok || !second.ok) throw new Error("restore failed");
    const listed = await call("proposal.list", { status: "pending" });
    const n = listed.result?.proposals?.length ?? 0;
    if (!listed.ok || n !== 1) {
      throw new Error(`proposal applied or duplicated on resume: ${n}`);
    }
    const disk = fs.readFileSync(path.join(ws, "src/main.rs"), "utf8");
    if (disk !== original) {
      throw new Error(`resume wrote the file: ${JSON.stringify(disk)}`);
    }
  } catch (err) {
    console.error("R0.2 FAIL: resume no-double-apply", err);
    process.exit(1);
  } finally {
    child.kill();
  }
}
