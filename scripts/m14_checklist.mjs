#!/usr/bin/env node
// M14: eval harness, 60-task corpus, stub weighted score ≥ 0.50, live Qwen path.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const bin = path.join(root, "target/debug/gade-eval.exe");
const stubOut = path.join(root, "target/r02-stub.json");
const liveOut = path.join(root, "target/r02-qwen.json");

function fail(message, extra) {
  console.error("M14 FAIL:", message, extra ?? "");
  process.exit(1);
}

const tasks = fs.readdirSync(path.join(root, "corpus/tasks")).filter((f) => f.endsWith(".json"));
if (tasks.length !== 60) fail("corpus task count", tasks.length);
const weights = JSON.parse(fs.readFileSync(path.join(root, "corpus/categories.json"), "utf8"));
const weightSum = Object.values(weights).reduce((a, b) => a + b, 0);
if (Math.abs(weightSum - 1) > 1e-9) fail("weights must sum to 1", weightSum);
if (Object.keys(weights).length !== 10) fail("category count", Object.keys(weights));

const stub = spawnSync(bin, ["--engine", "stub", "--out", stubOut], { cwd: root, encoding: "utf8" });
if (stub.status !== 0) fail("stub engine", stub.stderr || stub.stdout);
const body = JSON.parse(fs.readFileSync(stubOut, "utf8"));
if (body.engine !== "stub" || body.tasks_total !== 60) fail("stub schema", body);
if (!Array.isArray(body.ci95) || body.ci95.length !== 2) fail("ci95", body.ci95);
if (typeof body.unattended_completion_rate !== "number") fail("unattended", body);
if (body.score_kind !== "harness_oracle") fail("stub score_kind", body.score_kind);
if (body.agent !== null) fail("stub must not publish an agent score", body.agent);
if (!body.harness_oracle || body.harness_oracle.weighted_score !== body.weighted_score) {
  fail("harness_oracle", body.harness_oracle);
}
if (!(body.weighted_score >= 0.5)) fail("stub grader below 0.50", body.weighted_score);
if (body.tasks.length !== 60) fail("per-task rows", body.tasks.length);
const task0 = body.tasks[0];
for (const key of ["score", "tests_passed_ratio", "diff_minimality", "human_review"]) {
  if (typeof task0[key] !== "number") fail(`missing ${key}`, task0);
}

const live = spawnSync(bin, ["--engine", "qwencloud", "--out", liveOut, "--limit", "1"], {
  cwd: root,
  encoding: "utf8",
});
if (live.status === 3) {
  const skipped = JSON.parse(fs.readFileSync(liveOut, "utf8"));
  if (skipped.skipped !== true || skipped.engine !== "qwencloud") fail("qwen skip schema", skipped);
  if (skipped.agent !== null || skipped.harness_oracle !== null) fail("qwen skip scores", skipped);
  console.log("M14 checklist: stub grader", body.weighted_score, "(not agent competence) qwencloud skipped (no key) — OK");
} else if (live.status === 0) {
  const scored = JSON.parse(fs.readFileSync(liveOut, "utf8"));
  if (scored.engine !== "qwencloud" || !Array.isArray(scored.ci95)) fail("qwen schema", scored);
  if (scored.score_kind !== "agent" || !scored.agent || scored.agent.weighted_score !== scored.weighted_score) {
    fail("qwen agent score", scored);
  }
  if (scored.harness_oracle !== null) fail("live run must not claim the oracle", scored.harness_oracle);
  const blob = JSON.stringify(scored);
  if (process.env.GADE_QWEN_API_KEY && blob.includes(process.env.GADE_QWEN_API_KEY)) {
    fail("qwen key leaked into results");
  }
  console.log("M14 checklist: stub", body.weighted_score, "qwencloud", scored.weighted_score, "— OK");
} else {
  fail("qwencloud engine", live.stderr || live.stdout);
}
