#!/usr/bin/env node
/** Copy gade-core next to the Tauri externalBin path for the installer. */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execSync } from "node:child_process";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const triple = process.env.TAURI_ENV_TARGET_TRIPLE || "x86_64-pc-windows-msvc";
const binDir = path.join(root, "apps/desktop/src-tauri/binaries");
fs.mkdirSync(binDir, { recursive: true });

const srcCandidates = [
  path.join(root, "target/release/gade-core.exe"),
  path.join(root, "target/debug/gade-core.exe"),
  path.join(root, "target/release/gade-core"),
  path.join(root, "target/debug/gade-core"),
];

let src = srcCandidates.find((p) => fs.existsSync(p));
if (!src) {
  console.log("prepare_sidecar: building gade-core (release)…");
  execSync("cargo build -p gade-core --release", { cwd: root, stdio: "inherit" });
  src = srcCandidates.find((p) => fs.existsSync(p));
}
if (!src) {
  console.error("prepare_sidecar: gade-core binary not found");
  process.exit(1);
}

const ext = src.endsWith(".exe") ? ".exe" : "";
const dest = path.join(binDir, `gade-core-${triple}${ext}`);
fs.copyFileSync(src, dest);
console.log(`prepare_sidecar: ${src} → ${dest}`);
