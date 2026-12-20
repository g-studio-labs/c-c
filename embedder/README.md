# embedder

Vectors for cac search. It only computes: no database, no secrets. The backend fills the table and calls it for queries.

- Model: `Xenova/bge-m3` (`BAAI/bge-m3` ONNX export), `onnx/model_quantized.onnx` (int8) + `tokenizer.json`, MIT license. Pinned by sha256 in `embedder/config.py` and the `Dockerfile` (the build and the start-up both check it). Changing the file changes the model name (`bge-m3-int8@<12 of the sha>`), so the backend re-embeds.
- `POST /embed {"kind":"query"|"passage","texts":[≤16]}` → `{"model","dims":1024,"embeddings"}`; 400 bad input, 413 body over 256 KiB, 503 while the model loads. `bge-m3` uses empty prefixes (`""`) for both query and passage. `GET /healthz`, `GET /readyz`.
- CLS pooling (`last_hidden_state[:, 0]`), L2 norm, truncated at 512 tokens by default (`EMBED_MAX_TOKENS`), one text per ONNX run (a padded batch moved components by up to 0.024588, measured).
- No authentication: the ingress `CiliumNetworkPolicy` is the boundary. The log never carries text.

Tests: `uv run --frozen pytest -q`. The `model` tests need the files in `EMBED_MODEL_DIR` (skipped without them; `EMBED_REQUIRE_MODEL=1` makes that a failure, for CI).
