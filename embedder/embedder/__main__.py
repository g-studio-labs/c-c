import logging
import sys
import threading

from . import config
from .model import Encoder, ModelFileError
from .server import State, make_server


def main() -> int:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(message)s")
    state = State()
    server = make_server(state, config.port())
    failed = []

    def load():
        try:
            state.encoder = Encoder(config.model_dir(), config.model_sha256(), config.tokenizer_sha256(), config.threads())
            logging.getLogger("embedder").info("model ready: %s", state.encoder.name)
        except (ModelFileError, OSError) as e:
            logging.getLogger("embedder").error("cannot start: %s", e)
            failed.append(e)
            server.shutdown()

    threading.Thread(target=load, daemon=True).start()
    server.serve_forever()
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
