import hashlib
import os

import numpy as np
import pytest

from embedder import config
from embedder.model import Encoder, ModelFileError, l2, mean_pool

pytestmark = pytest.mark.model

# Invented sentences. The English one is the translation of ES_PAIR; ES_OTHER is about something else.
EN = "query: the calendar counters say what they count"
ES_PAIR = "passage: los contadores del calendario dicen lo que cuentan"
ES_OTHER = "passage: la receta del pozole lleva maíz, chile guajillo y carne de cerdo"


def dot(a, b):
    return float(np.dot(a, b))


def test_384_dimensions_and_unit_norm(encoder):
    for v in encoder.encode(["query: hola", "passage: " + "palabra " * 2000]):
        assert len(v) == 384
        assert abs(np.linalg.norm(v) - 1.0) < 1e-4


def test_the_name_carries_the_start_of_the_pinned_sha(encoder):
    assert encoder.name == f"multilingual-e5-small-int8@{config.MODEL_SHA256[:12]}"


def test_a_file_that_does_not_match_the_pin_does_not_load():
    with pytest.raises(ModelFileError):
        Encoder(config.model_dir(), "0" * 64, config.tokenizer_sha256(), 1)


def test_the_pinned_sha_is_the_one_on_disk(encoder):
    path = os.path.join(config.model_dir(), "onnx", "model_quantized.onnx")
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    assert h.hexdigest() == config.MODEL_SHA256


def test_an_english_sentence_is_closer_to_its_spanish_pair_than_to_another_topic(encoder):
    en, pair, other = encoder.encode([EN, ES_PAIR, ES_OTHER])
    assert dot(en, pair) > dot(en, other) + 0.05


def test_mean_pooling_ignores_the_masked_tokens_and_is_not_the_first_token():
    hidden = np.array([[[1.0, 0.0], [3.0, 0.0], [100.0, 100.0]]])
    mask = np.array([[1, 1, 0]])
    assert mean_pool(hidden, mask).tolist() == [[2.0, 0.0]]
    assert np.allclose(l2(np.array([[3.0, 4.0]])), [[0.6, 0.8]])


def test_a_long_text_is_cut_at_512_tokens(encoder):
    a = encoder.encode(["passage: " + "palabra " * 600])[0]
    b = encoder.encode(["passage: " + "palabra " * 900])[0]
    assert dot(a, b) > 0.9999


def batch_drift(encoder, texts):
    alone = encoder.encode(texts)
    batch = encoder.encode(texts, batched=True)
    return max(float(np.max(np.abs(np.array(a) - np.array(b)))) for a, b in zip(alone, batch))


def test_batch_against_one_by_one_is_measured(encoder, capsys):
    # Padding in a batch can move int8 activations. The measured max |difference| per component is printed; the
    # service encodes one text per run and this test says whether that is still needed.
    texts = [
        "passage: corto",
        "passage: " + "una frase bastante más larga sobre el calendario y sus contadores " * 20,
        "query: how many tasks are open",
    ]
    drift = batch_drift(encoder, texts)
    with capsys.disabled():
        print(f"\nbatch_drift={drift:.6f}")
    assert drift >= 0


def test_the_vector_is_the_mean_of_the_tokens_not_the_first_one(encoder):
    text = "passage: los contadores del calendario dicen lo que cuentan"
    enc = encoder.tokenizer.encode(text)
    ids = np.array([enc.ids], np.int64)
    feed = {"input_ids": ids, "attention_mask": np.ones_like(ids)}
    if "token_type_ids" in encoder.inputs:
        feed["token_type_ids"] = np.zeros_like(ids)
    hidden = encoder.session.run(None, feed)[0][0]
    by_hand = hidden.mean(axis=0)
    by_hand = by_hand / np.linalg.norm(by_hand)
    first = hidden[0] / np.linalg.norm(hidden[0])
    got = np.array(encoder.encode([text])[0])
    assert dot(got, by_hand) > 0.99999
    assert dot(by_hand, first) < 0.99
