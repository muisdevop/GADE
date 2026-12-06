#!/usr/bin/env node
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const scripts = [
  "m1_checklist.mjs",
  "m2_checklist.mjs",
  "m3_checklist.mjs",
  "m4_checklist.mjs",
  "m5_checklist.mjs",
  "m6_checklist.mjs",
  "m7_checklist.mjs",
  "m8_checklist.mjs",
  "m9_checklist.mjs",
  "m10_checklist.mjs",
  "r01_acceptance.mjs",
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
console.log("\nR0.1 smoke: M1–M10 checklists — OK");
