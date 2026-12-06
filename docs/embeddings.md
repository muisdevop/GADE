# Retrieval embeddings

`index.retrieve` is hybrid: FTS5 BM25, symbol names, call/import edges, and recency. An optional character-trigram scorer can be fused into that rank.

It is off unless the request sets `semantic: true` or the process has `GADE_EMBEDDINGS=1` (also `true`, `on`, or `yes`). The response includes:

```json
"embed": {
  "enabled": false,
  "kind": "off",
  "model": null,
  "note": "..."
}
```

When it is on, `kind` is `char-ngram` and hits may include the reason `ngram`. The scorer hashes character trigrams into a 256-bin bag and ranks by cosine similarity against indexed file bodies. It is a stand-in, not a neural embedding. `model` stays null.

A local embedding model can replace `gade_index::embed::cosine_ngram` later without changing the `index.retrieve` method. Secret paths stay excluded either way.
