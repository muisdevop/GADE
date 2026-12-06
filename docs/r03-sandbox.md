# R0.3 execution tiers

Direct is the default, and it is the only tier that runs a command today.
Sandboxed means Windows AppContainer: a restricted token, no network unless a
grant is recorded, and no access to the user profile unless a grant is recorded.
That work is not done. GADE does not pretend a working-directory jail or a Job
Object is that boundary. Job Objects are used only to kill a process tree when
a command times out or the user stops it.

`exec.tier` returns:

- `tier`: `direct`
- `default_tier`: `direct`
- `sandboxed_available`: `false`
- `sandboxed_status`: `upcoming`

A request with `tier: "sandboxed"` fails with `SANDBOX_UNAVAILABLE` and does not
run the command. The function behind that answer is
`gade_platform::sandbox::launch_sandboxed`. A later change should implement
AppContainer there, redirect tool caches into the workspace, and only then
report `sandboxed_available: true`. Until that lands, Full access still requires
the Direct-tier acknowledgment.

ACP (a shared engine trait for stub, Qwen, and later providers) is not part of
this scaffold. The eval harness already keeps the gold-patch score and the live
model score in separate fields.
