# R0.2 evaluation corpus

Miniature stand-ins for the ten §11.2 categories (six tasks each). The fixtures live in
this repository so CI does not clone upstream projects. Each task maps to the category
it is named for: repository comprehension, bug fixing, feature implementation, multi-file
refactoring, test authoring, failure diagnosis, dependency changes, git workflows,
database and API changes, and long-horizon autonomy.

`categories.json` holds the §11.2 weights (they sum to 1). `gade-eval --engine stub`
applies each task's gold patch through `gade-core` and scores

`0.7 × tests_passed_ratio + 0.2 × diff_minimality + 0.1 × human_review`.

That number is `harness_oracle` in the results file. A stub score of 1.00 means the
grader accepted the gold patch. It is not agent competence. The CI gate of ≥ 0.50
checks the grader only.

In this harness `human_review` is the automated check ratio, so the formula and the
bootstrap 95% interval still run without a human panel. `--engine qwencloud` sends the
same prompts to the `provider-qwencloud` secret (or `GADE_QWEN_API_KEY`) and records
the result as `agent`. The key is not stored in the results file.

Regenerate the task files with `node corpus/generate.mjs`.

## Rerun and cost

The stub engine is free and is the CI gate. It grades the gold patch (`harness_oracle`).
Do not treat that number as agent competence, and do not replace it with a live score.

`--engine qwencloud` calls the Qwen Token Plan endpoint and spends account quota.
Do not rerun the full 60-task live corpus on every commit. When a key is present, the
acceptance script sends one task (`--limit 1`) so a wiring check is cheap. A full
live run is an explicit, separate decision. A missing key, or a stored value that
looks like an error (`NO_IPC`, Tauri IPC), skips the live engine. That skip does
not fail the stub gate. Live results are recorded as `agent`, never as the oracle.
