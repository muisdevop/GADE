#!/usr/bin/env node
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const scripts = [
  "m11_checklist.mjs",
  "m12_checklist.mjs",
  "m13_checklist.mjs",
  "m14_checklist.mjs",
  "r02_acceptance.mjs",
];

function run(script) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, [path.join(root, "scripts", script)], {
      cwd: root,
      stdio: "inherit",
    });
    child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(`${script} exited ${code}`))));
    child.on("error", reject);
  });
}

for (const s of scripts) {
  console.log(`\n== ${s} ==`);
  await run(s);
}
console.log("\nR0.2 smoke: M11–M14 + acceptance — OK");
