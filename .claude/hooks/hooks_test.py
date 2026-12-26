#!/usr/bin/env python3
"""Las pruebas de los hooks de cac. Se corren desde la raíz del repo:

    python3 .claude/hooks/hooks_test.py

Un cac de mentira en un puerto local y un repo git desechable; los hooks se
ejecutan como los ejecuta Claude Code (un proceso, JSON por stdin).

Roturas que detectan: no buscar la raíz del repo desde una subcarpeta; imprimir
el token; no callar cuando el repo no está atado o cac no contesta; dejar parar
con un commit que nombra una tarea sin handoff posterior; bloquear otra vez con
`stop_hook_active`; tomar `PROTEUS-12` (Jira) por una referencia; pedir
handoff a una tarea ya hecha; no enseñar al arrancar lo abierto que puede
morder; que el prompt no traiga lo que mordió en lo que nombra, lo traiga por
una palabra de dos letras o a medias, lo repita en la misma sesión, o no
refresque el vocabulario viejo; y que al editar un fichero no salgan los
incidentes cuya prueba vive ahí, salgan los de otro fichero por casar a medias,
se impriman en texto plano (no le llegan al modelo) o aprueben la edición.
"""
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from cac_hooks import go_test_index, guards_for, above_link, account, pick_link, place  # noqa: E402

ANSWERS = {}
# Lo que los hooks mandan a cac (path, cuerpo), en orden.
POSTS = []
GETS = []


class FakeCac(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        POSTS.append((self.path, json.loads(self.rfile.read(n) or b"null")))
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"success": true, "data": {"recorded": true}}')

    hold = None

    def do_GET(self):
        GETS.append(self.path)
        if self.hold is not None and self.path.startswith("/api/v1/authority/classify"):
            self.hold.wait(10)
        for prefix, (code, body, *rest) in ANSWERS.items():
            if self.path.startswith(prefix):
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                answer = {"success": code == 200, "data": body}
                if rest:
                    answer["error"] = rest[0]
                self.wfile.write(json.dumps(answer).encode())
                return
        self.send_response(404)
        self.end_headers()

    def log_message(self, *a):
        pass


def run_hook(name, payload, env):
    return subprocess.run(
        [sys.executable, os.path.join(HERE, name)],
        input=json.dumps(payload), capture_output=True, text=True, env=env, timeout=30,
    )


def git_repo(path, commit_subject):
    os.makedirs(path, exist_ok=True)

    def g(*a):
        subprocess.run(["git", "-C", path, *a], check=True, capture_output=True)

    g("init", "-q")
    g("config", "user.email", "x@y.z")
    g("config", "user.name", "x")
    g("config", "commit.gpgsign", "false")
    g("remote", "add", "origin", "git@github.com:guz-studio/cac.git")
    with open(os.path.join(path, "a"), "w") as f:
        f.write("a")
    g("add", "a")
    g("commit", "-q", "-m", commit_subject)


class Hooks(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), FakeCac)
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.url = f"http://127.0.0.1:{cls.server.server_port}"
        cls.tmp = tempfile.TemporaryDirectory()
        cls.cfgdir = os.path.join(cls.tmp.name, "cfg")
        os.makedirs(cls.cfgdir)
        with open(os.path.join(cls.cfgdir, ".claude.json"), "w") as f:
            json.dump({"mcpServers": {"cac": {"env": {"CAC_URL": cls.url, "CAC_TOKEN": "t-prueba"}}}}, f)
        cls.repo = os.path.join(cls.tmp.name, "repo")
        git_repo(cls.repo, "feat: algo (cc-7)")
        os.makedirs(os.path.join(cls.repo, "app"))
        cls.env = dict(os.environ, CLAUDE_CONFIG_DIR=cls.cfgdir, HOME=cls.tmp.name,
                       XDG_CACHE_HOME=os.path.join(cls.tmp.name, ".cache"))

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.tmp.cleanup()

    def setUp(self):
        ANSWERS.clear()
        POSTS.clear()
        GETS.clear()

    # ── cac-session ──

    def test_session_prints_the_space_and_what_is_in_progress_from_a_subfolder(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {
            "space": {"name": "cac", "key": "cc", "orgName": "G Studio"},
            "inProgress": [{
                "ref": "cc-7", "title": "Claves", "assignees": ["ana"],
                "handoff": "Falta la release.\nSiguiente: probar.", "handoffBy": "Ana", "handoffAt": "2026-10-22T08:00:00Z",
            }],
        })
        r = run_hook("cac-session", {"cwd": os.path.join(self.repo, "app"), "source": "startup"}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("cac (cc)", r.stdout)
        self.assertIn("- cc-7 Claves — ana · dónde quedó: Falta la release. (Ana, 2026-10-22)", r.stdout)
        self.assertNotIn("t-prueba", r.stdout, "el token nunca se imprime")

    def test_session_tells_the_session_its_own_id_for_cac(self):
        """El arranque imprime el id de la sesión para `agent.session`
        (command-and-control-606): sin él, el reclamo de una pieza es de la
        persona. Roturas que atrapa: imprimir otro id (o uno fijo); imprimirlo
        sin que llegue; que sin id salga una línea vacía de sentido; perder la
        advertencia de que cada sesión de fondo manda el suyo."""
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac", "key": "cc", "orgName": "G Studio"}, "inProgress": []})
        r = run_hook("cac-session", {"cwd": self.repo, "session_id": "sess-abc-123", "source": "startup"}, self.env)
        line = next((l for l in r.stdout.splitlines() if l.startswith("Tu sesión en cac:")), "")
        self.assertIn("Tu sesión en cac: sess-abc-123 —", line)
        self.assertIn("agent.session", line)
        self.assertIn("nunca el del orquestador", line)
        other = run_hook("cac-session", {"cwd": self.repo, "session_id": "otra-9", "source": "startup"}, self.env)
        self.assertIn("Tu sesión en cac: otra-9 —", other.stdout)
        self.assertNotIn("sess-abc-123", other.stdout)
        mute = run_hook("cac-session", {"cwd": self.repo, "source": "startup"}, self.env)
        self.assertNotIn("Tu sesión en cac", mute.stdout, "sin id no hay línea")
        self.assertIn("cac (cc)", mute.stdout, "el resto del arranque sigue")

    def test_the_skills_and_agents_say_where_the_session_id_comes_from(self):
        """Las skills y los agentes dicen de dónde sale `agent.session` y que
        cada sesión manda el suyo. Rotura que atrapa: quitarlo de cualquiera."""
        root = os.path.join(HERE, "..", "..")
        for rel in (".claude/skills/task/SKILL.md", ".claude/agents/builder.md", ".claude/agents/reviewer.md",
                    "mcp/skills/cac-work/SKILL.md", "mcp/skills/cac-goal/SKILL.md"):
            text = open(os.path.join(root, rel), encoding="utf-8").read()
            self.assertIn("Tu sesión en cac", text, rel)
            self.assertRegex(text, r"(?i)nunca el del\s+orquestador|never the orchestrator", rel)

    def test_session_says_in_one_line_why_there_is_no_context_and_how_to_link(self):
        """Nunca calla (command-and-control-760). Roturas que atrapa: salir en
        silencio; no decir la razón o cómo ligar; confundir cac caído o un
        token rechazado con «no está ligado»."""
        unlinked = (404, None, "context-repo-not-linked")
        for answer, cwd, reason in (
            (unlinked, self.repo, "guz-studio/cac no está ligado"),
            (unlinked, self.tmp.name, "esta carpeta no está ligada"),
            ((500, None), self.repo, "cac no contestó"),
            ((401, None), self.repo, "no acepta el token"),
        ):
            ANSWERS.clear()
            ANSWERS["/api/v1/context"] = answer
            r = run_hook("cac-session", {"cwd": cwd}, self.env)
            self.assertEqual(r.returncode, 0, r.stderr)
            lines = [line for line in r.stdout.splitlines() if line]
            self.assertEqual(len(lines), 1, r.stdout)
            self.assertIn("sin contexto", lines[0])
            if cwd == self.repo or "carpeta" in reason:
                self.assertIn(reason, lines[0])
            self.assertIn("link_space", lines[0])
        r = run_hook("cac-session", {"cwd": self.repo}, dict(self.env, CLAUDE_CONFIG_DIR=self.tmp.name))
        self.assertIn("CAC_TOKEN", r.stdout)

    def test_session_shows_what_is_still_open_in_the_space(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"id": "sp-1", "name": "cac"}, "inProgress": []})
        ANSWERS["/api/v1/incidents/?spaceId=sp-1&status=open"] = (200, {"incidents": [
            {"id": "inc-1", "title": "pixel-vps corre cert-manager 1.14", "servers": [{"name": "pixel-vps"}], "areas": ["cert-manager"]},
        ]})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertIn("Incidentes abiertos (1):", r.stdout)
        self.assertIn("- pixel-vps, cert-manager · pixel-vps corre cert-manager 1.14 (inc-1)", r.stdout)

    def test_session_says_the_policy_mode_of_the_organization(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac"}, "inProgress": [
            {"id": "t-1", "ref": "cc-7", "title": "Una"}, {"id": "t-2", "ref": "cc-8", "title": "Otra"},
        ]})
        for mode, word in (("shadow", "en sombra"), ("enforce", "aplicada")):
            ANSWERS["/api/v1/authority/classify?action=sandbox.run&taskId=t-1"] = (200, {"mode": mode, "class": 1})
            r = run_hook("cac-session", {"cwd": self.repo}, self.env)
            self.assertIn("Autoridad de los pedidos: " + word, r.stdout, mode)
            self.assertIn("classify_action", r.stdout, mode)
        ANSWERS["/api/v1/authority/classify?action=sandbox.run&taskId=t-1"] = (200, {"mode": "off", "class": 1})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertIn("cc-7", r.stdout)
        self.assertNotIn("Autoridad", r.stdout, "en off el hook calla")

    def test_session_tells_the_unseen_brief_from_the_same_context_answer(self):
        """The brief comes in the /context answer the hook already asks for:
        one line with the non-zero counts, nothing without a brief, and no
        second request. Breaks it catches: fetching /me/brief apart, printing
        zero counts, or speaking when there is no brief."""
        ctx = {"space": {"name": "cac"}, "inProgress": []}
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, ctx)
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertNotIn("brief", r.stdout)

        GETS.clear()
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, dict(ctx, brief={
            "id": "b-1", "day": "2026-12-14",
            "counts": {"awaitingMe": 3, "due": 1, "blocked": 0, "basecampMine": 2, "ciRed": 0},
        }))
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        lines = [l for l in r.stdout.splitlines() if "brief" in l]
        self.assertEqual(len(lines), 1, r.stdout)
        self.assertIn("Tu brief de hoy (2026-12-14): espera tu sí: 3 · vencen hoy o ya vencieron: 1 · "
                      "te esperan en Basecamp: 2.", lines[0])
        self.assertNotIn("te detiene", lines[0], "a zero count is left out")
        self.assertIn("get_brief", lines[0])
        self.assertFalse([g for g in GETS if "/brief" in g], GETS)
        self.assertEqual(len([g for g in GETS if g.startswith("/api/v1/context")]), 1, GETS)

    def test_session_summary_is_out_before_the_mode_is_asked(self):
        """Si la consulta del modo tarda, el resumen ya salió y el hook termina
        en el plazo corto. Rotura que atrapa: imprimir todo al final (el
        resumen esperaría al modo) o quitar el plazo de la consulta."""
        import time
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac"}, "inProgress": [{"id": "t-1", "ref": "cc-7", "title": "Una"}]})
        ANSWERS["/api/v1/authority/classify"] = (200, {"mode": "shadow"})
        release = threading.Event()
        FakeCac.hold = release
        proc = subprocess.Popen([sys.executable, os.path.join(HERE, "cac-session")], stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, text=True, env=self.env)
        try:
            proc.stdin.write(json.dumps({"cwd": self.repo}))
            proc.stdin.close()
            first = []
            reader = threading.Thread(target=lambda: first.append(proc.stdout.readline()), daemon=True)
            reader.start()
            reader.join(1.5)
            self.assertTrue(first and "cac" in first[0], "el resumen sale mientras el modo sigue sin contestar")
            started = time.time()
            rest = proc.communicate(timeout=8)[0]
            self.assertLess(time.time() - started, 4, "la consulta del modo tiene plazo corto")
            self.assertNotIn("Autoridad", first[0] + rest, "sin modo no hay línea")
            self.assertEqual(proc.returncode, 0)
        finally:
            release.set()
            FakeCac.hold = None
            proc.kill()

    def test_session_summary_survives_a_failing_mode_query(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac"}, "inProgress": [{"id": "t-1", "ref": "cc-7", "title": "Una"}]})
        ANSWERS["/api/v1/authority/classify"] = (500, {"error": "boom"})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("- cc-7 Una", r.stdout)

    def test_session_policy_line_is_quiet_without_a_task_or_when_cac_does_not_say(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac"}, "inProgress": [{"ref": "cc-7", "title": "Sin id"}]})
        ANSWERS["/api/v1/authority/classify"] = (200, {"mode": "shadow"})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertNotIn("Autoridad", r.stdout, "sin id de tarea no hay a quién preguntar")
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac"}, "inProgress": [{"id": "t-1", "ref": "cc-7", "title": "Una"}]})
        ANSWERS["/api/v1/authority/classify"] = (404, {"error": "not-found"})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("cc-7", r.stdout)
        self.assertNotIn("Autoridad", r.stdout)
        ANSWERS["/api/v1/authority/classify"] = (200, {"mode": "invented"})
        self.assertNotIn("Autoridad", run_hook("cac-session", {"cwd": self.repo}, self.env).stdout)

    def test_session_lists_the_tasks_whose_commits_already_shipped(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"name": "cac", "key": "cc"}, "inProgress": [
            {"ref": "cc-7", "title": "Salió", "shipped": {"tag": "v1.9.1", "at": "2026-11-03T00:00:00Z"}},
            {"ref": "cc-8", "title": "Falta"},
        ]})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertIn("Ya salieron (ciérralas con status done y un comentario):\n- cc-7 · v1.9.1", r.stdout)
        tail = r.stdout.split("Ya salieron")[1]
        self.assertNotIn("cc-8", tail, "una sin shipped no está entre las que salieron")

    def test_session_says_when_an_open_trap_is_already_fixed_in_a_release(self):
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac"] = (200, {"space": {"id": "sp-1", "name": "cac"}, "inProgress": []})
        ANSWERS["/api/v1/incidents/?spaceId=sp-1&status=open"] = (200, {"incidents": [
            {"id": "inc-1", "title": "verificando para siempre", "areas": ["provisioning"], "shipped": {"tag": "v1.9.1"}},
            {"id": "inc-2", "title": "sigue mordiendo", "areas": ["mcp"]},
        ]})
        r = run_hook("cac-session", {"cwd": self.repo}, self.env)
        self.assertIn("verificando para siempre (inc-1) · arreglo publicado en v1.9.1", r.stdout)
        self.assertIn("sigue mordiendo (inc-2)\n", r.stdout)

    # ── cac-prompt ──

    def prompt(self, text, session="s-1"):
        r = run_hook("cac-prompt", {"prompt": text, "session_id": session, "cwd": self.repo}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    CONTEXT = "/api/v1/context?repo=guz-studio%2Fcac&only=inProgress"
    SPACE = {"id": "sp-1", "orgId": "org-1"}

    def fresh_vocabulary(self, incidents):
        cache = os.path.join(self.tmp.name, ".cache", "cac-hooks")
        if os.path.isdir(cache):
            for f in os.listdir(cache):
                os.remove(os.path.join(cache, f))
        ANSWERS[self.CONTEXT] = (200, {"space": self.SPACE, "inProgress": []})
        ANSWERS["/api/v1/incidents/?orgId=org-1&"] = (200, {"incidents": incidents})

    INCIDENTS = [
        {"id": "inc-1", "title": "cert-manager 1.14 no limpia el reto", "status": "open",
         "servers": [{"name": "pixel-vps"}], "areas": ["cert-manager"]},
        {"id": "inc-2", "title": "ufw corta la red del clúster", "status": "fixed",
         "servers": [{"name": "gstd"}], "areas": ["k8s", "ui"]},
    ]

    def test_a_prompt_that_names_a_server_brings_what_bit_there(self):
        self.fresh_vocabulary(self.INCIDENTS)
        out = self.prompt("Vamos a actualizar Pixel-VPS mañana")
        self.assertIn("pixel-vps", out)
        self.assertIn("[abierto] cert-manager 1.14 no limpia el reto", out)
        self.assertIn("get_incident inc-1", out)
        self.assertNotIn("inc-2", out, "trae lo de otro servidor")
        self.assertNotIn("t-prueba", out)

    def test_a_prompt_without_known_names_says_nothing(self):
        self.fresh_vocabulary(self.INCIDENTS)
        # «ui» es un área de inc-2, pero dos letras casarían con medio idioma;
        # y «gstdx» no es «gstd».
        self.assertEqual(self.prompt("arregla la ui del gstdx", session="s-2"), "")

    def test_an_incident_is_shown_once_per_session(self):
        self.fresh_vocabulary(self.INCIDENTS)
        self.assertIn("inc-2", self.prompt("en gstd falla k8s", session="s-3"))
        self.assertEqual(self.prompt("y otra vez gstd", session="s-3"), "", "se repite en la misma sesión")
        self.assertIn("inc-2", self.prompt("gstd", session="s-4"), "otra sesión no lo ve")

    def test_the_vocabulary_is_asked_again_when_it_is_old(self):
        self.fresh_vocabulary([])
        self.assertEqual(self.prompt("gstd", session="s-5"), "")
        # Lo cacheado está vacío y fresco: aunque cac ya tenga uno, no se pide.
        ANSWERS["/api/v1/incidents/?orgId=org-1&"] = (200, {"incidents": self.INCIDENTS})
        self.assertEqual(self.prompt("gstd", session="s-5"), "")
        path = os.path.join(self.tmp.name, ".cache", "cac-hooks", f"incidents-{account((self.url, 't-prueba'))}-org-1.json")
        with open(path) as f:
            cached = json.load(f)
        cached["at"] -= 3600
        with open(path, "w") as f:
            json.dump(cached, f)
        self.assertIn("inc-2", self.prompt("gstd", session="s-5"), "no se refresca lo viejo")

    # Lo que salió el 11-nov-2026 trabajando en cac: incidentes de otras orgs,
    # por prosa, por el aviso de un subagente, y los mismos en cada prompt
    # (incidente 60919704, command-and-control-347).

    def test_only_the_incidents_of_the_repo_org_come(self):
        self.fresh_vocabulary(self.INCIDENTS)
        # Lo que contestaría cac si se le pidieran los de todas las orgs del token.
        ANSWERS["/api/v1/incidents/?limit"] = (200, {"incidents": [
            {"id": "ajeno", "title": "Otro cliente agendó encima", "status": "open", "servers": [], "areas": ["pixel-vps"]}]})
        out = self.prompt("actualiza pixel-vps", session="o-1")
        self.assertIn("inc-1", out)
        self.assertNotIn("ajeno", out, "trae incidentes de otra org")

    def test_a_repo_that_is_not_linked_brings_no_incidents(self):
        self.fresh_vocabulary(self.INCIDENTS)
        del ANSWERS[self.CONTEXT]
        ANSWERS["/api/v1/incidents/"] = (200, {"incidents": self.INCIDENTS})
        self.assertEqual(self.prompt("actualiza pixel-vps", session="o-2"), "")

    def test_a_system_notice_pasted_in_the_prompt_is_not_read(self):
        self.fresh_vocabulary(self.INCIDENTS)
        notice = "<task-notification>\nel agente terminó: gstd y pixel-vps sanos\n</task-notification>"
        self.assertEqual(self.prompt(notice, session="o-3"), "")
        out = self.prompt("<system-reminder>gstd</system-reminder> mira pixel-vps", session="o-3")
        self.assertIn("inc-1", out)
        self.assertNotIn("inc-2", out, "lee el recordatorio del sistema")
        cut = self.prompt("revisa gstd <task-notification> sin cerrar, pixel-vps", session="o-4")
        self.assertIn("inc-2", cut)
        self.assertNotIn("inc-1", cut, "lee un aviso que no se cerró")

    def test_a_general_area_brings_only_what_is_open(self):
        general = [{"id": f"k8s-{i}", "title": f"viejo {i}", "status": "fixed", "servers": [], "areas": ["k8s"]}
                   for i in range(3)]
        self.fresh_vocabulary(general + [
            {"id": "k8s-abierto", "title": "sigue mordiendo", "status": "open", "servers": [], "areas": ["k8s"]},
            {"id": "raro", "title": "cert-manager no limpia", "status": "fixed", "servers": [], "areas": ["cert-manager"]},
            {"id": "prosa", "title": "se cae la red", "status": "open", "servers": [], "areas": ["red"]},
        ])
        out = self.prompt("en k8s, cert-manager y la red", session="o-5")
        self.assertIn("k8s-abierto", out)
        self.assertNotIn("k8s-0", out, "un área general trae lo ya arreglado")
        self.assertIn("raro", out, "un área rara no trae lo arreglado")
        self.assertNotIn("prosa", out, "una palabra de todos los días casa como área")

    def test_what_did_not_fit_does_not_come_back(self):
        self.fresh_vocabulary([{"id": f"z-{i}", "title": f"t{i}", "status": "open", "servers": [], "areas": ["zeta"]}
                               for i in range(10)])
        first = self.prompt("zeta", session="o-6")
        self.assertIn("… y 2 más", first)
        self.assertEqual(self.prompt("zeta otra vez", session="o-6"), "", "lo recortado vuelve a salir")

    def shown(self):
        return [b for p, b in POSTS if p == "/api/v1/agents/shown"]

    def test_what_a_hook_shows_is_reported_so_it_can_be_measured(self):
        # Para saber si un hook ayuda o es ruido: lo que enseñó, cruzado con lo
        # que el agente abrió después (agent_usage, command-and-control-347).
        self.fresh_vocabulary([{"id": f"z-{i}", "title": f"t{i}", "status": "open", "servers": [], "areas": ["zeta"]}
                               for i in range(10)])
        self.prompt("zeta", session="m-1")
        got = self.shown()
        self.assertEqual(len(got), 1, POSTS)
        self.assertEqual(got[0]["hook"], "cac-prompt")
        self.assertEqual(len(got[0]["targets"]), 8, "cuenta como enseñado lo que se recortó")
        POSTS.clear()
        self.assertEqual(self.prompt("nada que ver", session="m-1"), "")
        # Lo guarda que el hook sólo llama después de imprimir. Quitar la
        # guarda de `report_shown` (sin objetivos, no mandar) es un mutante
        # equivalente: lo impreso siempre trae su id o su ref, así que nunca
        # llega vacío, y si llegara cac lo aceptaría sin apuntar nada.
        self.assertEqual(self.shown(), [], "cuenta algo sin haber enseñado nada")

    def test_a_task_is_reported_by_its_ref_and_an_edit_by_its_incident(self):
        # La ref, porque es lo que el agente le pasa a get_task.
        self.fresh_tasks(self.TASKS)
        self.prompt("sigamos con cc-7", session="m-2")
        self.assertEqual(self.shown(), [{"hook": "cac-prompt", "targets": ["cc-7"]}])
        POSTS.clear()
        self.fresh_vocabulary(self.EDIT_INCIDENTS)
        self.edit("app/src/pages/servers/ServerProvision.tsx", session="m-3")
        self.assertEqual(self.shown(), [{"hook": "cac-edit", "targets": ["inc-3"]}])

    TASKS = [
        {"id": "t-7", "ref": "cc-7", "title": "Agente A · cotizaciones sin facturar", "keys": ["PROTEUS-224"],
         "handoff": "Hecho: la regla.\nSiguiente: la tabla.", "handoffBy": "Jose", "handoffAt": "2026-11-05T21:33:00Z"},
        {"id": "t-8", "ref": "cc-8", "title": "Sin handoff", "keys": []},
    ]

    def fresh_tasks(self, tasks):
        self.fresh_vocabulary([])
        ANSWERS[self.CONTEXT] = (200, {"space": self.SPACE, "inProgress": tasks})

    def test_a_prompt_that_names_a_task_brings_where_it_was_left(self):
        self.fresh_tasks(self.TASKS)
        out = self.prompt("sigamos con cc-7 por favor", session="t-1")
        self.assertIn("cc-7 «Agente A · cotizaciones sin facturar»", out)
        self.assertIn("dónde quedó: Hecho: la regla. (Jose, 2026-11-05)", out)
        self.assertIn("get_task cc-7", out)
        self.assertNotIn("Siguiente", out, "más que la primera línea")
        self.assertNotIn("cc-8", out)

    def test_the_jira_key_of_a_task_brings_the_task(self):
        self.fresh_tasks(self.TASKS)
        out = self.prompt("revisa PROTEUS-224 que lo pidió Diego", session="t-2")
        self.assertIn("PROTEUS-224 → cc-7", out)

    def test_a_task_needs_its_exact_name_and_comes_once(self):
        self.fresh_tasks(self.TASKS)
        # `CC-7` sería otra numeración (Jira), `cc-70` otra tarea.
        self.assertEqual(self.prompt("mira CC-7 y cc-70", session="t-3"), "")
        self.assertIn("cc-7", self.prompt("cc-7", session="t-3"))
        self.assertEqual(self.prompt("otra vez cc-7", session="t-3"), "", "se repite en la misma sesión")

    def test_a_task_and_a_server_in_the_same_prompt_bring_both(self):
        self.fresh_tasks(self.TASKS)
        ANSWERS["/api/v1/incidents/?orgId=org-1&"] = (200, {"incidents": self.INCIDENTS})
        out = self.prompt("cc-7 se despliega en pixel-vps", session="t-4")
        self.assertIn("get_task cc-7", out)
        self.assertIn("get_incident inc-1", out)

    # ── cac-mirror ──

    def mirror(self, tool, args, response=None):
        payload = {"tool_name": tool, "tool_input": args, "cwd": self.repo}
        if response is not None:
            payload["tool_response"] = response
        r = run_hook("cac-mirror", payload, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def test_moving_a_jira_ticket_names_its_cac_task(self):
        self.fresh_tasks(self.TASKS)
        out = json.loads(self.mirror("mcp__claude_ai_Atlassian_MCP__transitionJiraIssue",
                                     {"cloudId": "c", "issueIdOrKey": "PROTEUS-224", "transition": {"id": "31"}}))
        ctx = out["hookSpecificOutput"]["additionalContext"]
        self.assertEqual(out["hookSpecificOutput"]["hookEventName"], "PostToolUse")
        self.assertIn("moviste PROTEUS-224", ctx)
        self.assertIn("cc-7 «Agente A", ctx)
        self.assertIn("en este mismo turno", ctx)
        self.assertNotIn("systemMessage", out, "es para el modelo, no para la persona")

    def test_a_new_ticket_without_a_task_asks_to_find_or_create_it(self):
        self.fresh_tasks(self.TASKS)
        answer = [{"type": "text", "text": json.dumps({"key": "PROTEUS-301", "id": "1"})}]
        ctx = json.loads(self.mirror("mcp__claude_ai_Atlassian_MCP__createJiraIssue",
                                     {"projectKey": "PROTEUS", "summary": "x"}, answer))["hookSpecificOutput"]["additionalContext"]
        self.assertIn("creaste PROTEUS-301", ctx)
        self.assertIn('search "PROTEUS-301"', ctx)

    def test_the_mirror_is_quiet_outside_cac_or_for_a_read(self):
        self.fresh_vocabulary([])
        del ANSWERS[self.CONTEXT]
        ANSWERS["/api/v1/context"] = (404, None)
        self.assertEqual(self.mirror("mcp__claude_ai_Atlassian_MCP__editJiraIssue", {"issueIdOrKey": "PROTEUS-224"}), "",
                         "habla en un repo sin atar")
        self.fresh_tasks(self.TASKS)
        self.assertEqual(self.mirror("mcp__claude_ai_Atlassian_MCP__getJiraIssue", {"issueIdOrKey": "PROTEUS-224"}), "")

    # ── cac-handoff ──

    def test_stop_is_blocked_until_the_task_named_by_a_commit_has_a_newer_handoff(self):
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"handoffAt": "2020-01-01T00:00:00Z"}})
        r = run_hook("cac-handoff", {"cwd": os.path.join(self.repo, "app"), "stop_hook_active": False}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        out = json.loads(r.stdout)
        self.assertEqual(out["decision"], "block")
        self.assertIn("cc-7", out["reason"])
        self.assertIn("handoff", out["reason"])

    def test_the_stop_reason_asks_the_map_question_and_accepts_nothing_to_map(self):
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"handoffAt": "2020-01-01T00:00:00Z"}})
        r = run_hook("cac-handoff", {"cwd": os.path.join(self.repo, "app"), "stop_hook_active": False}, self.env)
        reason = json.loads(r.stdout)["reason"]
        self.assertIn("remember", reason)
        self.assertIn('as: "map"', reason)
        self.assertIn("nada que mapear", reason.lower())

    def test_stop_passes_with_a_fresh_handoff_or_when_already_continuing(self):
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"handoffAt": "2999-01-01T00:00:00Z"}})
        r = run_hook("cac-handoff", {"cwd": self.repo, "stop_hook_active": False}, self.env)
        self.assertEqual((r.returncode, r.stdout), (0, ""))
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {}})
        r = run_hook("cac-handoff", {"cwd": self.repo, "stop_hook_active": True}, self.env)
        self.assertEqual((r.returncode, r.stdout), (0, ""), "con stop_hook_active no se bloquea otra vez")

    def test_stop_passes_when_the_task_named_by_the_commit_is_already_done(self):
        # La primera vez que corrió de verdad pidió handoff a dos tareas ya
        # publicadas: una hecha o cerrada no lo necesita.
        for status in ("resolved", "closed"):
            ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"status": status}})
            r = run_hook("cac-handoff", {"cwd": self.repo, "stop_hook_active": False}, self.env)
            self.assertEqual((r.returncode, r.stdout), (0, ""), status)
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"status": "in_progress"}})
        r = run_hook("cac-handoff", {"cwd": self.repo, "stop_hook_active": False}, self.env)
        self.assertEqual(json.loads(r.stdout)["decision"], "block", "una en curso sin handoff sí se pide")

    def stop_in_a_client_repo(self, task, session="h-1"):
        """Un repo sin refs en los commits (el de un cliente): la sesión
        arranca (cac-session apunta la hora) y luego para."""
        repo = os.path.join(self.tmp.name, "cliente-" + session)
        if not os.path.isdir(repo):
            git_repo(repo, "chore: sin referencia")
        run_hook("cac-session", {"cwd": repo, "session_id": session}, self.env)
        ANSWERS["/api/v1/auth/me"] = (200, {"username": "ana"})
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac&only=inProgress"] = (200, {"inProgress": [task]})
        r = run_hook("cac-handoff", {"cwd": repo, "session_id": session, "stop_hook_active": False}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def test_stop_asks_the_handoff_of_a_task_touched_in_this_session_without_commits(self):
        import datetime
        now = datetime.datetime.now(datetime.timezone.utc)
        iso = lambda d: d.isoformat().replace("+00:00", "Z")
        later, before = iso(now + datetime.timedelta(minutes=5)), iso(now - datetime.timedelta(days=1))
        task = {"ref": "cc-9", "title": "Agente A", "assignees": ["ana"], "updatedAt": later, "handoffAt": before}
        out = json.loads(self.stop_in_a_client_repo(task))
        self.assertEqual(out["decision"], "block")
        self.assertIn("cc-9", out["reason"])
        # Con el «dónde quedó» escrito en esta sesión, para.
        self.assertEqual(self.stop_in_a_client_repo(dict(task, handoffAt=later), "h-2"), "")
        # La de otra persona, o una que no se tocó en esta sesión, no la pide.
        self.assertEqual(self.stop_in_a_client_repo(dict(task, assignees=["beto"]), "h-3"), "")
        self.assertEqual(self.stop_in_a_client_repo(dict(task, updatedAt=before), "h-4"), "")

    def claim_stop(self, mine, others=(), session="s-claim", detail=None, session_arg=None):
        """Para en un repo de cliente (sin refs en los commits) con `mine`
        (las tareas de ana que cac dice en curso) y el detalle de cada una."""
        ANSWERS["/api/v1/auth/me"] = (200, {"username": "ana"})
        ANSWERS["/api/v1/context?repo=guz-studio%2Fcac&only=inProgress"] = (200, {"inProgress": list(others) + list(mine)})
        for ref, d in (detail or {}).items():
            ANSWERS["/api/v1/tasks/by-ref/" + ref] = (200, d)
        repo = os.path.join(self.tmp.name, "cliente-" + session)
        if not os.path.isdir(repo):
            git_repo(repo, "chore: sin referencia")
        run_hook("cac-session", {"cwd": repo, "session_id": session}, self.env)
        GETS.clear()
        r = run_hook("cac-handoff", {"cwd": repo, "session_id": session_arg if session_arg is not None else session, "stop_hook_active": False}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def test_stop_does_not_leave_with_a_live_claim_and_no_handoff(self):
        """Una pieza de una meta reclamada por esta sesión sin un «dónde quedó»
        posterior al reclamo (command-and-control-606). Roturas que atrapa: no
        mirar el reclamo; mirar el de otra sesión; contar un handoff anterior
        al reclamo como bueno; pedirlo cuando ya se escribió o no es de quien
        para; atribuirle a una sesión sin id un reclamo sin sesión."""
        import datetime
        now = datetime.datetime.now(datetime.timezone.utc)
        iso = lambda d: d.isoformat().replace("+00:00", "Z")
        before, claimed, after, later = iso(now - datetime.timedelta(days=1)), iso(now - datetime.timedelta(minutes=30)), iso(now - datetime.timedelta(minutes=5)), iso(now + datetime.timedelta(minutes=5))
        # Tocada en esta sesión (reclamar escribe la tarea) y con el handoff del
        # mapa al día: lo único que la delata es el reclamo del detalle.
        task = {"ref": "cc-9", "title": "Pieza", "assignees": ["ana"], "updatedAt": later, "handoffAt": later}
        mine = {"userId": "u1", "session": "s-claim", "claimedAt": claimed}

        def stop(session, claim, handoff_at):
            return self.claim_stop([task], session=session, detail={"cc-9": {"task": {"handoffAt": handoff_at}, "claim": claim}})

        out = json.loads(stop("s-claim", mine, before))
        self.assertEqual(out["decision"], "block")
        self.assertIn("cc-9", out["reason"])
        self.assertIn("release", out["reason"])
        self.assertEqual(stop("s-claim-2", dict(mine, session="s-claim-2"), after), "", "con el handoff posterior al reclamo, para")
        self.assertEqual(json.loads(stop("s-claim-3", dict(mine, session="s-claim-3"), None))["decision"], "block", "sin handoff, se pide")
        self.assertEqual(stop("s-claim-4", dict(mine, session="otra"), before), "", "el reclamo de otra sesión no es de ésta")
        self.assertEqual(stop("s-claim-5", None, before), "", "sin reclamo no hay nada que soltar")
        # Sin id de sesión no hay a quién atribuirle un reclamo sin sesión.
        self.assertEqual(self.claim_stop([task], session="s-claim-6", session_arg="", detail={"cc-9": {"task": {}, "claim": {"userId": "u1", "session": ""}}}), "")

    def test_stop_asks_cac_a_bounded_number_of_times_looking_for_claims(self):
        """El Stop corre con `timeout: 20`: lo que cuesta se mide en peticiones,
        no en reloj (command-and-control-606). Con 40 tareas en curso, sólo se
        abren las suyas tocadas desde que empezó la sesión, hasta tres, y el
        corte llega **después** de filtrar por responsable. Roturas que atrapa:
        abrir el detalle de todas; abrir las de otros o las no tocadas; cortar
        antes de filtrar (la suya, detrás de las de otros, no se ve); pasarse
        del tope; no pedir el mapa una sola vez."""
        import datetime
        now = datetime.datetime.now(datetime.timezone.utc)
        iso = lambda d: d.isoformat().replace("+00:00", "Z")
        later, before, claimed = iso(now + datetime.timedelta(minutes=5)), iso(now - datetime.timedelta(days=1)), iso(now - datetime.timedelta(minutes=30))
        fresh = lambda ref, who, upd: {"ref": ref, "title": ref, "assignees": [who], "updatedAt": upd, "handoffAt": later}
        others = [fresh(f"cc-{100 + i}", "beto", later) for i in range(10)]
        untouched = [fresh(f"cc-{200 + i}", "ana", before) for i in range(10)]
        wanted = fresh("cc-300", "ana", later)
        detail = {"cc-300": {"task": {}, "claim": {"userId": "u1", "session": "s-many", "claimedAt": claimed}}}
        out = json.loads(self.claim_stop(untouched + [wanted], others=others, session="s-many", detail=detail))
        self.assertIn("cc-300", out["reason"], "la suya, detrás de diez de otros y de diez sin tocar, se encuentra")
        opened = [g for g in GETS if g.startswith("/api/v1/tasks/by-ref/")]
        self.assertEqual(opened, ["/api/v1/tasks/by-ref/cc-300"], "sólo abre la suya tocada en la sesión")
        self.assertEqual(sum(g.startswith("/api/v1/context") for g in GETS), 1)
        self.assertEqual(sum(g.startswith("/api/v1/auth/me") for g in GETS), 1)
        # Con muchas suyas y tocadas, abre hasta el tope y no más.
        many = [fresh(f"cc-{400 + i}", "ana", later) for i in range(15)]
        self.claim_stop(many, session="s-many-2")
        opened = [g for g in GETS if g.startswith("/api/v1/tasks/by-ref/")]
        self.assertEqual(len(opened), 3, opened)
        self.assertLessEqual(len(GETS), 5, GETS)

    def test_stop_stops_asking_when_its_budget_is_spent(self):
        """Con el presupuesto de tiempo agotado no pregunta más (el Stop tiene
        20 s): se prueba con un presupuesto menor que el mínimo, sin esperar. Rotura que atrapa:
        que las lecturas ignoren el presupuesto."""
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"handoffAt": "2020-01-01T00:00:00Z"}})
        GETS.clear()
        r = run_hook("cac-handoff", {"cwd": self.repo, "session_id": "s-0", "stop_hook_active": False}, dict(self.env, CAC_HANDOFF_BUDGET="0.2"))
        self.assertEqual((r.returncode, r.stdout, GETS), (0, "", []))

    def test_stop_keeps_the_commit_warning_when_cac_does_not_answer_the_rest(self):
        """El aviso de los commits (lo primero) no se pierde si el mapa, quién
        eres o el detalle no contestan. Rotura que atrapa: que una lectura que
        falla tire también el aviso de los commits."""
        ANSWERS["/api/v1/tasks/by-ref/cc-7"] = (200, {"task": {"handoffAt": "2020-01-01T00:00:00Z"}})
        r = run_hook("cac-handoff", {"cwd": self.repo, "session_id": "s-mute", "stop_hook_active": False}, self.env)
        out = json.loads(r.stdout)
        self.assertEqual(out["decision"], "block")
        self.assertIn("cc-7", out["reason"])

    def test_task_skill_takes_a_goal_ref_and_workers_pull(self):
        """`/task` con una ref de meta: el orquestador coordina y los builders
        piden `claim_next` (command-and-control-606). Rotura que atrapa: quitar
        la sección o alguna de sus reglas."""
        text = open(os.path.join(HERE, "..", "skills", "task", "SKILL.md"), encoding="utf-8").read()
        for needle in ("## 0. Si la ref es una meta", "tú eres el coordinador", "los builders no reciben una tarea: piden `claim_next`",
                       "El orquestador parte y no reclama piezas", "Nunca verifica lo que reclamó su propia sesión", "`record_verdict`"):
            self.assertIn(needle, text)

    def test_a_global_copy_is_quiet_in_a_repo_that_brings_its_own(self):
        import shutil
        glob = os.path.join(self.tmp.name, "global-hooks")
        if not os.path.isdir(glob):
            os.makedirs(glob)
            for name in ("cac_hooks.py", "cac-wrote"):
                shutil.copy(os.path.join(HERE, name), glob)
        call = {"hook_event_name": "PostToolUse", "tool_name": "mcp__cac__remember", "tool_input": {"text": "x"}}
        def run_global(cwd):
            return subprocess.run([sys.executable, os.path.join(glob, "cac-wrote")], input=json.dumps(dict(call, cwd=cwd)),
                                  capture_output=True, text=True, env=self.env, timeout=30).stdout
        self.assertIn("cac ✓", run_global(self.repo), "en un repo sin hooks propios, la global calla")
        own = os.path.join(self.tmp.name, "con-hooks")
        git_repo(own, "chore: x")
        os.makedirs(os.path.join(own, ".claude", "hooks"))
        shutil.copy(os.path.join(HERE, "cac-wrote"), os.path.join(own, ".claude", "hooks"))
        self.assertEqual(run_global(own), "", "la global habla en un repo que trae la suya: saldría dos veces")

    def test_stop_passes_when_no_recent_commit_names_a_task(self):
        other = os.path.join(self.tmp.name, "sinref")
        git_repo(other, "docs: sin tarea PROTEUS-12")
        ANSWERS["/api/v1/tasks/by-ref/"] = (200, {"task": {}})
        r = run_hook("cac-handoff", {"cwd": other, "stop_hook_active": False}, self.env)
        self.assertEqual((r.returncode, r.stdout), (0, ""))

    # ── cac-edit ──

    EDIT_INCIDENTS = [
        {"id": "inc-3", "title": "verificando para siempre", "status": "open",
         "guards": ["app/src/pages/servers/ServerProvision.test.tsx «correr una autorizada»"]},
        {"id": "inc-4", "title": "cert-manager no limpia", "status": "fixed", "servers": [{"name": "gstd"}],
         "guards": ["ansible::tests::cert_manager_can_clean_its_cloudflare_challenge"]},
    ]

    def edit(self, rel, session="e-1"):
        r = run_hook("cac-edit", {"session_id": session, "cwd": self.repo, "hook_event_name": "PreToolUse",
                                  "tool_name": "Edit", "tool_input": {"file_path": os.path.join(self.repo, rel)}}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def test_editing_a_file_brings_the_incidents_whose_test_lives_there(self):
        self.fresh_vocabulary(self.EDIT_INCIDENTS)
        out = self.edit("app/src/pages/servers/ServerProvision.tsx")
        got = json.loads(out)["hookSpecificOutput"]
        self.assertEqual(got["hookEventName"], "PreToolUse")
        self.assertIn("[abierto] verificando para siempre", got["additionalContext"])
        self.assertIn("get_incident inc-3", got["additionalContext"])
        self.assertNotIn("inc-4", got["additionalContext"])
        self.assertNotIn("permissionDecision", got, "el hook no aprueba ediciones")
        self.assertNotIn("t-prueba", out)

    def test_an_incident_already_shown_by_the_prompt_is_not_repeated_on_edit(self):
        self.fresh_vocabulary(self.EDIT_INCIDENTS)
        self.assertIn("inc-4", self.prompt("toca gstd", session="e-2"))
        self.assertEqual(self.edit("app/src-tauri/src/ansible.rs", session="e-2"), "")
        self.assertIn("inc-4", self.edit("app/src-tauri/src/ansible.rs", session="e-3"))

    def test_editing_brings_only_the_incidents_of_the_repo_org(self):
        # El repo es de otra org: los incidentes de org-1 no son suyos.
        self.fresh_vocabulary(self.EDIT_INCIDENTS)
        ANSWERS[self.CONTEXT] = (200, {"space": {"id": "sp-2", "orgId": "org-2"}, "inProgress": []})
        self.assertEqual(self.edit("app/src/pages/servers/ServerProvision.tsx", session="e-5"), "")

    def test_editing_a_file_without_guards_or_outside_the_repo_says_nothing(self):
        # Uno cuyo guardián nombra un fichero de fuera: que no salga dice que
        # se mira el repo, no sólo el nombre.
        self.fresh_vocabulary(self.EDIT_INCIDENTS + [{"id": "inc-5", "title": "fuera", "guards": ["/etc/hosts"]}])
        self.assertEqual(self.edit("app/src/lib/month.ts", session="e-4"), "")
        r = run_hook("cac-edit", {"session_id": "e-4", "cwd": self.repo,
                                  "tool_input": {"file_path": "/etc/hosts"}}, self.env)
        self.assertEqual((r.returncode, r.stdout), (0, ""))
        r = run_hook("cac-edit", {"session_id": "e-4", "cwd": self.repo, "tool_input": {}}, self.env)
        self.assertEqual((r.returncode, r.stdout), (0, ""))


class Wrote(unittest.TestCase):
    """`cac-wrote`: lo que el agente escribe en cac, en una línea para quien
    mira la terminal (command-and-control-316). Roturas que atrapa: callar
    ante una escritura, hablar ante una lectura o un ensayo, mandarlo en
    texto plano (no lo ve la persona) o como contexto del modelo, perder la
    tarea o lo que cambió, y no sacar la ref de una tarea nueva de la
    respuesta del MCP."""

    def run_wrote(self, tool, args, response=None):
        payload = {"hook_event_name": "PostToolUse", "tool_name": tool, "tool_input": args}
        if response is not None:
            payload["tool_response"] = response
        return run_hook("cac-wrote", payload, dict(os.environ)).stdout.strip()

    def test_a_write_leaves_a_visible_line_with_the_task_and_what_changed(self):
        out = self.run_wrote("mcp__cac__update_task", {"id": "proteus-122", "status": "done", "handoff": "Hecho: …"})
        got = json.loads(out)
        self.assertEqual(list(got), ["systemMessage"])
        self.assertIn("proteus-122", got["systemMessage"])
        self.assertIn("estado done", got["systemMessage"])
        self.assertIn("dónde quedó", got["systemMessage"])

    def test_a_new_task_says_its_ref_from_the_answer(self):
        answer = [{"type": "text", "text": json.dumps({"id": "x", "ref": "proteus-301", "title": "t"})}]
        out = json.loads(self.run_wrote("mcp__cac__create_task", {"listId": "l", "title": "Agente A"}, answer))
        self.assertIn("proteus-301", out["systemMessage"])

    def test_a_read_or_a_dry_run_says_nothing(self):
        self.assertEqual(self.run_wrote("mcp__cac__get_task", {"id": "proteus-7"}), "")
        self.assertEqual(self.run_wrote("mcp__cac__search", {"query": "agente"}), "")
        self.assertEqual(self.run_wrote("mcp__cac__update_task", {"id": "proteus-7", "status": "done", "dryRun": True}), "")
        self.assertEqual(self.run_wrote("mcp__claude_ai_Atlassian_MCP__editJiraIssue", {"issueKey": "PROTEUS-7"}), "")
        # Otro MCP con una herramienta del mismo nombre (ClickUp tiene
        # `update_task`): no es cac, aunque el nombre corte igual.
        self.assertEqual(self.run_wrote("mcp__cku__update_task", {"id": "86a1", "status": "done"}), "")

    def test_a_decision_and_a_note_name_what_was_written(self):
        self.assertIn("decisión: Hooks globales", json.loads(self.run_wrote(
            "mcp__cac__record_decision", {"title": "Hooks globales", "body": "…"}))["systemMessage"])
        self.assertIn("nota: crossfire@ es un alias", json.loads(self.run_wrote(
            "mcp__cac__remember", {"text": "crossfire@ es un alias"}))["systemMessage"])


    def test_the_three_settings_register_it_for_every_cac_tool(self):
        # Sin el `.*`, Claude Code compara `mcp__cac` como texto exacto y no
        # casa con ninguna herramienta: el hook no correría nunca, sin error.
        import re
        root = subprocess.run(["git", "-C", HERE, "rev-parse", "--show-toplevel"], capture_output=True, text=True).stdout.strip()
        texts = []
        for rel in (".claude/settings.json", "app/.claude/settings.json", "backend/.claude/settings.json"):
            with open(os.path.join(root, rel), encoding="utf-8") as f:
                texts.append(f.read())
            hooks = json.loads(texts[-1])["hooks"]["PostToolUse"]
            wrote = [e for e in hooks if any(h["command"].endswith('/.claude/hooks/cac-wrote"') for h in e["hooks"])]
            self.assertEqual(len(wrote), 1, rel)
            self.assertTrue(re.fullmatch(wrote[0]["matcher"], "mcp__cac__update_task"), rel)
            self.assertFalse(re.fullmatch(wrote[0]["matcher"], "mcp__claude_ai_Atlassian_MCP__editJiraIssue"), rel)
        self.assertEqual(texts[0], texts[1])
        self.assertEqual(texts[0], texts[2])


class Links(unittest.TestCase):
    """La liga local de una carpeta o un repo con un espacio
    (command-and-control-760)."""

    def test_the_shared_cases_of_which_link_wins(self):
        """Los mismos casos que corre `links.rs` del MCP: si una regla cambia
        en un lado y no en el otro, uno de los dos se pone rojo."""
        with open(os.path.join(HERE, "link_cases.json"), encoding="utf-8") as f:
            table = json.load(f)
        for case in table["cases"]:
            at = {k: case[k] for k in ("dir", "root", "main", "repo", "remote")}
            got = pick_link(table["links"], at)
            self.assertEqual((got or {}).get("spaceId", ""), case["want"], case["name"])
            over = above_link(table["links"], at)
            self.assertEqual((over or {}).get("spaceId", ""), case.get("above", ""), case["name"])


class Places(unittest.TestCase):
    """Cuándo una carpeta puede heredar la liga de arriba: los mismos casos que
    corre `links.rs`, con un git de mentira (command-and-control-760)."""

    def test_the_shared_cases_of_when_a_folder_inherits(self):
        with open(os.path.join(HERE, "link_cases.json"), encoding="utf-8") as f:
            cases = json.load(f)["places"]
        for case in cases:
            with tempfile.TemporaryDirectory() as tmp:
                top = os.path.realpath(tmp)
                for entry in case["make"]:
                    path = os.path.join(top, entry)
                    os.makedirs(os.path.dirname(path.rstrip("/")), exist_ok=True)
                    if entry.endswith("/"):
                        os.makedirs(path, exist_ok=True)
                    else:
                        with open(path, "w") as f:
                            f.write("x")

                def answers(cwd, *args, said=case["git"]):
                    if said is None:
                        return None
                    root = os.path.join(top, said["toplevel"])
                    if args == ("rev-parse", "--show-toplevel"):
                        return root
                    if args == ("rev-parse", "--git-common-dir"):
                        return os.path.join(root, ".git")
                    return said["remotes"] if args == ("remote",) else None

                links = [{"folder": os.path.join(top, case["link"]).rstrip("/"), "spaceId": "s"}]
                at = place(os.path.join(top, case["dir"]), run=answers)
                got = "confirm" if above_link(links, at) else ""
                if pick_link(links, at):
                    got = "own" if case["link"] else "inherit"
                self.assertEqual(got, case["want"], case["name"])


class Unclear(unittest.TestCase):
    """Git que no puede contestar dentro del repo de otra organización, bajo una
    carpeta ligada: las sondas de la revisión."""

    setUpClass = classmethod(lambda cls: Linked.setUpClass.__func__(cls))
    tearDownClass = classmethod(lambda cls: Hooks.tearDownClass.__func__(cls))

    def setUp(self):
        Hooks.setUp(self)
        import shutil
        shutil.rmtree(os.path.join(self.tmp.name, ".cache"), ignore_errors=True)
        for kind, data in (("context?spaceId=s-acme", {"space": {"name": "Acme", "orgId": "o-acme"},
                                                       "inProgress": [{"ref": "acme-3", "title": "Carrito"}]}),
                           ("incidents/?orgId=o-acme", {"incidents": []})):
            ANSWERS["/api/v1/" + kind] = (200, data)
        ANSWERS["/api/v1/context?repo="] = (404, None, "context-repo-not-linked")
        with open(self.links, "w", encoding="utf-8") as f:
            json.dump({"version": 1, "links": [{"folder": os.path.realpath(self.work), "spaceId": "s-acme"}]}, f)

    def other(self, name):
        path = os.path.join(self.work, name)
        if not os.path.exists(path):
            git_repo(path, "feat: algo")
            subprocess.run(["git", "-C", path, "remote", "set-url", "origin", "git@github.com:globex/site.git"], check=True)
        return path

    def bare_folder(self):
        folder = os.path.join(self.work, "trees")
        if not os.path.exists(folder):
            os.makedirs(folder)
            subprocess.run(["git", "clone", "-q", "--bare", self.other("source"), os.path.join(folder, ".bare")], check=True)
            with open(os.path.join(folder, ".git"), "w") as f:
                f.write("gitdir: ./.bare\n")
        return folder

    def nothing_of_the_folder(self, cwd, env=None, hooks=("cac-session", "cac-prompt")):
        for n, hook in enumerate(hooks):
            payload = {"cwd": cwd, "session_id": f"u-{n}-{len(GETS)}", "prompt": "sigue acme-3"}
            r = run_hook(hook, payload, dict(self.env, **(env or {})))
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertNotIn("acme-3 ", r.stdout, f"{hook} en {cwd}")
            self.assertNotIn("Acme (", r.stdout, f"{hook} en {cwd}")
        asked = [g for g in GETS if "s-acme" in g or "o-acme" in g]
        self.assertEqual(asked, [], cwd)

    def path_with(self, git_script):
        folder = tempfile.mkdtemp(dir=self.tmp.name)
        if git_script:
            with open(os.path.join(folder, "git"), "w") as f:
                f.write("#!/bin/sh\n" + git_script + "\n")
            os.chmod(os.path.join(folder, "git"), 0o755)
        return folder

    def test_a_checkout_git_refuses_to_read(self):
        self.nothing_of_the_folder(self.other("site"), {"GIT_TEST_ASSUME_DIFFERENT_OWNER": "1"})

    def test_git_is_not_there(self):
        self.nothing_of_the_folder(self.other("site"), {"PATH": self.path_with("")})

    def test_git_takes_too_long(self):
        slow = self.path_with("exec /bin/sleep 7") + os.pathsep + os.environ["PATH"]
        self.nothing_of_the_folder(self.other("site"), {"PATH": slow}, hooks=("cac-session",))

    def test_a_folder_of_worktrees_and_inside_dot_git(self):
        self.nothing_of_the_folder(self.bare_folder())
        self.nothing_of_the_folder(os.path.join(self.other("site"), ".git"))

    def test_it_says_how_to_confirm(self):
        site = self.other("site")
        out = run_hook("cac-session", {"cwd": site, "session_id": "u-say"},
                       dict(self.env, GIT_TEST_ASSUME_DIFFERENT_OWNER="1")).stdout
        self.assertIn(f"link_space con folder {os.path.realpath(site)}", out)

    def test_a_links_file_edited_into_nonsense_does_not_break_the_hooks(self):
        for link in ({"folder": 5, "spaceId": "s-acme"}, {"folder": "a\0b", "spaceId": "s-acme"},
                     {"folder": self.work, "spaceId": 7}):
            with open(self.links, "w", encoding="utf-8") as f:
                json.dump({"version": 1, "links": [link]}, f)
            for hook in ("cac-session", "cac-prompt"):
                r = run_hook(hook, {"cwd": self.work, "session_id": "u-bad", "prompt": "sigue acme-3"}, self.env)
                self.assertEqual((r.returncode, r.stderr), (0, ""), f"{hook} {link}")


class Linked(unittest.TestCase):
    """Los hooks en el repo de un cliente y en una carpeta que no es un repo,
    ligados en la máquina."""

    UNLINKED = (404, None, "context-repo-not-linked")

    @classmethod
    def setUpClass(cls):
        Hooks.setUpClass.__func__(cls)
        cls.work = os.path.join(cls.tmp.name, "work")
        cls.client = os.path.join(cls.work, "shop")
        git_repo(cls.client, "feat: algo")
        subprocess.run(["git", "-C", cls.client, "remote", "set-url", "origin", "git@github.com:acme/shop.git"], check=True)
        cls.outside = os.path.join(cls.tmp.name, "wt-shop")
        subprocess.run(["git", "-C", cls.client, "worktree", "add", "-q", "--detach", cls.outside], check=True)
        cls.links = os.path.join(cls.tmp.name, "links.json")
        cls.env = dict(cls.env, CAC_LINKS_FILE=cls.links)

    @classmethod
    def tearDownClass(cls):
        Hooks.tearDownClass.__func__(cls)

    def setUp(self):
        Hooks.setUp(self)
        # La carpeta del cliente y, confirmado, su repo (que tiene remoto).
        self.link([{"folder": os.path.realpath(self.work), "spaceId": "s-acme"},
                   {"folder": os.path.realpath(self.client), "spaceId": "s-acme"}])
        import shutil
        shutil.rmtree(os.path.join(self.tmp.name, ".cache"), ignore_errors=True)
        ANSWERS["/api/v1/context?repo=acme%2Fshop"] = self.UNLINKED

    def link(self, links):
        with open(self.links, "w", encoding="utf-8") as f:
            json.dump({"version": 1, "links": links}, f)

    def space(self, tasks=(), name="Acme", space="s-acme", **extra):
        ANSWERS[f"/api/v1/context?spaceId={space}"] = (200, dict({
            "space": {"id": space, "name": name, "key": "acme", "orgName": "Acme Inc", "orgId": "o-acme"},
            "inProgress": list(tasks),
        }, **extra))

    def session(self, cwd):
        r = run_hook("cac-session", {"cwd": cwd, "session_id": "s-1"}, self.env)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def test_the_client_repo_its_worktrees_and_a_plain_folder_show_the_linked_space(self):
        self.space()
        os.makedirs(os.path.join(self.client, "web"), exist_ok=True)
        for cwd in (self.work, self.client, os.path.join(self.client, "web"), self.outside):
            out = self.session(cwd)
            self.assertIn("Acme (acme)", out, cwd)
            self.assertIn("ligad", out.splitlines()[0])
            self.assertIn("cac-work", out, "dice con qué skills empezar")

    def test_a_repo_linked_in_cac_still_wins(self):
        self.space()
        ANSWERS["/api/v1/context?repo=acme%2Fshop"] = (200, {"space": {"name": "Server", "orgName": "x"}, "inProgress": []})
        out = self.session(self.client)
        self.assertIn("cac · Server", out)
        self.assertNotIn("Acme", out)

    def test_a_link_to_a_space_the_token_does_not_see_says_so(self):
        ANSWERS["/api/v1/context?spaceId=s-acme"] = (404, None, "not-found")
        out = self.session(self.work)
        self.assertIn("sin contexto", out)
        self.assertIn("no existe o tu token no lo ve", out)

    def test_a_broken_links_file_is_said_not_swallowed(self):
        with open(self.links, "w") as f:
            f.write("{ esto no")
        out = self.session(self.work)
        self.assertIn("sin contexto", out)
        self.assertIn(self.links, out)

    def test_thirty_tasks_fit_and_the_ones_of_the_open_repo_come_first(self):
        long = "palabra " * 60
        tasks = [{"ref": f"acme-{n}", "title": long, "assignees": ["ana"], "listId": "l-other",
                  "handoff": long, "handoffBy": "Ana", "handoffAt": "2026-12-01T00:00:00Z"} for n in range(30)]
        tasks[27]["listId"] = "l-shop"
        tasks[28]["title"] = "Arreglar el carrito de shop"
        traps = [{"id": f"i{n}", "title": long, "areas": ["k8s"]} for n in range(9)]
        self.space(tasks, nodes=[{"id": "l-shop", "name": "Shop", "path": "Acme › Shop"},
                                 {"id": "l-other", "name": "Otra", "path": "Acme › Otra"}])
        ANSWERS["/api/v1/incidents/?spaceId=s-acme"] = (200, {"incidents": traps})
        out = self.session(self.client)
        summary = out.split("\nTu sesión en cac")[0]
        self.assertLessEqual(len(summary), 5200, len(summary))
        listed = [line.split()[1] for line in out.splitlines() if line.startswith("- acme-")]
        self.assertEqual(listed[:2], ["acme-27", "acme-28"], out)
        self.assertIn(f"y {30 - len(listed)} más", out)

    def test_a_prompt_and_an_edit_use_the_link(self):
        task = {"id": "t1", "ref": "acme-3", "title": "Carrito", "handoff": "Falta probar.", "handoffBy": "Ana"}
        self.space([task])
        ANSWERS["/api/v1/incidents/?orgId=o-acme"] = (200, {"incidents": [
            {"id": "i-guard", "title": "Se duplicó el cobro", "status": "open", "areas": ["cobros"], "guards": ["cart.test.ts"]},
        ]})
        r = run_hook("cac-prompt", {"cwd": self.work, "session_id": "p-1", "prompt": "sigue acme-3"}, self.env)
        self.assertIn("Falta probar.", r.stdout, r.stderr)
        for n, path in enumerate((os.path.join(self.client, "cart.ts"), os.path.join(self.work, "new-dir", "cart.ts"))):
            r = run_hook("cac-edit", {"cwd": self.work, "session_id": f"e-{n}", "tool_input": {"file_path": path}}, self.env)
            self.assertIn("i-guard", r.stdout, f"{path}: {r.stderr}")
        # Una sesión abierta fuera de todo lo ligado: manda el fichero que edita.
        r = run_hook("cac-edit", {"cwd": self.tmp.name, "session_id": "e-far",
                                  "tool_input": {"file_path": os.path.join(self.client, "cart.ts")}}, self.env)
        self.assertIn("i-guard", r.stdout, r.stderr)

    def test_linking_takes_effect_without_waiting_for_the_cache(self):
        self.link([])
        self.space([{"id": "t1", "ref": "acme-3", "title": "Carrito"}])
        payload = {"cwd": self.work, "session_id": "p-2", "prompt": "sigue acme-3"}
        self.assertEqual(run_hook("cac-prompt", payload, self.env).stdout, "")
        self.link([{"folder": os.path.realpath(self.work), "spaceId": "s-acme"}])
        self.assertIn("acme-3", run_hook("cac-prompt", payload, self.env).stdout)

    def test_a_repo_under_a_linked_folder_is_not_given_its_space_until_confirmed(self):
        """Dos organizaciones: la carpeta es de una y dentro hay un repo de la
        otra, sin atar en cac."""
        self.space([{"ref": "acme-3", "title": "Carrito"}])
        other = os.path.join(self.work, "globex")
        git_repo(other, "feat: algo")
        subprocess.run(["git", "-C", other, "remote", "set-url", "origin", "git@github.com:globex/site.git"], check=True)
        ANSWERS["/api/v1/context?repo=globex%2Fsite"] = self.UNLINKED
        self.link([{"folder": os.path.realpath(self.work), "spaceId": "s-acme", "spaceName": "Acme"}])
        out = self.session(other)
        self.assertNotIn("acme-3", out)
        self.assertNotIn("/api/v1/context?spaceId=s-acme", " ".join(GETS))
        self.assertIn("Acme", out)
        self.assertIn(f"link_space con folder {os.path.realpath(other)}", out)
        r = run_hook("cac-prompt", {"cwd": other, "session_id": "p-9", "prompt": "sigue acme-3"}, self.env)
        self.assertEqual(r.stdout, "", r.stderr)

    def test_the_cache_tells_links_apart(self):
        payload = lambda n, ref: {"cwd": self.work, "session_id": n, "prompt": f"sigue {ref}"}
        self.space([{"ref": "acme-3", "title": "Carrito"}])
        self.assertIn("acme-3", run_hook("cac-prompt", payload("c-1", "acme-3"), self.env).stdout)
        self.space([{"ref": "other-4", "title": "Otra"}], space="s-other")
        self.link([{"folder": os.path.realpath(self.work), "spaceId": "s-other"}])
        self.assertIn("other-4", run_hook("cac-prompt", payload("c-2", "other-4"), self.env).stdout)

    def test_the_cache_tells_accounts_apart(self):
        self.space([{"ref": "acme-3", "title": "Carrito"}])
        ANSWERS["/api/v1/incidents/?orgId=o-acme"] = (200, {"incidents": [
            {"id": "i-one", "title": "Del primero", "status": "open", "areas": ["cobros"]}]})
        payload = {"cwd": self.work, "session_id": "a-1", "prompt": "sigue acme-3 cobros"}
        self.assertIn("i-one", run_hook("cac-prompt", payload, self.env).stdout)
        second = os.path.join(self.tmp.name, "cfg-two")
        os.makedirs(second, exist_ok=True)
        with open(os.path.join(second, ".claude.json"), "w") as f:
            json.dump({"mcpServers": {"cac": {"env": {"CAC_URL": self.url, "CAC_TOKEN": "t-dos"}}}}, f)
        ANSWERS.clear()
        ANSWERS["/api/v1/context?repo=acme%2Fshop"] = self.UNLINKED
        self.space([{"ref": "acme-9", "title": "Lo del segundo"}])
        payload = {"cwd": self.work, "session_id": "a-2", "prompt": "sigue acme-3 acme-9 cobros"}
        out = run_hook("cac-prompt", payload, dict(self.env, CLAUDE_CONFIG_DIR=second)).stdout
        self.assertIn("acme-9", out)
        self.assertNotIn("Carrito", out)
        self.assertNotIn("i-one", out)

    def test_stop_asks_the_handoff_in_a_linked_folder_that_is_no_repo(self):
        ANSWERS["/api/v1/auth/me"] = (200, {"username": "ana"})
        self.space([{"ref": "acme-3", "title": "Carrito", "assignees": ["ana"], "updatedAt": "2999-01-01T00:00:00Z"}])
        self.session(self.work)
        r = run_hook("cac-handoff", {"cwd": self.work, "session_id": "s-1"}, self.env)
        self.assertIn("acme-3", r.stdout, r.stderr)


class Guards(unittest.TestCase):
    """El casado de un fichero con los guardianes, sin cac (cac_hooks.guards_for)."""

    def ids(self, rel, guards, go_tests=None):
        found = [{"id": f"i{n}", "guards": g} for n, g in enumerate(guards)]
        return [inc["id"] for inc, _ in guards_for(rel, found, go_tests)]

    def test_a_component_matches_the_test_of_the_same_name(self):
        g = [["app/src/pages/servers/ServerProvision.test.tsx «correr una autorizada»"]]
        self.assertEqual(self.ids("app/src/pages/servers/ServerProvision.tsx", g), ["i0"])
        self.assertEqual(self.ids("app/src/pages/servers/ServerProvision.test.tsx", g), ["i0"])

    def test_a_guard_named_by_its_file_alone_matches(self):
        self.assertEqual(self.ids("app/src/pages/servers/ServerConfig.tsx", [["ServerConfig.test.tsx («aplicar es ensayar»)"]]), ["i0"])

    def test_rust_matches_by_module_not_by_a_word_inside(self):
        g = [["ansible::tests::cert_manager_can_clean_its_cloudflare_challenge"],
             ["ansible::tests::every_host_is_reachable"]]
        self.assertEqual(self.ids("app/src-tauri/src/ansible.rs", g), ["i0", "i1"])
        self.assertEqual(self.ids("app/src-tauri/src/host.rs", g), [], "«host» dentro de un nombre no es host.rs")

    def test_go_matches_by_package_and_by_the_file_of_the_test(self):
        g = [["service.TestTheListAndTheMapCarryTheGuards"], ["repository.TestNadieResuelveElNombreASuAire"]]
        tests = {"TestTheListAndTheMapCarryTheGuards": "backend/internal/core/service/incident_test.go"}
        self.assertEqual(self.ids("backend/internal/core/service/incident.go", g, tests), ["i0"])
        self.assertEqual(self.ids("backend/internal/core/service/task.go", g, tests), [],
                         "otra prueba del paquete no es de este fichero")
        self.assertEqual(self.ids("backend/internal/core/service/task.go", g), ["i0"], "sin el mapa, el paquete basta")
        self.assertEqual(self.ids("backend/internal/core/service/incident_test.go", g, tests), ["i0"],
                         "editar el fichero de la prueba también la trae")

    def test_a_go_file_named_by_its_name_matches(self):
        self.assertEqual(self.ids("backend/internal/core/service/incident_test.go",
                                  [["incident_test.go (TestTheListAndTheMapCarryTheGuards)"]]), ["i0"])

    def test_the_go_index_finds_each_test_in_its_file(self):
        # Sobre este mismo repo: la prueba de la que depende el casado en Go.
        root = os.path.dirname(os.path.dirname(HERE))
        idx = go_test_index(root, "backend/internal/core/service")
        self.assertEqual(idx.get("TestTheListAndTheMapCarryTheGuards"), "backend/internal/core/service/incident_test.go")

    def test_an_incident_with_two_matching_guards_comes_once(self):
        g = [["ansible::tests::a", "ansible::tests::b"]]
        self.assertEqual(self.ids("app/src-tauri/src/ansible.rs", g), ["i0"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
