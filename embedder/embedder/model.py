import hashlib
import os
import threading

import numpy as np

from . import config


class ModelFileError(Exception):
    pass


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def cls_pool(hidden: np.ndarray) -> np.ndarray:
    """bge-m3 dense embedding takes the first token ([CLS] / <s>) of the last hidden state."""
    return hidden[:, 0]


def mean_pool(hidden: np.ndarray, mask: np.ndarray) -> np.ndarray:
    """Mean pooling over non-masked tokens (used by e5-family models, not bge-m3)."""
    m = mask[..., None].astype(hidden.dtype)
    return (hidden * m).sum(axis=1) / np.maximum(m.sum(axis=1), 1e-9)


def pool(hidden: np.ndarray, mask: np.ndarray, mode: str) -> np.ndarray:
    if mode == "cls":
        return cls_pool(hidden)
    if mode == "mean":
        return mean_pool(hidden, mask)
    raise ValueError(f"unsupported pooling mode: {mode!r}")


def l2(v: np.ndarray) -> np.ndarray:
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-12)


class Encoder:
    def __init__(
        self,
        model_dir: str,
        model_sha256: str,
        tokenizer_sha256: str,
        threads: int,
        *,
        model_name: str = config.MODEL_NAME,
        dims: int = config.DIMS,
        max_tokens: int = config.MAX_TOKENS,
        pooling_mode: str = config.POOLING,
    ):
        import onnxruntime as ort
        from tokenizers import Tokenizer

        if pooling_mode not in ("cls", "mean"):
            raise ValueError(f"unsupported pooling mode: {pooling_mode!r}")

        onnx_path = os.path.join(model_dir, "onnx", "model_quantized.onnx")
        tok_path = os.path.join(model_dir, "tokenizer.json")
        if sha256_file(onnx_path) != model_sha256:
            raise ModelFileError("the model file does not match the pinned sha256")
        if sha256_file(tok_path) != tokenizer_sha256:
            raise ModelFileError("the tokenizer file does not match the pinned sha256")

        self.dims = dims
        self.pooling_mode = pooling_mode
        # A new file or profile means a new name, so the backend re-embeds what the old one wrote.
        self.name = f"{model_name}@{model_sha256[:12]}"
        options = ort.SessionOptions()
        options.intra_op_num_threads = threads
        options.inter_op_num_threads = 1
        self.session = ort.InferenceSession(onnx_path, options, providers=["CPUExecutionProvider"])
        out_shape = self.session.get_outputs()[0].shape
        if out_shape and isinstance(out_shape[-1], int) and out_shape[-1] != dims:
            raise ModelFileError(f"model output dims {out_shape[-1]} != expected {dims}")
        self.inputs = {i.name for i in self.session.get_inputs()}
        self.tokenizer = Tokenizer.from_file(tok_path)
        self.tokenizer.enable_truncation(max_length=max_tokens)
        self._lock = threading.Lock()

    def _run(self, encodings) -> np.ndarray:
        ids = np.array([e.ids for e in encodings], np.int64)
        mask = np.array([e.attention_mask for e in encodings], np.int64)
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in self.inputs:
            feed["token_type_ids"] = np.zeros_like(ids)
        hidden = self.session.run(None, feed)[0]
        return l2(pool(hidden, mask, self.pooling_mode))

    def encode(self, texts: list[str], batched: bool = False) -> list[list[float]]:
        """One text per run by default. Measured against Xenova/bge-m3 int8: a padded batch
        moves a vector component by up to 0.024588 (limit 1e-3), so each text runs alone.
        Serialized with a lock to keep ONNX arena memory bounded on gstd."""
        with self._lock:
            # Padding is enabled only for the batched path; truncation stays on in both.
            if batched:
                self.tokenizer.enable_padding()
            else:
                self.tokenizer.no_padding()
            encodings = self.tokenizer.encode_batch(texts)
            if batched:
                return [[float(x) for x in row] for row in self._run(encodings)]
            out = []
            for e in encodings:
                out.append([float(x) for x in self._run([e])[0]])
            return out
