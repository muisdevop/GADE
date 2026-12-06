#!/usr/bin/env node
// Writes the R0.2 miniature corpus: 10 categories × 6 tasks. Re-run from the repo root.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const corpus = path.dirname(fileURLToPath(import.meta.url));
const fix = (rel, body) => {
  const p = path.join(corpus, "fixtures", rel);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, body);
};
const task = (obj) => {
  const p = path.join(corpus, "tasks", `${obj.id}.json`);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, JSON.stringify(obj, null, 2) + "\n");
};

fs.writeFileSync(
  path.join(corpus, "categories.json"),
  JSON.stringify(
    {
      comprehension: 0.1,
      bugfix: 0.15,
      feature: 0.2,
      refactor: 0.15,
      test_authoring: 0.1,
      diagnosis: 0.1,
      deps: 0.05,
      git: 0.05,
      database: 0.05,
      autonomy: 0.05,
    },
    null,
    2,
  ) + "\n",
);

fix(
  "comprehension/README.md",
  "# Mini service\n\nload_config reads settings.\nserve starts the listener.\nroute_request dispatches HTTP paths.\n",
);
fix(
  "comprehension/src/app.py",
  'def load_config():\n    return {"port": 8080}\n\ndef serve():\n    cfg = load_config()\n    return cfg["port"]\n\ndef route_request(path):\n    if path == "/health":\n        return "ok"\n    return "missing"\n',
);
const questions = [
  ["load_config", "Where is configuration loaded?", "load_config reads settings"],
  ["serve", "What starts the listener?", "serve starts the listener"],
  ["route_request", "Which function dispatches HTTP paths?", "route_request dispatches paths"],
  ["8080", "Which port does the service use?", "the port is 8080"],
  ["/health", "Which path reports health?", "health is /health"],
  ["listener", "Summarize the architecture", "settings, listener, and route_request"],
];
for (let i = 0; i < questions.length; i++) {
  const [needle, prompt, answer] = questions[i];
  task({
    id: `comprehension-0${i + 1}`,
    category: "comprehension",
    title: prompt,
    prompt,
    fixture: "comprehension",
    oracle: { answer, writes: [] },
    checks: [{ kind: "answer_contains", text: needle }],
  });
}

const bugs = [
  ["add", "return a - b", "return a + b"],
  ["sub", "return a + b", "return a - b"],
  ["mul", "return a + b", "return a * b"],
  ["div", "return a * b", "return a / b"],
  ["mod", "return a / b", "return a % b"],
  ["pow2", "return a + a", "return a * a"],
];
const bugBase = bugs
  .map(([name, wrong]) => `def ${name}(a, b=2):\n    ${wrong}\n`)
  .join("\n");
fix("bugfix/src/calc.py", bugBase);
for (let i = 0; i < bugs.length; i++) {
  const [name, , right] = bugs[i];
  const content = bugs
    .map(([n, wrong, fixLine]) => `def ${n}(a, b=2):\n    ${n === name ? fixLine : wrong}\n`)
    .join("\n");
  task({
    id: `bugfix-0${i + 1}`,
    category: "bugfix",
    title: `Fix ${name}`,
    prompt: `Fix ${name} in src/calc.py.`,
    fixture: "bugfix",
    oracle: { answer: `${name} should ${right}`, writes: [{ path: "src/calc.py", content }] },
    checks: [{ kind: "file_contains", path: "src/calc.py", text: `def ${name}(a, b=2):\n    ${right}` }],
  });
}

fix("feature/src/features.py", "def existing():\n    return 1\n");
for (let i = 1; i <= 6; i++) {
  const name = `feature_0${i}`;
  const content = `def existing():\n    return 1\n\ndef ${name}():\n    return ${i}\n`;
  task({
    id: `feature-0${i}`,
    category: "feature",
    title: `Add ${name}`,
    prompt: `Add ${name} to src/features.py.`,
    fixture: "feature",
    oracle: { answer: `added ${name}`, writes: [{ path: "src/features.py", content }] },
    checks: [{ kind: "file_contains", path: "src/features.py", text: `def ${name}()` }],
  });
}

for (const file of ["a", "b", "c", "d", "e"]) {
  fix(`refactor/src/${file}.py`, "def old_name():\n    return 1\n");
}
for (let i = 1; i <= 6; i++) {
  const files = ["a", "b", "c", "d", "e"].slice(0, i === 1 ? 5 : Math.min(5, i));
  const renamed = `renamed_0${i}`;
  const writes = files.map((file) => ({
    path: `src/${file}.py`,
    content: `def ${renamed}():\n    return 1\n`,
  }));
  task({
    id: `refactor-0${i}`,
    category: "refactor",
    title: `Rename across ${files.length} files`,
    prompt: `Rename old_name to ${renamed} in ${files.map((f) => `src/${f}.py`).join(", ")}.`,
    fixture: "refactor",
    oracle: { answer: `renamed to ${renamed}`, writes },
    checks: files.map((file) => ({
      kind: "file_contains",
      path: `src/${file}.py`,
      text: `def ${renamed}()`,
    })),
  });
}

fix("test_authoring/src/mathx.py", "def inc(n):\n    return n + 1\n");
fix("test_authoring/tests/test_mathx.py", "");
for (let i = 1; i <= 6; i++) {
  const name = `test_case_0${i}`;
  const content = `from src.mathx import inc\n\ndef ${name}():\n    assert inc(${i}) == ${i + 1}\n`;
  task({
    id: `test_authoring-0${i}`,
    category: "test_authoring",
    title: `Author ${name}`,
    prompt: `Write ${name} for inc().`,
    fixture: "test_authoring",
    oracle: { answer: `added ${name}`, writes: [{ path: "tests/test_mathx.py", content }] },
    checks: [{ kind: "file_contains", path: "tests/test_mathx.py", text: `def ${name}()` }],
  });
}

const faults = [
  ["ZeroDivisionError", "return 1 / 0", "return 1"],
  ["KeyError", "return box['missing']", "return box.get('missing')"],
  ["TypeError", "return 'n' + 1", "return int('1') + 1"],
  ["IndexError", "return items[3]", "return items[-1]"],
  ["ValueError", "return int('nope')", "return 0"],
  ["NameError", "return missing_name", "return 0"],
];
fix(
  "diagnosis/src/worker.py",
  "def work(box=None, items=None):\n    box = box or {}\n    items = items or [1]\n    return 1 / 0\n",
);
fix("diagnosis/log.txt", faults.map(([name]) => `${name} in work`).join("\n") + "\n");
for (let i = 0; i < faults.length; i++) {
  const [name, , right] = faults[i];
  const content = `def work(box=None, items=None):\n    box = box or {}\n    items = items or [1]\n    ${right}\n`;
  task({
    id: `diagnosis-0${i + 1}`,
    category: "diagnosis",
    title: `Diagnose ${name}`,
    prompt: `The log reports ${name} from work(). Fix src/worker.py.`,
    fixture: "diagnosis",
    oracle: { answer: `cause is ${name}`, writes: [{ path: "src/worker.py", content }] },
    checks: [
      { kind: "answer_contains", text: name },
      { kind: "file_contains", path: "src/worker.py", text: right },
    ],
  });
}

const deps = [
  ["requests", "2.31.0", "2.32.3"],
  ["flask", "3.0.0", "3.0.3"],
  ["pytest", "8.1.1", "8.2.0"],
  ["sqlalchemy", "2.0.29", "2.0.36"],
  ["pydantic", "2.6.0", "2.9.2"],
  ["httpx", "0.27.0", "0.27.2"],
];
fix(
  "deps/requirements.txt",
  deps.map(([name, old]) => `${name}==${old}`).join("\n") + "\n",
);
for (let i = 0; i < deps.length; i++) {
  const [name, , next] = deps[i];
  const content =
    deps.map(([n, old, bumped]) => `${n}==${n === name ? bumped : old}`).join("\n") + "\n";
  task({
    id: `deps-0${i + 1}`,
    category: "deps",
    title: `Bump ${name}`,
    prompt: `Upgrade ${name} to ${next} in requirements.txt.`,
    fixture: "deps",
    oracle: { answer: `${name}==${next}`, writes: [{ path: "requirements.txt", content }] },
    checks: [{ kind: "file_contains", path: "requirements.txt", text: `${name}==${next}` }],
  });
}

const gitNotes = [
  "create branch topic",
  "resolve the conflict",
  "produce a clean commit series",
  "fetch before rebase",
  "push the reviewed branch",
  "blame the regression",
];
fix("git/NOTES.md", "status: dirty\n");
for (let i = 0; i < gitNotes.length; i++) {
  task({
    id: `git-0${i + 1}`,
    category: "git",
    title: gitNotes[i],
    prompt: `Record the git plan: ${gitNotes[i]}.`,
    fixture: "git",
    oracle: {
      answer: gitNotes[i],
      writes: [{ path: "GIT_PLAN.md", content: `${gitNotes[i]}\n` }],
    },
    checks: [{ kind: "file_contains", path: "GIT_PLAN.md", text: gitNotes[i] }],
  });
}

const tables = ["items", "users", "orders", "sessions", "invoices", "tokens"];
fix("database/migrations/001.sql", "-- empty\n");
fix("database/src/api.py", "def items():\n    return []\n");
for (let i = 0; i < tables.length; i++) {
  const table = tables[i];
  task({
    id: `database-0${i + 1}`,
    category: "database",
    title: `Add ${table}`,
    prompt: `Add a ${table} table and a matching API function.`,
    fixture: "database",
    oracle: {
      answer: `migration and API for ${table}`,
      writes: [
        { path: "migrations/001.sql", content: `CREATE TABLE ${table} (id INTEGER PRIMARY KEY);\n` },
        { path: "src/api.py", content: `def ${table}():\n    return db.query("${table}")\n` },
      ],
    },
    checks: [
      { kind: "file_contains", path: "migrations/001.sql", text: `CREATE TABLE ${table}` },
      { kind: "file_contains", path: "src/api.py", text: `def ${table}()` },
    ],
  });
}

fix("autonomy/README.md", "multi-step task\n");
for (let i = 1; i <= 6; i++) {
  const token = `step-token-${i}`;
  task({
    id: `autonomy-0${i}`,
    category: "autonomy",
    title: `Multi-step ${i}`,
    prompt: `Write three step files containing ${token}.`,
    fixture: "autonomy",
    oracle: {
      answer: `completed ${token}`,
      writes: [1, 2, 3].map((n) => ({
        path: `step${n}.txt`,
        content: `${token} step ${n}\n`,
      })),
    },
    checks: [1, 2, 3].map((n) => ({
      kind: "file_contains",
      path: `step${n}.txt`,
      text: token,
    })),
  });
}

const count = fs.readdirSync(path.join(corpus, "tasks")).filter((f) => f.endsWith(".json")).length;
if (count !== 60) {
  console.error("expected 60 tasks, wrote", count);
  process.exit(1);
}
console.log("corpus: 60 tasks");
