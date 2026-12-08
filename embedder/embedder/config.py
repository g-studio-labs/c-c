import os

MODEL_SHA256 = "f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193"
TOKENIZER_SHA256 = "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39"

DIMS = 384
MAX_TOKENS = 512
MAX_TEXTS = 16
MAX_BODY_BYTES = 256 * 1024
PREFIXES = {"query": "query: ", "passage": "passage: "}


def model_dir() -> str:
    return os.environ.get("EMBED_MODEL_DIR", "/models/e5-small")


def model_sha256() -> str:
    return os.environ.get("EMBED_MODEL_SHA256", MODEL_SHA256)


def tokenizer_sha256() -> str:
    return os.environ.get("EMBED_TOKENIZER_SHA256", TOKENIZER_SHA256)


def threads() -> int:
    return int(os.environ.get("EMBED_THREADS", "2"))


def port() -> int:
    return int(os.environ.get("PORT", "8080"))
