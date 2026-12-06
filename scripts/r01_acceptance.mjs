#!/usr/bin/env node
/**
 * R0.1 acceptance — §15.1 R1-01..R1-14 and the §14.3 gate mechanics.
 * Runs headless against gade-core; installer/UI items are config/binary checks.
 */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ACK = "I understand commands run unsandboxed";
const results = [];

function pass(id, detail = "") {
  results.push({ id, ok: true, detail });
  console.log(`PASS ${id}${detail ? ` — ${detail}` : ""}`);
}
function fail(id, detail) {
  results.push({ id, ok: false, detail });
  console.error(`FAIL ${id} — ${detail}`);
}

function rpc(dataDir, lines, { killAfterMs } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(core, [], {
      env: { ...process.env, GADE_DATA_DIR: dataDir },
      stdio: ["pipe", "pipe", "pipe"],
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d.toString()));
    child.on("error", reject);
    child.stdin.write(lines.join("\n") + "\n");
    if (killAfterMs != null) {
      setTimeout(() => {
        try {
          child.kill();
        } catch {
          /* already gone */
        }
      }, killAfterMs);
    } else {
      child.stdin.end();
    }
    child.on("close", () => {
      const rows = out
        .split("\n")
        .filter(Boolean)
        .map((l) => {
          try {
            return JSON.parse(l);
          } catch {
            return null;
          }
        })
        .filter(Boolean);
      resolve(rows);
    });
  });
}

const by = (rows) => Object.fromEntries(rows.filter((r) => "ok" in r).map((r) => [r.id, r]));

function mkWorkspace(tag) {
  const ws = fs.mkdtempSync(path.join(os.tmpdir(), `gade-r01-${tag}-`));
  const dataDir = path.join(ws, ".gade-data");
  fs.mkdirSync(path.join(ws, "src"), { recursive: true });
  fs.mkdirSync(dataDir, { recursive: true });
  return { ws, dataDir, wsArg: ws.replace(/\\/g, "/") };
}

// --- R1-01 installer / launch prerequisites ---
{
  const conf = JSON.parse(
    fs.readFileSync(path.join(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8"),
  );
  if (conf.bundle?.active === true && (conf.bundle.targets || []).includes("nsis")) {
    pass("R1-01", "NSIS bundle active; core binary present for sideload");
  } else {
    fail("R1-01", "bundle.active must be true with nsis target");
  }
  if (!fs.existsSync(core)) {
    fail("R1-01b", `missing ${core} — run cargo build -p gade-core`);
  } else {
    pass("R1-01b", "gade-core.exe built");
  }
}

// --- R1-02 open / edit / save ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r102");
  fs.writeFileSync(path.join(ws, "src/a.txt"), "v1\n");
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "file.read", params: { path: "src/a.txt" } }),
  ]);
  const r0 = by(rows);
  const hash = r0[2]?.result?.hash;
  const rows2 = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({
      id: 2,
      method: "file.write",
      params: { path: "src/a.txt", content: "v2\n", expected_hash: hash },
    }),
    JSON.stringify({ id: 3, method: "file.read", params: { path: "src/a.txt" } }),
  ]);
  const r = by(rows2);
  if (r[2]?.ok && r[3]?.result?.content === "v2\n") pass("R1-02", "write/read");
  else fail("R1-02", JSON.stringify(r));
}

// --- R1-03 four modes; Chat writes nothing ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r103");
  fs.writeFileSync(path.join(ws, "src/a.txt"), "keep\n");
  const propose = JSON.stringify({ tool: "propose", path: "src/a.txt", content: "changed\n" });
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "chat" } }),
    JSON.stringify({ id: 3, method: "agent.send", params: { text: propose } }),
    JSON.stringify({ id: 4, method: "file.read", params: { path: "src/a.txt" } }),
    JSON.stringify({ id: 5, method: "mode.set", params: { mode: "review", confirm: true } }),
    JSON.stringify({ id: 6, method: "mode.set", params: { mode: "semi", confirm: true } }),
    JSON.stringify({
      id: 7,
      method: "mode.set",
      params: { mode: "full", confirm: true, direct_ack: ACK },
    }),
    JSON.stringify({ id: 8, method: "mode.get", params: {} }),
  ]);
  const r = by(rows);
  const disk = fs.readFileSync(path.join(ws, "src/a.txt"), "utf8");
  if (disk === "keep\n" && r[8]?.result?.mode === "full") pass("R1-03", "chat inert; four modes");
  else fail("R1-03", `disk=${JSON.stringify(disk)} mode=${r[8]?.result?.mode}`);
}

// --- R1-04 multi-file hunk review; reject leaves disk unchanged ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r104");
  fs.writeFileSync(path.join(ws, "src/a.txt"), "a\nb\nc\nd\n");
  fs.writeFileSync(path.join(ws, "src/b.txt"), "x\ny\n");
  const propA = JSON.stringify({
    tool: "propose",
    path: "src/a.txt",
    content: "a\nB\nc\nD\n",
  });
  const propB = JSON.stringify({
    tool: "propose",
    path: "src/b.txt",
    content: "x\nY\n",
  });
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review", confirm: true } }),
    JSON.stringify({ id: 3, method: "agent.send", params: { text: propA } }),
    JSON.stringify({ id: 4, method: "agent.send", params: { text: propB } }),
  ]);
  const r = by(rows);
  const idA = r[3]?.result?.proposals?.[0]?.id;
  const idB = r[4]?.result?.proposals?.[0]?.id;
  if (!idA || !idB) {
    fail("R1-04", "missing proposals");
  } else {
    const beforeA = fs.readFileSync(path.join(ws, "src/a.txt"), "utf8");
    const rows2 = await rpc(dataDir, [
      JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
      JSON.stringify({ id: 2, method: "proposal.hunks", params: { id: idA } }),
      JSON.stringify({ id: 3, method: "proposal.reject_hunk", params: { id: idA, hunk: 0 } }),
      JSON.stringify({ id: 4, method: "file.read", params: { path: "src/a.txt" } }),
      JSON.stringify({ id: 5, method: "proposal.reject_hunk", params: { id: idA, hunk: 0 } }),
      JSON.stringify({ id: 6, method: "proposal.accept", params: { id: idB } }),
      JSON.stringify({ id: 7, method: "file.read", params: { path: "src/b.txt" } }),
    ]);
    const r2 = by(rows2);
    const afterReject = r2[4]?.result?.content;
    const hunkCount = r2[2]?.result?.hunks?.length ?? 0;
    const diskA = fs.readFileSync(path.join(ws, "src/a.txt"), "utf8");
    const diskB = fs.readFileSync(path.join(ws, "src/b.txt"), "utf8");
    if (
      r2[3]?.ok &&
      r2[3].result.disk_unchanged === true &&
      afterReject === beforeA &&
      diskA === beforeA &&
      diskB === "x\nY\n" &&
      hunkCount >= 1
    ) {
      pass("R1-04", `reject hunk disk unchanged; accepted b; hunks=${hunkCount}`);
    } else {
      fail(
        "R1-04",
        JSON.stringify({
          reject: r2[3],
          afterReject,
          diskA,
          diskB,
          hunks: r2[2]?.result?.hunks,
        }),
      );
    }
  }
}

// --- R1-05 semi-auto + session revert ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r105");
  fs.writeFileSync(path.join(ws, "src/a.txt"), "orig\n");
  const propose = JSON.stringify({ tool: "propose", path: "src/a.txt", content: "semi\n" });
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "semi", confirm: true } }),
    JSON.stringify({ id: 3, method: "agent.send", params: { text: propose } }),
    JSON.stringify({ id: 4, method: "journal.list", params: {} }),
    JSON.stringify({ id: 5, method: "session.revert", params: {} }),
    JSON.stringify({ id: 6, method: "file.read", params: { path: "src/a.txt" } }),
  ]);
  const r = by(rows);
  if (
    r[3]?.result?.proposals?.[0]?.applied &&
    (r[4]?.result?.entries?.length ?? 0) >= 1 &&
    r[6]?.result?.content === "orig\n"
  ) {
    pass("R1-05", "semi write + session revert");
  } else fail("R1-05", JSON.stringify({ p: r[3]?.result, j: r[4]?.result, f: r[6]?.result }));
}

// --- R1-06 full access + pause + revert ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r106");
  fs.writeFileSync(path.join(ws, "src/a.txt"), "full0\n");
  const propose = JSON.stringify({ tool: "propose", path: "src/a.txt", content: "full1\n" });
  const t0 = Date.now();
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({
      id: 2,
      method: "mode.set",
      params: { mode: "full", confirm: true, direct_ack: ACK },
    }),
    JSON.stringify({ id: 3, method: "agent.send", params: { text: propose } }),
    JSON.stringify({ id: 4, method: "agent.pause", params: {} }),
    JSON.stringify({ id: 5, method: "session.revert", params: {} }),
    JSON.stringify({ id: 6, method: "file.read", params: { path: "src/a.txt" } }),
  ]);
  const r = by(rows);
  const pauseMs = r[4]?.result?.within_ms ?? Date.now() - t0;
  if (
    r[3]?.ok &&
    r[4]?.result?.paused === true &&
    pauseMs <= 1000 &&
    r[6]?.result?.content === "full0\n"
  ) {
    pass("R1-06", `full run + pause ${pauseMs}ms + revert`);
  } else fail("R1-06", JSON.stringify({ pause: r[4], file: r[6], pauseMs }));
}

// --- R1-07 mode confirmation ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r107");
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review" } }),
    JSON.stringify({ id: 3, method: "mode.set", params: { mode: "review", confirm: true } }),
    JSON.stringify({ id: 4, method: "mode.set", params: { mode: "chat" } }),
  ]);
  const r = by(rows);
  if (!r[2]?.ok && r[3]?.ok && r[4]?.ok) pass("R1-07", "up confirms; down immediate");
  else fail("R1-07", JSON.stringify({ up: r[2], ok: r[3], down: r[4] }));
}

// --- R1-08 secrets not in db/events ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r108");
  const secret = `sk-r01-test-${Date.now()}-do-not-leak`;
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({
      id: 2,
      method: "providers.configure",
      params: {
        id: "openai",
        family: "openai",
        endpoint: "https://api.openai.com/v1",
        model: "gpt-4.1",
        api_key: secret,
        secret_name: "provider-openai-r01",
      },
    }),
  ]);
  const r = by(rows);
  const blob = JSON.stringify(rows);
  let dbLeak = false;
  for (const f of fs.readdirSync(dataDir, { recursive: true })) {
    const p = path.join(dataDir, String(f));
    if (fs.statSync(p).isFile()) {
      const txt = fs.readFileSync(p);
      if (txt.includes(secret)) dbLeak = true;
    }
  }
  if (r[2]?.ok && !blob.includes(secret) && !dbLeak) pass("R1-08", "secret not in wire/db");
  else fail("R1-08", `ok=${r[2]?.ok} wireLeak=${blob.includes(secret)} dbLeak=${dbLeak}`);
}

// --- R1-09 approval payload in review ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r109");
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review", confirm: true } }),
    JSON.stringify({
      id: 3,
      method: "agent.send",
      params: { text: JSON.stringify({ tool: "exec", command: "echo r109" }) },
    }),
  ]);
  const r = by(rows);
  const ap = r[3]?.result?.approval;
  if (ap?.payload?.command === "echo r109") pass("R1-09", "approval shows payload");
  else fail("R1-09", JSON.stringify(r[3]?.result));
}

// --- R1-10 denied structured; no auto-retry ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r110");
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "chat" } }),
    JSON.stringify({
      id: 3,
      method: "agent.send",
      params: { text: JSON.stringify({ tool: "exec", command: "echo no" }) },
    }),
  ]);
  const r = by(rows);
  if (r[3]?.ok && r[3].result.tool?.denied) pass("R1-10", "structured deny");
  else fail("R1-10", JSON.stringify(r[3]));
}

// --- R1-11 history survives process restart ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r111");
  await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "chat" } }),
    JSON.stringify({ id: 3, method: "agent.send", params: { text: "hello r111" } }),
  ]);
  const rows2 = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "agent.history", params: {} }),
  ]);
  const msgs = by(rows2)[2]?.result?.messages ?? [];
  if (msgs.some((m) => String(m.content).includes("hello r111"))) {
    pass("R1-11", "history intact after core restart");
  } else fail("R1-11", JSON.stringify(msgs.slice(-3)));
}

// --- R1-12 scrubbed env / timeout / tree kill ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r112");
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({
      id: 2,
      method: "mode.set",
      params: { mode: "full", confirm: true, direct_ack: ACK },
    }),
    JSON.stringify({
      id: 3,
      method: "tool.call",
      params: {
        name: "exec",
        args: { command: "ping -n 5 127.0.0.1 >nul", timeout_secs: 1 },
      },
    }),
  ]);
  const r = by(rows);
  if (r[3]?.ok && r[3].result.timed_out === true && r[3].result.tree_kill === true) {
    pass("R1-12", "timeout + tree_kill");
  } else fail("R1-12", JSON.stringify(r[3]));
}

// --- R1-13 transcript links ---
{
  const { ws, dataDir, wsArg } = mkWorkspace("r113");
  fs.writeFileSync(path.join(ws, "src/a.txt"), "z\n");
  const propose = JSON.stringify({ tool: "propose", path: "src/a.txt", content: "Z\n" });
  const rows = await rpc(dataDir, [
    JSON.stringify({ id: 1, method: "workspace.open", params: { path: wsArg } }),
    JSON.stringify({ id: 2, method: "mode.set", params: { mode: "review", confirm: true } }),
    JSON.stringify({ id: 3, method: "agent.send", params: { text: propose } }),
    JSON.stringify({ id: 4, method: "agent.history", params: {} }),
  ]);
  const r = by(rows);
  const links = r[3]?.result?.links ?? [];
  const hist = r[4]?.result?.messages ?? [];
  const last = hist[hist.length - 1];
  if (links.some((l) => l.kind === "proposal") && last?.meta?.links) {
    pass("R1-13", "links on reply + history meta");
  } else fail("R1-13", JSON.stringify({ links, meta: last?.meta }));
}

// --- R1-14 / §14.3 gate summary ---
{
  const gate = results.filter((x) =>
    ["R1-04", "R1-06", "R1-08", "R1-11"].includes(x.id),
  );
  if (gate.every((x) => x.ok)) pass("R1-14", "§14.3 mechanics covered by R1-04/06/08/11");
  else fail("R1-14", "gate prerequisites failed");
}

const failed = results.filter((r) => !r.ok);
console.log(`\nR0.1 acceptance: ${results.length - failed.length}/${results.length} passed`);
if (failed.length) {
  console.error("Failed:", failed.map((f) => f.id).join(", "));
  process.exit(1);
}
console.log("R0.1 acceptance: OK");
