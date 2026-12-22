#!/usr/bin/env python3
"""mobile/scripts/fake_server.py, for a Mac. Same arguments, same rules.

    python3 -I ios/scripts/fake_server.py [port]

The core opens a dozen connections at once, and with Python's queue of five
macOS refuses the rest (Linux makes them wait): lists fail at random.
"""

import runpy
from http.server import ThreadingHTTPServer
from pathlib import Path

ThreadingHTTPServer.request_queue_size = 128
runpy.run_path(str(Path(__file__).resolve().parents[2] / "mobile/scripts/fake_server.py"), run_name="__main__")
