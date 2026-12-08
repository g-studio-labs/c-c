import hashlib
import os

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


def mean_pool(hidden: np.ndarray, mask: np.ndarray) -> np.ndarray:
    """e5 averages the tokens that attention lets through; CLS pooling is bge's recipe, not this model's."""
    m = mask[..., None].astype(hidden.dtype)
    return (hidden * m).sum(axis=1) / np.maximum(m.sum(axis=1), 1e-9)


def l2(v: np.ndarray) -> np.ndarray:
    return v / np.linalg.norm(v, axis=-1, keepdims=True)


class Encoder:
    dims = config.DIMS

    def __init__(self, model_dir: str, model_sha256: str, tokenizer_sha256: str, threads: int):
        import onnxruntime as ort
        from tokenizers import Tokenizer

        onnx_path = os.path.join(model_dir, "onnx", "model_quantized.onnx")
        tok_path = os.path.join(model_dir, "tokenizer.json")
        if sha256_file(onnx_path) != model_sha256:
            raise ModelFileError("the model file does not match the pinned sha256")
        if sha256_file(tok_path) != tokenizer_sha256:
            raise ModelFileError("the tokenizer file does not match the pinned sha256")
        # A new file means a new name, so the backend re-embeds what the old one wrote.
        self.name = f"multilingual-e5-small-int8@{model_sha256[:12]}"
        options = ort.SessionOptions()
        options.intra_op_num_threads = threads
        options.inter_op_num_threads = 1
        self.session = ort.InferenceSession(onnx_path, options, providers=["CPUExecutionProvider"])
        self.inputs = {i.name for i in self.session.get_inputs()}
        self.tokenizer = Tokenizer.from_file(tok_path)
        self.tokenizer.enable_truncation(max_length=config.MAX_TOKENS)

    def _run(self, encodings) -> np.ndarray:
        ids = np.array([e.ids for e in encodings], np.int64)
        mask = np.array([e.attention_mask for e in encodings], np.int64)
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in self.inputs:
            feed["token_type_ids"] = np.zeros_like(ids)
        hidden = self.session.run(None, feed)[0]
        return l2(mean_pool(hidden, mask))

    def encode(self, texts: list[str], batched: bool = False) -> list[list[float]]:
        """One text per run by default. Measured 08-12 against the pinned model: a padded batch moves a vector
        component by up to 0.0146 (limit was 1e-3), so each text runs alone. Re-measure with
        `pytest -s -k batch_against` if the model file changes."""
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
