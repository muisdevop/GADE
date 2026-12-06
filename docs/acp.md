# ACP attach

GADE exposes a small handshake on the same newline-delimited JSON pipe as every other method. It is not an ACP process launcher and it does not start Claude or any other external agent.

```json
{"id":1,"method":"acp.hello","params":{"client":"example","protocol":1}}
```

`acp.handshake` is the same call. The result is:

- `protocol`: `gade-acp`
- `version`: `1`
- `compatible`: true when the client asked for protocol 1
- `engines`: `stub` (local) and `qwencloud` (OpenAI-compatible Token Plan through `providers.chat`)
- `methods`: `acp.hello`, `acp.handshake`, `acp.session`

`acp.hello` does not need a workspace. `acp.session` does. It returns the editor session id, the project id, and that session's worktree path when one is bound.

Completion stays on `providers.chat` and `agent.send`. A future client attaches by speaking this protocol to the core. It does not get a second process.
