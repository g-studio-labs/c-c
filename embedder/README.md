# embedder

Vectors for cac search. It only computes: no database, no secrets. The backend fills the table and calls it for queries.

- Model: `Xenova/multilingual-e5-small`, `onnx/model_quantized.onnx` (int8) + `tokenizer.json`, MIT license. Pinned by sha256 in `embedder/config.py` and the `Dockerfile` (the build and the start-up both check it). Changing the file changes the model name (`multilingual-e5-small-int8@<12 of the sha>`), so the backend re-embeds.
- `POST /embed {"kind":"query"|"passage","texts":[≤16]}` → `{"model","dims":384,"embeddings"}`; 400 bad input, 413 body over 256 KiB, 503 while the model loads. The service adds the `query: ` / `passage: ` prefix. `GET /healthz`, `GET /readyz`.
- Mean pooling over the attention mask, L2 norm, truncated at 512 tokens, one text per ONNX run (a padded batch moved components by up to 0.0146, measured).
- No authentication: the ingress `CiliumNetworkPolicy` is the boundary. The log never carries text.

Tests: `uv run --frozen pytest -q`. The `model` tests need the files in `EMBED_MODEL_DIR` (skipped without them; `EMBED_REQUIRE_MODEL=1` makes that a failure, for CI).
