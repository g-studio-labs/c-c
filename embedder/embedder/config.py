import os

MODEL_SHA256 = "0826f8c1ab9edf1801db86c61919d4d108e8bfc0b809ec823ad366882ff0b77d"
TOKENIZER_SHA256 = "6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790"

MODEL_NAME = "bge-m3-int8"
DIMS = 1024
POOLING = "cls"
MAX_TOKENS = 512
MAX_TEXTS = 16
MAX_BODY_BYTES = 256 * 1024
PREFIXES = {"query": "", "passage": ""}


def model_dir() -> str:
    return os.environ.get("EMBED_MODEL_DIR", "/models/bge-m3")


def model_name() -> str:
    return os.environ.get("EMBED_MODEL_NAME", MODEL_NAME)


def model_sha256() -> str:
    return os.environ.get("EMBED_MODEL_SHA256", MODEL_SHA256)


def tokenizer_sha256() -> str:
    return os.environ.get("EMBED_TOKENIZER_SHA256", TOKENIZER_SHA256)


def dims() -> int:
    return int(os.environ.get("EMBED_DIMS", str(DIMS)))


def pooling() -> str:
    return os.environ.get("EMBED_POOLING", POOLING).strip().lower()


def max_tokens() -> int:
    return int(os.environ.get("EMBED_MAX_TOKENS", str(MAX_TOKENS)))


def prefixes() -> dict[str, str]:
    return {
        "query": os.environ.get("EMBED_QUERY_PREFIX", PREFIXES["query"]),
        "passage": os.environ.get("EMBED_PASSAGE_PREFIX", PREFIXES["passage"]),
    }


def threads() -> int:
    return int(os.environ.get("EMBED_THREADS", "2"))


def port() -> int:
    return int(os.environ.get("PORT", "8080"))
