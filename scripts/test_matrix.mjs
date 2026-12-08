#!/usr/bin/env node
/** Run the four core layers, then the stdio end-to-end flow. UI is a separate pass. */
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

const layers = [
  ["unit", "cargo", ["test", "-p", "gade-core", "--offline", "unit_", "--", "--test-threads=1"]],
  ["integration", "cargo", ["test", "-p", "gade-core", "--offline", "integration_rewards", "--", "--test-threads=1"]],
  ["functional", "cargo", ["test", "-p", "gade-core", "--offline", "functional_invite", "--", "--test-threads=1"]],
  [
    "regression",
    "cargo",
    ["test", "-p", "gade-core", "--offline", "computer_click_is_denied", "--", "--test-threads=1"],
  ],
  ["regression-catalog", "cargo", ["test", "-p", "gade-core", "--offline", "tools_catalog_has_twelve", "--", "--test-threads=1"]],
];

for (const [name, cmd, args] of layers) {
  console.log(`\n== ${name} ==`);
  const result = spawnSync(cmd, args, { cwd: root, stdio: "inherit", shell: true });
  if (result.status !== 0) {
    console.error(`${name} FAILED`);
    process.exit(result.status ?? 1);
  }
}

console.log("\n== e2e ==");
const e2e = spawnSync("node", ["scripts/e2e_account.mjs"], { cwd: root, stdio: "inherit", shell: true });
if (e2e.status !== 0) {
  console.error("e2e FAILED");
  process.exit(e2e.status ?? 1);
}
console.log("\nmatrix: unit, integration, functional, regression, e2e passed");
