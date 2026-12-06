# Qwen Cloud Token Plan

GADE's `qwencloud` preset follows the official Token Plan docs:

- OpenAI-compatible base URL: `https://token-plan.maas.qwencloudapi.com/compatible-mode/v1`
- Chat path: `POST /chat/completions`
- Model: `qwen3.7-plus`
- Auth: `Authorization: Bearer` with a Token Plan key whose prefix is `sk-sp-`
- Anthropic-compatible base, if you pick that preset: `https://token-plan.maas.qwencloudapi.com/apps/anthropic` with `x-api-key`

Token Plan is Singapore-only. The host has no region id. Pay-as-you-go keys (`sk-ws-`, or a legacy `sk-` prefix) and regional hosts such as `ap-southeast-1.maas.qwencloudapi.com` are a different product. Mixing them returns 401. The error text names the mismatch and does not print the key.

Streaming is on for Token Plan by default, with `stream_options.include_usage`. Qwen Cloud documents that several models only accept `stream: true` (Qwen3 open-source, QwQ, QVQ, and the Omni models). Token Plan text chat uses the same compatible-mode API, so GADE does not send a non-streaming body to that host.

## Verify a live call

Do this from the GADE desktop window, or from a terminal if you already stored a key. Never commit the key and never paste it into chat logs.

1. Open GADE with `npm run tauri dev` inside `apps/desktop`.
2. In the agent column, paste the `sk-sp-` key and click **Save Qwen**. The status line should say the key was saved. **Clear Qwen key** removes `provider-qwencloud` from the OS keystore.
3. Open a workspace, set mode to Chat, and send a short prompt such as `Reply with the single word pong.`
4. A 401 names the key shape (Token Plan versus pay-as-you-go) and the Singapore host. It does not echo the secret.

From a terminal, with the key only in the environment or the OS keystore:

```powershell
$env:GADE_QWEN_API_KEY = "sk-sp-..."   # this shell only
cargo test -p gade-core --lib live_token_plan_if_configured -- --ignored --nocapture
```

If neither `GADE_QWEN_API_KEY` nor a usable `provider-qwencloud` keystore entry is present, the test prints a skip line and passes. If a key is present, a failure is the provider error with the secret redacted.
