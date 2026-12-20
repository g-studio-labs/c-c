import json
import logging
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from . import config

log = logging.getLogger("embedder")


class State:
    """What the handlers read: the encoder, once the model is loaded and checked."""

    def __init__(self, encoder=None):
        self.encoder = encoder


def make_handler(state: State):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        def _send(self, status: int, body: dict):
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def _done(self, status: int, texts: int, started: float):
            # Never the text itself: it is page content.
            log.info("%s %s status=%d texts=%d ms=%d", self.command, self.path, status, texts, (time.monotonic() - started) * 1000)

        def do_GET(self):
            started = time.monotonic()
            enc = state.encoder
            dims = enc.dims if enc else config.dims()
            if self.path == "/healthz":
                status, body = 200, {"ok": True, "model": enc.name if enc else None, "dims": dims}
            elif self.path == "/readyz":
                status, body = (200, {"ok": True}) if enc else (503, {"ok": False})
            else:
                status, body = 404, {"error": "not found"}
            self._send(status, body)
            self._done(status, 0, started)

        def do_POST(self):
            started = time.monotonic()
            status, body, n = self._embed()
            self._send(status, body)
            self._done(status, n, started)

        def _embed(self):
            if self.path != "/embed":
                return 404, {"error": "not found"}, 0
            try:
                length = int(self.headers.get("Content-Length", ""))
            except ValueError:
                return 400, {"error": "Content-Length required"}, 0
            if length > config.MAX_BODY_BYTES:
                # The body is not read, so the connection cannot be reused.
                self.close_connection = True
                return 413, {"error": "body too large"}, 0
            try:
                req = json.loads(self.rfile.read(length))
            except ValueError:
                return 400, {"error": "invalid JSON"}, 0
            kind = req.get("kind") if isinstance(req, dict) else None
            texts = req.get("texts") if isinstance(req, dict) else None
            prefixes = config.prefixes()
            if kind not in prefixes:
                return 400, {"error": "kind must be query or passage"}, 0
            if not isinstance(texts, list) or not texts or not all(isinstance(t, str) for t in texts):
                return 400, {"error": "texts must be a non-empty list of strings"}, 0
            if len(texts) > config.MAX_TEXTS:
                return 400, {"error": f"at most {config.MAX_TEXTS} texts"}, len(texts)
            enc = state.encoder
            if enc is None:
                return 503, {"error": "model loading"}, len(texts)
            prefix = prefixes[kind]
            vecs = enc.encode([prefix + t for t in texts])
            return 200, {"model": enc.name, "dims": enc.dims, "embeddings": vecs}, len(texts)

    return Handler


def make_server(state: State, port: int) -> ThreadingHTTPServer:
    return ThreadingHTTPServer(("0.0.0.0", port), make_handler(state))
