import logging

from embedder import config


def test_bge_m3_uses_empty_prefixes_by_default(service, fake):
    service.call("POST", "/embed", {"kind": "query", "texts": ["hola"]})
    service.call("POST", "/embed", {"kind": "passage", "texts": ["hola"]})
    assert config.PREFIXES == {"query": "", "passage": ""}
    assert fake.seen == ["hola", "hola"]


def test_prefix_env_overrides_are_applied_when_set(service, fake, monkeypatch):
    monkeypatch.setenv("EMBED_QUERY_PREFIX", "q: ")
    monkeypatch.setenv("EMBED_PASSAGE_PREFIX", "p: ")
    service.call("POST", "/embed", {"kind": "query", "texts": ["hola"]})
    service.call("POST", "/embed", {"kind": "passage", "texts": ["hola"]})
    assert fake.seen == ["q: hola", "p: hola"]


def test_the_answer_carries_model_dims_and_one_vector_per_text(service):
    status, body = service.call("POST", "/embed", {"kind": "query", "texts": ["a", "b", "c"]})
    assert status == 200
    assert body["model"] == "fake@000000000000"
    assert body["dims"] == 1024
    assert len(body["embeddings"]) == 3 and all(len(v) == 1024 for v in body["embeddings"])


def test_sixteen_texts_pass_and_seventeen_do_not(service):
    assert service.call("POST", "/embed", {"kind": "query", "texts": ["x"] * 16})[0] == 200
    assert service.call("POST", "/embed", {"kind": "query", "texts": ["x"] * 17})[0] == 400


def test_a_body_over_256_kib_is_413_and_the_encoder_is_not_called(service, fake):
    big = {"kind": "passage", "texts": ["x" * (config.MAX_BODY_BYTES + 1)]}
    assert service.call("POST", "/embed", big)[0] == 413
    assert fake.seen == []


def test_a_body_of_exactly_256_kib_is_not_too_large(service):
    pad = config.MAX_BODY_BYTES - len('{"kind":"query","texts":[""]}')
    body = ('{"kind":"query","texts":["' + "x" * pad + '"]}').encode()
    assert len(body) <= config.MAX_BODY_BYTES
    assert service.call("POST", "/embed", raw=body)[0] == 200


def test_bad_input_is_400(service):
    for body in (
        {"kind": "other", "texts": ["a"]},
        {"texts": ["a"]},
        {"kind": "query"},
        {"kind": "query", "texts": []},
        {"kind": "query", "texts": "a"},
        {"kind": "query", "texts": [1]},
        [1, 2],
    ):
        assert service.call("POST", "/embed", body)[0] == 400, body
    assert service.call("POST", "/embed", raw=b"{not json")[0] == 400


def test_the_log_has_the_counts_and_never_the_text(service, caplog):
    secret = "contenido-privado-de-una-pagina"
    with caplog.at_level(logging.INFO, logger="embedder"):
        service.call("POST", "/embed", {"kind": "passage", "texts": [secret, secret]})
        service.call("POST", "/embed", {"kind": "passage", "texts": [secret] * 17})
    text = caplog.text
    assert "texts=2" in text and "/embed" in text
    assert secret not in text


def test_health_and_readiness(service, loading_service):
    status, body = service.call("GET", "/healthz")
    assert (status, body["dims"], body["model"]) == (200, 1024, "fake@000000000000")
    assert service.call("GET", "/readyz")[0] == 200
    assert loading_service.call("GET", "/healthz")[0] == 200
    assert loading_service.call("GET", "/readyz")[0] == 503
    assert loading_service.call("POST", "/embed", {"kind": "query", "texts": ["a"]})[0] == 503
