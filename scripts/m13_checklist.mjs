#!/usr/bin/env node
// M13: five provider presets, git fetch/pull/push/blame, symbol navigation RPCs.
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const core = path.join(root, "target/debug/gade-core.exe");
const ws = fs.mkdtempSync(path.join(os.tmpdir(), "gade-m13-"));
const bare = `${ws}-bare`;
const dataDir = path.join(ws, ".gade-data");
fs.mkdirSync(path.join(ws, "src"), { recursive: true });
fs.mkdirSync(dataDir, { recursive: true });
fs.writeFileSync(path.join(ws, "src/main.rs"), "fn main() {}\nfn calls_main() { main(); }\n");
fs.writeFileSync(path.join(ws, "src/lib.rs"), "fn defined_here() {}\n");

function git(args, cwd = ws) {
  const res = spawnSync("git", args, { cwd, encoding: "utf8" });
  if (res.status !== 0) {
    console.error("M13 FAIL: git", args.join(" "), res.stderr || res.stdout);
    process.exit(1);
  }
}
git(["init"]);
git(["config", "user.email", "gade@test"]);
git(["config", "user.name", "gade"]);
git(["add", "src/main.rs", "src/lib.rs"]);
git(["commit", "-m", "init"]);
git(["init", "--bare", bare], process.cwd());
git(["remote", "add", "origin", bare]);
git(["push", "-u", "origin", "HEAD"]);

const wsArg = ws.replace(/\\/g, "/");

function fail(message, extra) {
  console.error("M13 FAIL:", message, extra ?? "");
  process.exit(1);
}

function connect() {
  const child = spawn(core, [], {
    env: { ...process.env, GADE_DATA_DIR: dataDir },
    stdio: ["pipe", "pipe", "pipe"],
  });
  let buf = "";
  const pending = new Map();
  let next = 1;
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
  return {
    call(method, params = {}, ms = 20000) {
      const id = next++;
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error(`timeout ${method}`));
        }, ms);
        pending.set(id, (msg) => {
          clearTimeout(timer);
          resolve(msg);
        });
        child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
      });
    },
    close() {
      child.stdin.end();
      child.kill();
    },
  };
}

const rpc = connect();
const opened = await rpc.call("workspace.open", { path: wsArg });
if (!opened.ok) fail("open", opened);
const presets = await rpc.call("providers.list", {});
const builtins = presets.result?.builtins ?? [];
const ids = builtins.map((b) => b.id);
if (ids.length !== 6) fail("preset count", ids);
for (const id of ["anthropic", "openai", "qwencloud", "qwencloud-anthropic", "openrouter", "ollama"]) {
  if (!ids.includes(id)) fail(`missing ${id}`, ids);
}
const qwen = builtins.find((b) => b.id === "qwencloud");
const qwenAnthropic = builtins.find((b) => b.id === "qwencloud-anthropic");
const router = builtins.find((b) => b.id === "openrouter");
const ollama = builtins.find((b) => b.id === "ollama");
if (qwen?.default_endpoint !== "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1") {
  fail("qwen endpoint", qwen);
}
if (qwen?.default_model !== "qwen3.7-plus" || qwen?.secret_name !== "provider-qwencloud") fail("qwen model", qwen);
if (qwenAnthropic?.family !== "anthropic") fail("qwen anthropic family", qwenAnthropic);
if (qwenAnthropic?.default_endpoint !== "https://token-plan.maas.qwencloudapi.com/apps/anthropic") {
  fail("qwen anthropic endpoint", qwenAnthropic);
}
if (qwenAnthropic?.default_model !== "qwen3.7-plus" || qwenAnthropic?.secret_name !== "provider-qwencloud") {
  fail("qwen anthropic secret", qwenAnthropic);
}
if (!String(router?.default_endpoint || "").includes("openrouter.ai")) fail("openrouter", router);
if (!String(ollama?.default_endpoint || "").includes("127.0.0.1:11434")) fail("ollama", ollama);
if (ollama?.auth !== "none") fail("ollama auth", ollama);
const body = await rpc.call("providers.build_request", {
  family: "openai",
  model: "qwen-plus",
  text: "hello",
});
if (!body.ok || body.result?.body?.model !== "qwen-plus") fail("qwen request shape", body);

const waited = await rpc.call("index.wait", { timeout_ms: 20000 }, 25000);
if (!waited.ok) fail("index", waited);
const defs = await rpc.call("index.definition", { name: "defined_here" });
if (!defs.ok || !defs.result.definitions?.some((d) => d.path === "src/lib.rs")) fail("definition", defs);
const refs = await rpc.call("index.references", { name: "main" });
if (!refs.ok || !refs.result.references?.some((r) => r.path === "src/main.rs" && r.kind === "call")) {
  fail("references", refs);
}

const fetched = await rpc.call("git.fetch", {});
if (!fetched.ok) fail("fetch", fetched);
const pulled = await rpc.call("git.pull", {});
if (!pulled.ok) fail("pull", pulled);
const wrote = await rpc.call("file.write", {
  path: "src/main.rs",
  content: "fn main() { println!(\"m13\"); }\nfn calls_main() { main(); }\n",
});
if (!wrote.ok) fail("write", wrote);
const staged = await rpc.call("git.stage", { paths: ["src/main.rs"] });
if (!staged.ok) fail("stage", staged);
const committed = await rpc.call("git.commit", { message: "m13 checklist" });
if (!committed.ok) fail("commit", committed);
const pushed = await rpc.call("git.push", {});
if (!pushed.ok) fail("push", pushed);
const blame = await rpc.call("git.blame", { path: "src/main.rs" });
if (!blame.ok || !(blame.result?.lines?.length >= 1)) fail("blame", blame);
if (!blame.result.lines.some((l) => String(l.text || "").includes("fn main"))) fail("blame text", blame.result.lines?.slice(0, 3));

git(["remote", "set-url", "origin", "https://user:supersecret-token@127.0.0.1:1/no.git"]);
const auth = await rpc.call("git.fetch", {}, 15000);
const blob = JSON.stringify(auth);
if (auth.ok) fail("bad remote should fail", auth);
if (blob.includes("supersecret-token")) fail("secret leaked in git error", blob);
rpc.close();
console.log("M13 checklist: presets + git remotes + symbol navigation — OK");
