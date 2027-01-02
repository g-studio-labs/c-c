#!/usr/bin/env python3
"""Lo que comparten los hooks de cac (`cac-session`, `cac-handoff`,
`cac-prompt` y `cac-edit`).

Un hook corre con el usuario, en cada sesión, sin que el agente tenga que
acordarse: es la diferencia entre una nota y un guardián. Viven en el repo
(decidido con jose el 22-oct-2026) y tienen que funcionar aunque Claude Code
se abra desde una subcarpeta: la raíz la da git, no el cwd. Por eso el mismo
`settings.json` está en la raíz, en `app/` y en `backend/`: Claude Code sólo
lee el de la carpeta donde se abre.

Nunca imprimen el token ni rompen la sesión: ante cualquier fallo devuelven 0.
Callan todos menos `cac-session`, que dice en una línea por qué no hay contexto
(command-and-control-760).

Un repo de un cliente no puede atarse en cac (la App no está en su
organización) y la carpeta desde la que se trabaja puede no ser un repo: para
eso está la **liga local** (`links.json`, en la configuración de la persona y
nunca dentro de un repo), que escribe la herramienta `link_space` del MCP. Un
repo atado en cac sigue mandando. Las reglas de qué liga gana son las mismas
que en `mcp/src/links.rs`, con los casos de `link_cases.json`.

Desde el 5-nov-2026 también se instalan **globales** con `install_hooks` del
MCP (command-and-control-317): copiados en `$CLAUDE_CONFIG_DIR/hooks/cac/` y
enlazados en el `settings.json` de la persona, para que corran en todos sus
repos. En un repo que trae los suyos (éste), la copia global calla
(`shadowed`): si no, cada hook correría dos veces.

La versión de abajo se sube a mano al cambiar cualquier hook: es lo que hace
que el MCP ofrezca actualizar la copia global.
"""
# cac-hooks v10
import hashlib
import json
import os
import re
import subprocess
import sys
import time
import unicodedata
import urllib.error
import urllib.request

TIMEOUT = 5
# Cada cuánto se vuelven a pedir los incidentes (cac-prompt, cac-edit).
VOCAB_TTL = 15 * 60


def git_answer(cwd, *args):
    """Lo que contesta git, o `None` si no contestó: no está, tardó o falló."""
    try:
        out = subprocess.run(["git", "-C", cwd, *args], capture_output=True, text=True, timeout=TIMEOUT)
    except (OSError, subprocess.SubprocessError):
        return None
    return out.stdout.strip() if out.returncode == 0 else None


def git(cwd, *args):
    return git_answer(cwd, *args) or ""


def github_repo(url):
    """`owner/name` de un remote de GitHub, en cualquiera de sus formas."""
    m = re.search(r"github\.com[:/]([^/\s]+)/([^/\s]+?)(?:\.git)?/?$", url.strip())
    return f"{m.group(1)}/{m.group(2)}" if m else ""


def cac_config():
    """`CAC_URL` y `CAC_TOKEN` del MCP de cac, de la cuenta en uso: el
    `.claude.json` de `CLAUDE_CONFIG_DIR` si está, y si no el de casa."""
    dirs = [os.environ.get("CLAUDE_CONFIG_DIR", ""), os.path.expanduser("~")]
    for d in dirs:
        if not d:
            continue
        path = os.path.join(d, ".claude.json")
        try:
            with open(path, encoding="utf-8") as f:
                env = (json.load(f).get("mcpServers") or {}).get("cac", {}).get("env") or {}
        except (OSError, ValueError):
            continue
        if env.get("CAC_URL") and env.get("CAC_TOKEN"):
            return env["CAC_URL"].rstrip("/"), env["CAC_TOKEN"]
    return None


def fetch(cfg, path, timeout=None):
    """GET a cac: (estado HTTP, data, código de error). El estado es 0 si no
    contesta."""
    url, token = cfg
    req = urllib.request.Request(url + path, headers={"Authorization": "Bearer " + token})
    try:
        with urllib.request.urlopen(req, timeout=timeout or TIMEOUT) as r:
            return 200, json.load(r).get("data"), ""
    except urllib.error.HTTPError as e:
        try:
            code = str(json.load(e).get("error") or "")
        except (ValueError, OSError, AttributeError):
            code = ""
        return e.code, None, code
    except (urllib.error.URLError, ValueError, OSError):
        return 0, None, ""


def api(cfg, path, timeout=None):
    """GET a cac; `None` si no contesta o no es un 200."""
    return fetch(cfg, path, timeout)[1]


# Lo que se espera a cac al contar: menos que una lectura, porque nadie espera
# la respuesta y el hook no puede hacer esperar al prompt.
SHOWN_TIMEOUT = 2


def report_shown(cfg, hook, targets):
    """Le dice a cac qué puso delante del agente este hook (ids de incidentes,
    refs de tareas), para cruzarlo con lo que el agente abre después y saber
    si el hook ayuda o es ruido (`agent_usage`, command-and-control-347).
    Cualquier token puede: sólo habla de su propio uso. Si falla, nada."""
    targets = [t for t in targets if t][:20]
    if not targets:
        return
    url, token = cfg
    body = json.dumps({"hook": hook, "targets": targets}).encode()
    req = urllib.request.Request(url + "/api/v1/agents/shown", data=body, method="POST", headers={
        "Authorization": "Bearer " + token, "Content-Type": "application/json"})
    try:
        urllib.request.urlopen(req, timeout=SHOWN_TIMEOUT).close()
    except (urllib.error.URLError, ValueError, OSError):
        pass


def repo_of(cwd):
    """(raíz del repo, `owner/name`), o vacíos si no es un repo de GitHub."""
    root = git(cwd, "rev-parse", "--show-toplevel")
    if not root:
        return "", ""
    return root, github_repo(git(root, "remote", "get-url", "origin"))


# ── La liga local de una carpeta o un repo con un espacio ──

def links_path():
    env = os.environ.get("CAC_LINKS_FILE")
    if env:
        return env
    home = os.path.expanduser("~")
    if os.name == "nt":
        base = os.environ.get("APPDATA") or os.path.join(home, "AppData", "Roaming")
    else:
        base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(home, ".config")
    return os.path.join(base, "cac", "links.json")


def _usable(link):
    """Sólo textos, y sin nulos: un fichero editado a mano no tumba un hook."""
    fields = [link.get(name) for name in ("folder", "repo", "spaceId", "spaceName")]
    return bool(link.get("spaceId")) and all(f is None or (isinstance(f, str) and "\0" not in f) for f in fields)


def load_links():
    """(las ligas, por qué no se pudieron leer). Sin fichero no hay ligas."""
    path = links_path()
    try:
        with open(path, encoding="utf-8") as f:
            found = json.load(f)["links"]
        return [link for link in found if isinstance(link, dict) and _usable(link)], ""
    except FileNotFoundError:
        return [], ""
    except (OSError, ValueError, KeyError, TypeError):
        return [], f"no se entiende {path}"


def _norm(path):
    path = str(path or "").replace("\\", "/")
    if path.startswith("//?/"):
        path = path[4:]
    path = path.rstrip("/")
    return path.lower() if os.name == "nt" else path


def _inside(path, folder):
    return path == folder or path.startswith(folder + "/")


def _links_at(links, at):
    """(las ligas propias del sitio, la de una carpeta por encima)."""
    here, root, main = _norm(at.get("dir")), _norm(at.get("root")), _norm(at.get("main"))
    mirrored = main + here[len(root):] if root and main and main != root and _inside(here, root) else ""
    folders = sorted(
        ((_norm(link["folder"]), link) for link in links if link.get("folder")),
        key=lambda f: len(f[0]), reverse=True,
    )

    def deepest(path, wanted):
        return next((link for folder, link in folders if path and _inside(path, folder) and wanted(folder)), None)

    repo = (at.get("repo") or "").lower()
    by_repo = next((link for link in links if repo and str(link.get("repo") or "").lower() == repo), None)
    if not root:
        return deepest(here, lambda _: True) or by_repo, None
    own = deepest(here, lambda f: _inside(f, root)) or deepest(mirrored, lambda f: _inside(f, main)) or by_repo
    return own, deepest(here, lambda _: True) or deepest(mirrored, lambda _: True)


def pick_link(links, at):
    """La liga que vale en `at` (`dir`, `root`, `main`, `repo`, `remote`), la
    más específica: la de una carpeta dentro del checkout, o dentro del checkout
    principal si `dir` está en un worktree; si no, la del repo; y si no, la de
    una carpeta por encima, que un checkout con remoto propio no toma: puede ser
    de otro cliente."""
    own, over = _links_at(links, at)
    return own or (None if at.get("remote") else over)


def above_link(links, at):
    """La liga de arriba que este repo tiene sin confirmar."""
    own, over = _links_at(links, at)
    return over if at.get("remote") and not own else None


def _exists(path):
    """Si está. Lo que no se puede mirar cuenta como que sí."""
    try:
        os.lstat(path)
    except (FileNotFoundError, NotADirectoryError):
        return False
    except OSError:
        return True
    return True


def repo_signal(here):
    """La carpeta más cercana, de `here` hacia arriba, con señales de ser un
    repo (`.git`, `.bare` o un repo desnudo), o vacío si no hay ninguna. Se mira
    en disco: que git calle no quiere decir que no lo haya."""
    folder = here
    while True:
        if (_exists(os.path.join(folder, ".git")) or _exists(os.path.join(folder, ".bare"))
                or all(_exists(os.path.join(folder, part)) for part in ("HEAD", "objects", "refs"))):
            # Dentro de `.git` o de `.bare`, el repo es la carpeta que lo tiene.
            return os.path.dirname(folder) if os.path.basename(folder) in (".git", ".bare") else folder
        parent = os.path.dirname(folder)
        if parent == folder:
            return ""
        folder = parent


def place(cwd, run=None):
    """Dónde se trabaja: la carpeta, la raíz de su checkout, la del checkout
    principal (otra si es un worktree), el repo de GitHub y si tiene remoto.

    Sólo se puede heredar la liga de arriba si no hay señal de repo o git
    contesta con claridad que no tiene remoto. Si hay señal y git no contesta
    (o habla de otro checkout), `unclear`: se trata como uno con remoto."""
    run = run or git_answer
    here = os.path.realpath(cwd or os.getcwd())
    while not os.path.isdir(here) and os.path.dirname(here) != here:
        here = os.path.dirname(here)
    seen = repo_signal(here)
    top = run(here, "rev-parse", "--show-toplevel")
    root = os.path.realpath(top) if top else ""
    remotes = None
    if root and (not seen or root == seen):
        remotes = run(root, "remote")
    if seen and remotes is None:
        return {"dir": here, "root": seen, "main": seen, "repo": "", "remote": True, "unclear": True}
    if not root:
        return {"dir": here, "root": "", "main": "", "repo": "", "remote": False, "unclear": False}
    common = run(here, "rev-parse", "--git-common-dir")
    common = os.path.realpath(os.path.join(here, common)) if common else ""
    main = os.path.dirname(common) if os.path.basename(common) == ".git" else root
    repo = github_repo(run(root, "remote", "get-url", "origin") or "")
    return {"dir": here, "root": root, "main": main, "repo": repo, "remote": bool(remotes), "unclear": False}


def local_link(at):
    """(la liga, la de arriba sin confirmar, por qué no se pudo leer)."""
    links, broken = load_links()
    for link in links:
        if link.get("folder"):
            link["folder"] = os.path.realpath(link["folder"])
    return pick_link(links, at), above_link(links, at), broken


def _why(status):
    if status in (401, 403):
        return f"cac no acepta el token ({status})"
    return "cac no contestó" + (f" ({status})" if status else "")


def context_for(cfg, at, only, get=None):
    """El mapa del espacio de `at`: primero el repo atado en cac, y si no la
    liga local. Devuelve `data` y `link`, o `failure`: por qué no hay nada
    (`unlinked` si sólo es que falta ligar)."""
    get = get or (lambda path: fetch(cfg, path))
    reason = "esta carpeta no está ligada a un espacio de cac"
    if at["repo"]:
        status, data, code = get("/api/v1/context?repo=" + at["repo"].replace("/", "%2F") + "&only=" + only)
        if status == 200 and data:
            return {"data": data, "link": None}
        if code != "context-repo-not-linked":
            return {"failure": _why(status)}
        reason = f"el repo {at['repo']} no está ligado a un espacio en cac ni en esta máquina"
    link, over, broken = local_link(at)
    if over:
        name = over.get("spaceName") or over["spaceId"]
        why = ("aquí hay un repositorio y git no pudo decir cuál es" if at.get("unclear")
               else "este repo tiene su propio remoto")
        reason = (f"la carpeta de arriba ({over['folder']}) está ligada a {name}, y {why}, "
                  f"así que no la toma. Si es del mismo cliente, confírmalo: link_space con folder {at['main']} "
                  f"y spaceId {over['spaceId']}")
    if not link:
        return {"failure": broken or reason, "unlinked": not broken}
    status, data, _ = get(f"/api/v1/context?spaceId={link['spaceId']}&only={only}")
    if status == 200 and data:
        return {"data": data, "link": link}
    if status == 404:
        name = link.get("spaceName") or link["spaceId"]
        return {"failure": f"el espacio ligado ({name}) no existe o tu token no lo ve"}
    return {"failure": _why(status)}


def read_input():
    try:
        return json.load(sys.stdin)
    except ValueError:
        return {}


def shadowed(inp, script=None):
    """Si el repo donde se trabaja trae su propia copia de este hook (como
    cac) y ésta no es esa copia: entonces calla, y habla la del repo."""
    script = os.path.realpath(script or sys.argv[0])
    root = git(inp.get("cwd") or os.getcwd(), "rev-parse", "--show-toplevel")
    if not root:
        return False
    own = os.path.join(root, ".claude", "hooks", os.path.basename(script))
    return os.path.exists(own) and os.path.realpath(own) != script


# ── Cuándo empezó la sesión ──
#
# `cac-session` lo apunta la primera vez que corre en una sesión; `cac-handoff`
# lo usa para saber qué tareas se tocaron en ella.

def _start_path(session):
    safe = re.sub(r"[^A-Za-z0-9_-]", "", session or "")[:80]
    return os.path.join(cache_dir(), f"start-{safe}.json") if safe else ""


def mark_session_start(session, now=None):
    path = _start_path(session)
    if not path or os.path.exists(path):
        return
    try:
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"at": now if now is not None else time.time()}, f)
    except OSError:
        pass


def session_start(session):
    path = _start_path(session)
    try:
        with open(path, encoding="utf-8") as f:
            return float(json.load(f)["at"])
    except (OSError, ValueError, KeyError, TypeError):
        return None


def parse_instant(s):
    """Un instante RFC 3339 de cac (`2026-11-05T21:33:00.123Z`) en segundos."""
    from datetime import datetime
    if not s:
        return None
    try:
        return datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


# ── Los incidentes, cacheados, y lo ya enseñado en cada sesión ──
#
# `cac-prompt` y `cac-edit` comparten la caché y el «ya enseñado»: un
# incidente que salió al nombrar su servidor no vuelve a salir al editar el
# fichero de su prueba, y al revés.

def cache_dir():
    base = os.environ.get("XDG_CACHE_HOME") or os.path.join(os.path.expanduser("~"), ".cache")
    d = os.path.join(base, "cac-hooks")
    os.makedirs(d, exist_ok=True)
    return d


def fold(s):
    """Minúsculas y sin acentos: «Kubernetes» y «kubernetes», «ñ» y «n»."""
    s = unicodedata.normalize("NFKD", s.lower())
    return "".join(c for c in s if not unicodedata.combining(c))


def account(cfg):
    """De quién es lo cacheado: servidor y token, sin guardar el token."""
    return hashlib.sha256("|".join(cfg).encode()).hexdigest()[:16]


def incidents(cfg, org_id):
    """Los incidentes vigentes de la org del repo, cacheados por org. Sin cuerpo.

    Sólo los de **esa** org: hasta el 11-nov-2026 se pedían los de todas las
    del token, y trabajando en cac salían los de otras organizaciones por palabras como «agente» o «sql»
    (incidente 60919704, command-and-control-347). Sin org —un repo que no está atado— no hay
    nada que enseñar."""
    if not org_id:
        return []
    safe = re.sub(r"[^A-Za-z0-9_-]", "", org_id)[:80]
    path = os.path.join(cache_dir(), f"incidents-{account(cfg)}-{safe}.json")
    try:
        with open(path, encoding="utf-8") as f:
            cached = json.load(f)
        if time.time() - cached.get("at", 0) < VOCAB_TTL:
            return cached.get("incidents") or []
    except (OSError, ValueError):
        pass
    data = api(cfg, f"/api/v1/incidents/?orgId={safe}&limit=200")
    if data is None:
        return []
    found = data.get("incidents") or []
    try:
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"at": time.time(), "incidents": found}, f)
    except OSError:
        pass
    return found


# Las tareas en curso del espacio del repo cambian más que los incidentes.
TASKS_TTL = 5 * 60


def repo_context(cfg, cwd):
    """Lo que un hook necesita del espacio donde se trabaja, cacheado: `space`
    (con su `orgId`) y `inProgress` (`ref`, título, handoff y las claves de
    fuera que nombran, p. ej. `ABC-224`). `None` si no hay espacio o cac
    no contesta. La caché va por repo y liga, así que ligar o desligar se nota
    al momento."""
    at = place(cwd)
    link, _, _ = local_link(at)
    if not at["repo"] and not link:
        return None
    key = f"{account(cfg)}|{at['repo']}|{(link or {}).get('spaceId', '')}"
    path = os.path.join(cache_dir(), f"context-{hashlib.sha256(key.encode()).hexdigest()[:32]}.json")
    try:
        with open(path, encoding="utf-8") as f:
            cached = json.load(f)
        if time.time() - cached.get("at", 0) < TASKS_TTL:
            return cached.get("context")
    except (OSError, ValueError):
        pass
    found = context_for(cfg, at, "inProgress")
    data = found.get("data")
    if data is None and not found.get("unlinked"):
        return None
    ctx = None if data is None else {"space": data.get("space") or {}, "inProgress": data.get("inProgress") or []}
    try:
        with open(path, "w", encoding="utf-8") as f:
            json.dump({"at": time.time(), "context": ctx}, f)
    except OSError:
        pass
    return ctx


def in_progress(cfg, cwd):
    """Las tareas en curso del espacio; `None` si no hay espacio o cac no
    contesta (una lista vacía es un espacio sin nada en curso)."""
    ctx = repo_context(cfg, cwd)
    return None if ctx is None else ctx.get("inProgress") or []


def space_org(cfg, cwd):
    """La org del espacio donde se trabaja, o vacío."""
    return ((repo_context(cfg, cwd) or {}).get("space") or {}).get("orgId") or ""


# ── Lo ya enseñado en cada sesión ──

def seen_path(session):
    safe = re.sub(r"[^A-Za-z0-9_-]", "", session or "")[:80] or "sin-sesion"
    return os.path.join(cache_dir(), f"seen-{safe}.json")


def load_seen(session):
    try:
        with open(seen_path(session), encoding="utf-8") as f:
            return set(json.load(f))
    except (OSError, ValueError):
        return set()


def save_seen(session, ids):
    try:
        with open(seen_path(session), "w", encoding="utf-8") as f:
            json.dump(sorted(ids), f)
    except OSError:
        pass
    # Lo de sesiones de hace más de un día ya no sirve a nadie.
    d = cache_dir()
    for name in os.listdir(d):
        p = os.path.join(d, name)
        if name.startswith("seen-") and time.time() - os.path.getmtime(p) > 86400:
            try:
                os.remove(p)
            except OSError:
                pass


# ── El fichero que se edita y las pruebas que guardan cada incidente ──
#
# Un guardián es texto libre, tal como se busca en el repo: `ansible::tests::x`
# (Rust), `app/src/pages/servers/ServerProvision.test.tsx «…»`,
# `ServerConfig.test.tsx («…»)` o `service.TestFoo` (Go). Se casa con el
# fichero sin pedir nada más a cac (command-and-control-296).

GUARD_SPLIT = re.compile(r"::|[./\s«»()\"',]+")
TEST_SUFFIX = re.compile(r"(\.test|\.spec|_test)$")
MIN_STEM = 3


def guard_candidates(rel):
    """Lo que de un fichero puede aparecer en un guardián: la ruta, el
    nombre, el nombre sin extensión ni sufijo de prueba (`ServerProvision`
    para `ServerProvision.tsx` y para `ServerProvision.test.tsx`), el prefijo
    de módulo de Rust (`ansible::`) y el de paquete de Go (`service.`)."""
    rel = rel.replace(os.sep, "/")
    base = rel.rsplit("/", 1)[-1]
    stem, ext = os.path.splitext(base)
    stem = TEST_SUFFIX.sub("", stem)
    out = {"rel": rel, "base": base, "stem": stem, "ext": ext}
    if ext == ".rs":
        out["rust"] = stem + "::"
    if ext == ".go":
        parent = rel.rsplit("/", 2)
        out["go"] = (parent[-2] if len(parent) >= 2 else "") + "."
        out["dir"] = rel.rsplit("/", 1)[0] if "/" in rel else "."
    return out


def guard_matches(c, guard, go_tests=None):
    """Si un guardián vive en el fichero `c` (de guard_candidates).

    Por la ruta o el nombre del fichero (dentro del texto); por el nombre sin
    sufijo como palabra entera del guardián; o por el prefijo del módulo de
    Rust. En Go, el prefijo del paquete casaría con todas las pruebas del
    paquete al editar cualquiera de sus ficheros: con `go_tests` (prueba →
    fichero) sólo casa la prueba que vive en el fichero de ese nombre."""
    if c["rel"] in guard or c["base"] in guard:
        return True
    if c.get("rust") and guard.startswith(c["rust"]):
        return True
    if c.get("go") and guard.startswith(c["go"]):
        test = GUARD_SPLIT.split(guard[len(c["go"]):])[0]
        if go_tests is None:
            return True
        where = go_tests.get(test)
        if where:
            stem = TEST_SUFFIX.sub("", os.path.splitext(where.rsplit("/", 1)[-1])[0])
            return stem == c["stem"]
        return False
    if c["ext"] in (".rs", ".go") or len(c["stem"]) < MIN_STEM:
        return False
    return c["stem"] in GUARD_SPLIT.split(guard)


def guards_for(rel, found, go_tests=None):
    """Los incidentes con alguna prueba que vive en `rel`, en el orden en que
    vienen, cada uno una vez y con el primer guardián que casa."""
    c = guard_candidates(rel)
    out = []
    for inc in found:
        for g in inc.get("guards") or []:
            if guard_matches(c, g, go_tests):
                out.append((inc, g))
                break
    return out


def go_test_index(root, pkg_dir):
    """Las pruebas de un paquete de Go y su fichero: `TestFoo → incident_test.go`.
    Con `git grep`, en milisegundos; vacío ante cualquier fallo."""
    out = {}
    for line in git(root, "grep", "-n", "^func Test", "--", f"{pkg_dir}/*_test.go").splitlines():
        path, _, rest = line.partition(":")
        m = re.search(r"func (Test\w+)", rest)
        if m:
            out[m.group(1)] = path
    return out


# ── Lo que un agente escribe en cac, en una línea para quien mira ──
#
# jose preguntaba «¿actualizaste cac?» con la escritura hecha un minuto
# antes: la llamada sale plegada en la terminal y no se ve qué dejó. En las
# tres sesiones de crossfire (30-oct → 5-nov), 12 de 16 recordatorios fueron
# así (command-and-control-316). `cac-wrote` lo enseña con `systemMessage`,
# que es para la persona, no para el modelo.

MCP_PREFIX = "mcp__cac__"
SHOWN_CHARS = 60


def _short(text):
    text = " ".join(str(text or "").split())
    return text if len(text) <= SHOWN_CHARS else text[: SHOWN_CHARS - 1] + "…"


def _response_json(response):
    """El JSON que devolvió la herramienta, venga como venga: un dict, un
    texto con JSON, o la lista de bloques de un resultado de MCP."""
    if isinstance(response, dict):
        if "content" in response:
            return _response_json(response["content"])
        return response
    if isinstance(response, list):
        for block in response:
            if isinstance(block, dict) and block.get("type") == "text":
                got = _response_json(block.get("text"))
                if got:
                    return got
        return {}
    if isinstance(response, str):
        try:
            got = json.loads(response)
        except ValueError:
            return {}
        return got if isinstance(got, dict) else {}
    return {}


def _task_changes(a):
    parts = []
    if a.get("claim"):
        parts.append("tomada")
    if a.get("status"):
        parts.append("estado " + str(a["status"]))
    if "handoff" in a:
        parts.append("dónde quedó" if a["handoff"] else "dónde quedó borrado")
    for key, label in (("description", "descripción"), ("title", "título"), ("blockedBy", "depende de"),
                       ("assignees", "responsables"), ("priority", "prioridad"), ("dueAt", "fecha"),
                       ("tags", "etiquetas"), ("visibility", "visibilidad " + str(a.get("visibility")))):
        if key in a:
            parts.append(label)
    return ", ".join(parts) or "cambios"


def describe_write(tool, args, response=None):
    """La línea para una escritura en cac, o None si la herramienta sólo lee
    (o era un ensayo). Sin llamar a cac: todo está en la llamada."""
    if not tool.startswith(MCP_PREFIX):
        return None
    name = tool[len(MCP_PREFIX):]
    a = args if isinstance(args, dict) else {}
    if a.get("dryRun"):
        return None
    r = _response_json(response)
    task = a.get("id") or ""
    what = {
        "update_task": lambda: f"{task} · {_task_changes(a)}",
        "add_task_comment": lambda: f"{task} · comentario: {_short(a.get('body'))}",
        "create_task": lambda: f"{r.get('ref') or 'tarea nueva'} · creada: {_short(a.get('title'))}"
        + (f" (+{len(a['subtasks'])} subtareas)" if a.get("subtasks") else ""),
        "link_pull_request": lambda: f"{task} · PR enlazada {a.get('url', '')}",
        "add_task_attachment": lambda: f"{task} · adjunto {a.get('fileName') or os.path.basename(str(a.get('path') or a.get('url') or ''))}",
        "record_decision": lambda: f"decisión: {_short(a.get('title'))}",
        "link_decision": lambda: f"decisión {a.get('id', '')} enlazada",
        "record_incident": lambda: f"incidente: {_short(a.get('title'))}",
        "update_incident": lambda: f"incidente {a.get('id', '')} · " + (f"estado {a['status']}" if a.get("status") else "actualizado"),
        "remember": lambda: f"nota: {_short(a.get('text'))}",
        "create_doc_page": lambda: f"página nueva: {_short(a.get('title'))}",
        "write_doc_page": lambda: f"página reescrita: {_short(a.get('title') or a.get('pageId'))}",
        "write_doc_page_section": lambda: f"sección «{_short(a.get('renameTo') or a.get('section'))}» de una página",
        "append_doc_page": lambda: f"página ampliada: {_short(a.get('text'))}",
        "write_doc_section": lambda: f"sección «{_short(a.get('renameTo') or a.get('section'))}» de {a.get('tab', 'un doc')}",
        "write_doc_tab": lambda: f"pestaña {a.get('tab', '')} reescrita",
        "append_doc_tab": lambda: f"{a.get('tab', 'doc')} ampliado: {_short(a.get('text'))}",
        "move_doc_page": lambda: "página movida",
        "delete_doc_page": lambda: "página borrada",
        "request_doc_review": lambda: "revisión de doc pedida",
        "create_note": lambda: f"nota nueva: {_short(a.get('title'))}",
        "update_note": lambda: f"nota {_short(a.get('title') or a.get('id'))} actualizada",
        "add_note_attachment": lambda: "adjunto en una nota",
        "send_message": lambda: f"mensaje a {a.get('channel') or a.get('person') or '?'}: {_short(a.get('text'))}",
        "create_post": lambda: f"publicación (borrador): {_short(a.get('title'))}",
        "comment_post": lambda: "comentario en el muro",
        "update_report": lambda: f"reporte {task} · " + (f"estado {a['status']}" if a.get("status") else "actualizado"),
        "add_report_comment": lambda: f"reporte {task} · comentario: {_short(a.get('body'))}",
        "create_task_list": lambda: f"lista nueva: {_short(a.get('name'))}",
        "create_task_folder": lambda: f"carpeta nueva: {_short(a.get('name'))}",
        "create_task_space": lambda: f"espacio nuevo: {_short(a.get('name'))}",
        "set_server_config": lambda: "configuración de servidor",
        "set_secret_refs": lambda: "referencias de secretos",
        "request_provisioning": lambda: f"aprovisionamiento pedido: {a.get('playbook', '')}",
    }.get(name)
    return ("cac ✓ " + what()) if what else None
