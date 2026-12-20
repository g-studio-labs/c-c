import json
import os
import threading
import urllib.error
import urllib.request

import pytest

from embedder import config
from embedder.server import State, make_server


class FakeEncoder:
    name = "fake@000000000000"
    dims = config.DIMS

    def __init__(self):
        self.seen = []

    def encode(self, texts, batched=False):
        self.seen.extend(texts)
        return [[1.0] + [0.0] * (self.dims - 1) for _ in texts]


class Service:
    def __init__(self, state):
        self.state = state
        self.server = make_server(state, 0)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def call(self, method, path, body=None, raw=None):
        data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
        req = urllib.request.Request(self.url + path, data=data, method=method)
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                return r.status, json.loads(r.read())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read())

    def stop(self):
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def fake():
    return FakeEncoder()


@pytest.fixture
def service(fake):
    s = Service(State(fake))
    yield s
    s.stop()


@pytest.fixture
def loading_service():
    s = Service(State(None))
    yield s
    s.stop()


@pytest.fixture(scope="session")
def model_path():
    path = config.model_dir()
    if not os.path.exists(os.path.join(path, "onnx", "model_quantized.onnx")):
        if os.environ.get("EMBED_REQUIRE_MODEL") == "1":
            pytest.fail(f"EMBED_REQUIRE_MODEL=1 but no model in {path}")
        pytest.skip(f"no model in {path}")
    return path


@pytest.fixture(scope="session")
def encoder(model_path):
    from embedder.model import Encoder

    return Encoder(
        model_path,
        config.model_sha256(),
        config.tokenizer_sha256(),
        threads=2,
        model_name=config.model_name(),
        dims=config.dims(),
        max_tokens=config.max_tokens(),
        pooling_mode=config.pooling(),
    )
