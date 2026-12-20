# Embeddings service. CPU only; the model is baked in, pinned by sha256, and checked again at start-up.
# Offline build with a local copy of the model (onnx/model_quantized.onnx and tokenizer.json):
#   docker build --build-context model=/path/to/bge-m3 -t embedder embedder
FROM python:3.12-slim AS model
ARG MODEL_SHA256=0826f8c1ab9edf1801db86c61919d4d108e8bfc0b809ec823ad366882ff0b77d
ARG TOKENIZER_SHA256=6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790
ARG MODEL_URL=https://huggingface.co/Xenova/bge-m3/resolve/main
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
ARG MODEL_SHA256=0826f8c1ab9edf1801db86c61919d4d108e8bfc0b809ec823ad366882ff0b77d
ARG TOKENIZER_SHA256=6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790
ENV PYTHONUNBUFFERED=1 PYTHONDONTWRITEBYTECODE=1 HF_HUB_OFFLINE=1 \
    EMBED_MODEL_DIR=/models/bge-m3 \
    EMBED_MODEL_NAME=bge-m3-int8 \
    EMBED_DIMS=1024 \
    EMBED_POOLING=cls \
    EMBED_MAX_TOKENS=512 \
    EMBED_MODEL_SHA256=$MODEL_SHA256 \
    EMBED_TOKENIZER_SHA256=$TOKENIZER_SHA256 \
    PATH=/app/.venv/bin:$PATH
WORKDIR /app
COPY --from=deps /app/.venv /app/.venv
COPY embedder ./embedder
COPY --from=model /model /models/bge-m3
RUN useradd --system --uid 10001 embed
USER 10001
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s CMD ["python", "-c", "import urllib.request,sys; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:8080/readyz', timeout=4).status == 200 else 1)"]
CMD ["python", "-m", "embedder"]
