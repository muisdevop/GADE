# R0.3 execution tiers

Direct is the default. It runs the command with a scrubbed environment and a Job Object that kills the process tree on timeout or cancel. It does not restrict the filesystem or the network.

Sandboxed is a **best-effort** Windows path. It is not AppContainer, and GADE does not report it as one.

What a sandboxed launch actually tries:

| Control | What happens |
| --- | --- |
| Job Object | Kill on job close. UI restrictions (clipboard, desktop, display, exit windows, system parameters, global atoms). |
| Network | Job bandwidth cap, tried at 0 bytes/sec then 1. `network_blocked` is true only when the OS accepted the cap **and** the process was assigned to the job. This is not a firewall. |
| Token | A restricted token: privileges dropped, Administrators deny-only when that SID can be disabled, medium integrity when `SetTokenInformation` accepts it. Launch uses `CreateProcessAsUserW`, then `CreateProcessWithTokenW`. Both need privileges a normal interactive token often does not have (`SeAssignPrimaryTokenPrivilege`, `SeImpersonatePrivilege`). When they fail, the command still runs, and the result says `token: "inherited"`. |
| Working directory | The workspace, or a bound worktree under `.gade/worktrees`. |
| Profile redirect | `USERPROFILE`, `HOME`, `TEMP`, `TMP`, `APPDATA`, and `LOCALAPPDATA` point at `.gade/sandbox` inside that directory. |
| Writes outside the workspace | **Not OS-enforced.** Known-folder APIs still see the real user profile. A command with an absolute path can still write there. |
| AppContainer | Not implemented. |

`exec.tier` returns `tier: "direct"`, `default_tier: "direct"`, `sandboxed_available: true`, `sandboxed_status: "partial"`, and an `enforced` object from `gade_platform::sandbox::capability`. A request with `tier: "sandboxed"` runs under those constraints and returns the same shape plus a `constraints` object for that process. Full access still requires the Direct-tier acknowledgment, because Direct remains the default.

Deny rules run first. A denied command is not executed on either tier.

`.gade/.gitignore` gains `sandbox/` and `worktrees/` the first time a sandbox directory is prepared, so those trees do not show up as project source.
