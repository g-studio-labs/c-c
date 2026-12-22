"""Makes the async engine code of the generated `cac_mobile.swift` compile.

Dos cosas que UniFFI 0.29 no hace al escribir un motor asíncrono de la
plataforma: calificar el `Task` de Swift, que el `Task` del core tapa, y decir
que sus clausuras pasan al hilo del `Task`, que Swift 6 exige. Cada una las usa
un solo `Task` y Rust las admite desde cualquier hilo. Falla si la forma cambia.
"""

import re
import sys

SHARED = ("makeCall", "handleSuccess", "handleError")
# La última línea de parámetros de cada función, y lo que su `Task` captura.
FUNCTIONS = (
    ("    handleError: @escaping (Int8, RustBuffer) -> ()\n", SHARED),
    ("    lowerError: @escaping (E) -> RustBuffer\n", (*SHARED, "lowerError")),
)
EXTENSION = "extension Task: UniffiForeignFutureTask {}"


def replace_once(text, before, after):
    assert text.count(before) == 1, f"UniFFI writes «{before.strip()}» differently now"
    return text.replace(before, after)


path = sys.argv[1]
text = open(path, encoding="utf-8").read()
for last_parameter, captured in FUNCTIONS:
    head = last_parameter + ") -> UniffiForeignFuture {\n"
    lines = "".join(f"    nonisolated(unsafe) let {name} = {name}\n" for name in captured)
    text = replace_once(text, head + "    let task = Task {", head + lines + "    let task = _Concurrency.Task {")
text = replace_once(text, EXTENSION, EXTENSION.replace("Task:", "_Concurrency.Task:"))

code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
assert not re.search(r"(?<![.\w])Task\b", code), "there is a use of Swift's Task this patch does not know"
open(path, "w", encoding="utf-8").write(text)
