# Embeddings service. CPU only; the model is baked in, pinned by sha256, and checked again at start-up.
# Offline build with a local copy of the model (onnx/model_quantized.onnx and tokenizer.json):
#   docker build --build-context model=/path/to/e5-small -t embedder embedder
FROM python:3.12-slim AS model
ARG MODEL_SHA256=f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193
ARG TOKENIZER_SHA256=0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39
ARG MODEL_URL=https://huggingface.co/Xenova/multilingual-e5-small/resolve/main
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates && rm -rf /var/lib/apt/lists/*
RUN mkdir -p /model/onnx \
 && curl -fL --retry 5 -o /model/onnx/model_quantized.onnx "$MODEL_URL/onnx/model_quantized.onnx" \
 && curl -fL --retry 5 -o /model/tokenizer.json "$MODEL_URL/tokenizer.json" \
 && echo "$MODEL_SHA256  /model/onnx/model_quantized.onnx" | sha256sum -c - \
 && echo "$TOKENIZER_SHA256  /model/tokenizer.json" | sha256sum -c -

FROM python:3.12-slim AS deps
COPY --from=ghcr.io/astral-sh/uv:latest /uv /usr/local/bin/uv
WORKDIR /app
COPY pyproject.toml uv.lock ./
RUN uv sync --frozen --no-dev --no-install-project --no-cache

FROM python:3.12-slim
ARG MODEL_SHA256=f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193
ARG TOKENIZER_SHA256=0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39
ENV PYTHONUNBUFFERED=1 PYTHONDONTWRITEBYTECODE=1 HF_HUB_OFFLINE=1 \
    EMBED_MODEL_DIR=/models/e5-small \
    EMBED_MODEL_SHA256=$MODEL_SHA256 \
    EMBED_TOKENIZER_SHA256=$TOKENIZER_SHA256 \
    PATH=/app/.venv/bin:$PATH
WORKDIR /app
COPY --from=deps /app/.venv /app/.venv
COPY embedder ./embedder
COPY --from=model /model /models/e5-small
RUN useradd --system --uid 10001 embed
USER 10001
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s CMD ["python", "-c", "import urllib.request,sys; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:8080/readyz', timeout=4).status == 200 else 1)"]
CMD ["python", "-m", "embedder"]
