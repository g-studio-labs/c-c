"""Names Swift's `Task` with its module in the generated `cac_mobile.swift`.

El core exporta un tipo `Task` propio (la tarea), que tapa al de Swift en el
código que UniFFI 0.29 escribe para un motor asíncrono de la plataforma, y
no lo califica. Falla si esa forma cambia.
"""

import re
import sys

path = sys.argv[1]
text = open(path, encoding="utf-8").read()
for before, times in (("let task = Task {", 2), ("extension Task: UniffiForeignFutureTask {}", 1)):
    assert text.count(before) == times, f"UniFFI writes «{before}» differently now"
    text = text.replace(before, before.replace("Task", "_Concurrency.Task", 1))

code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//"))
assert not re.search(r"(?<![.\w])Task\b", code), "there is a use of Swift's Task this patch does not know"
open(path, "w", encoding="utf-8").write(text)
