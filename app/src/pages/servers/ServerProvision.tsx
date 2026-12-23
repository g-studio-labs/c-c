import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { homeDir } from "@tauri-apps/api/path";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { toast } from "sonner";
import { FolderOpen, ListOrdered, Loader2, Play, Square } from "lucide-react";
import { useT } from "@/lib/i18n";
import { api } from "@/lib/api";
import { finalStatus, logTail, playRecap } from "@/lib/ansible";
import { prefsOf, useProvisionStore } from "@/store/provision.store";
import { useConfirm } from "@/components/ConfirmDialog";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { PasswordInput } from "@/components/ui/password-input";
import type { APIResponse } from "@/types/auth";
import type { AnsibleEvent, AnsibleManifest, AnsibleTools, InventoryHost, ProvisioningRun } from "@/types/ansible";
import type { EffectiveConfig, PlanGaps, ProvisioningRequest, StartedRun } from "@/types/server-config";
import { useServerContext } from "./ServerLayout";
import ServerConfigPanel from "./ServerConfigPanel";
import ProvisioningRequests from "@/components/servers/ProvisioningRequests";
import { useOrgsStore } from "@/store/orgs.store";
import PageGuide from "@/components/guide/PageGuide";
import PackageSource, { usePackageVersions } from "@/components/servers/PackageSource";
import { usePackageManifest } from "@/components/servers/package-manifest";
import { enginePhrase } from "@/lib/engine-errors";
import { provisionGuide } from "@/components/servers/provision-guide";
import { HistoryRow, PlaybookPicker, RunOutput } from "@/components/servers/provision-pieces";
import type { PackageVersion, PinnedPackage } from "@/types/provisioning-package";
import { useIsMobile } from "@/hooks/use-mobile";
import { useAuthStore } from "@/store/auth.store";
import Picker from "@/components/ui/picker";

const NADA: never[] = [];

/**
 * La ejecución que corre en **esta** carga de la página. Fuera del componente
 * a propósito: cambiar de pestaña lo desmonta, y una marca dentro volvería a
 * cero y haría pasar por huérfana una ejecución viva. Sólo una recarga la
 * pierde, que es justo cuando la ejecución sí se queda sin nadie.
 */
export const live: { backendRunId: string | null } = { backendRunId: null };

/** Cómo acabó algo que se lanzó: su estado, su código y su salida (tachada). */
/** La carpeta desde la que se corre, y cómo soltarla. */
type Source = { dir: string; project: string; manifest: AnsibleManifest; release: () => Promise<void> };
type Ended = { status: "succeeded" | "failed" | "cancelled"; code: number | null; lines: string[] };

const projectName = (dir: string) => dir.split("/").filter(Boolean).pop() ?? "";


/** Las variables extra escritas a mano, una `nombre=valor` por línea. */
export function parseExtraVars(text: string): { vars: { name: string; value: string }[]; bad: string[] } {
  const vars: { name: string; value: string }[] = [];
  const bad: string[] = [];
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    const i = line.indexOf("=");
    const name = i > 0 ? line.slice(0, i).trim() : "";
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) bad.push(line);
    else vars.push({ name, value: line.slice(i + 1) });
  }
  return { vars, bad };
}

/**
 * Aplicar un playbook de Ansible a este servidor, desde esta máquina.
 *
 * Corre aquí y no en cac: las llaves ssh las da el agente de 1Password y los
 * secretos se leen con `op` en Rust, sin pasar por la pantalla. cac apunta
 * quién lo corrió, contra qué, con qué variables (sólo los nombres) y cómo
 * acabó, para que el resto del equipo lo vea.
 */
export default function ServerProvision() {
  const { t } = useT();
  const confirm = useConfirm();
  const { server } = useServerContext();
  const prefs = useProvisionStore((s) => prefsOf(s, server.id));
  const inFlight = useProvisionStore((s) => s.inFlight);
  const lines = useProvisionStore((s) => s.lines);
  const history = useProvisionStore((s) => s.history[server.id] ?? NADA);
  const { setPrefs, start, attach, push, finished, loadHistory, closeOrphan } = useProvisionStore.getState();
  // Aprobar una petición es de admin, como guardar la config (el backend lo
  // vuelve a exigir, y además en persona).
  const isAdmin = useOrgsStore((s) => s.orgs.find((o) => o.id === server.orgId)?.role === "admin");
  const superadmin = useAuthStore((s) => !!s.session?.superadmin);

  const [tools, setTools] = useState<AnsibleTools | null>(null);
  const [manifest, setManifest] = useState<AnsibleManifest | null>(null);
  const [manifestError, setManifestError] = useState<string | null>(null);
  const [hosts, setHosts] = useState<InventoryHost[]>([]);
  const [values, setValues] = useState<Record<string, string>>({});
  const [extra, setExtra] = useState("");
  const [becomePw, setBecomePw] = useState("");
  const [starting, setStarting] = useState(false);
  const [effective, setEffective] = useState<EffectiveConfig | null>(null);
  const [gaps, setGaps] = useState<PlanGaps | null>(null);
  const [openRun, setOpenRun] = useState<string | null>(null);
  // Sube para que la bandeja relea tras un ensayo o una ejecución.
  const [requestsKey, setRequestsKey] = useState(0);
  const log = useRef<HTMLPreElement>(null);
  // Si quien mira está al final de la salida, la salida le sigue; si subió a
  // leer algo, se queda donde está.
  const following = useRef(true);
  const phone = useIsMobile();
  // Lo escrito en el campo de la carpeta, hasta que se da por bueno.
  const [dirDraft, setDirDraft] = useState<string | null>(null);

  // Algo que quedó a medias de antes (la app se cerró o se recargó).
  useEffect(() => {
    const f = useProvisionStore.getState().inFlight;
    if (f && f.backendRunId !== live.backendRunId) void closeOrphan().then(() => loadHistory(server.id));
  }, [server.id, closeOrphan, loadHistory]);

  useEffect(() => {
    void loadHistory(server.id).catch(() => {});
  }, [server.id, loadHistory]);

  // La config del servidor en cac, ya combinada con su plantilla: con lo que
  // corre un manifiesto v2.
  const loadEffective = useCallback(async () => {
    const res = await api.get<APIResponse<EffectiveConfig>>(`/api/v1/servers/${server.id}/config/effective`, true).catch(() => null);
    // Un backend de antes de la config en cac no tiene la ruta: sin efectiva.
    const d = res?.data;
    setEffective(d && typeof d === "object" && !Array.isArray(d) && "connection" in d ? d : null);
  }, [server.id]);

  useEffect(() => {
    void loadEffective();
  }, [loadEffective]);

  const loadProject = useCallback(async (dir: string) => {
    setManifest(null);
    setManifestError(null);
    setHosts([]);
    if (!dir) return;
    try {
      const m = await invoke<AnsibleManifest>("ansible_manifest", { projectDir: dir });
      setManifest(m);
      setTools(await invoke<AnsibleTools>("ansible_tools", { projectDir: dir, venv: m.venv ?? null }));
      if (m.inventory) {
        setHosts(
          await invoke<InventoryHost[]>("ansible_inventory", { projectDir: dir, inventory: m.inventory, venv: m.venv ?? null }).catch(
            () => [],
          ),
        );
      }
    } catch (e) {
      setManifestError(enginePhrase(e));
    }
  }, []);

  // Con un paquete fijado, la carpeta de esta máquina no cuenta.
  const pinned = effective?.package ?? null;
  const folder = pinned ? "" : prefs.projectDir;
  useEffect(() => {
    void loadProject(folder);
  }, [folder, loadProject]);
  // Con paquete no hay carpeta que diga si aquí se puede correr Ansible.
  const fromPackage = !!pinned;
  useEffect(() => {
    if (!fromPackage) return;
    void invoke<AnsibleTools>("ansible_tools", { projectDir: "", venv: null })
      .then(setTools)
      .catch(() => {});
  }, [fromPackage]);
  const [versionsAttempt, setVersionsAttempt] = useState(0);
  const { versions, failed: versionsFailed } = usePackageVersions(server.orgId, pinned?.id ?? "", versionsAttempt);
  const packagePlaybooks = versions?.find((v) => v.seq === pinned?.seq)?.playbooks ?? [];
  const packagePlaybook = packagePlaybooks.find((p) => p.id === prefs.playbookId) ?? packagePlaybooks[0];
  const declared = usePackageManifest(server.orgId, pinned);
  const [packageGaps, setPackageGaps] = useState<Record<string, PlanGaps> | null>(null);
  useEffect(() => {
    setPackageGaps(null);
    const manifest = declared.manifest;
    if (!manifest || !effective) return;
    let alive = true;
    void Promise.all(
      manifest.playbooks.map(async (p) => [p.id, await invoke<PlanGaps>("package_plan_gaps", { manifest, playbookId: p.id, effective })] as const),
    )
      .then((all) => alive && setPackageGaps(Object.fromEntries(all)))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [declared.manifest, effective]);
  // Bajar el paquete e instalar lo suyo tarda: se dice y se puede dejar.
  const [preparing, setPreparing] = useState(false);
  const leave = useRef<(() => void) | null>(null);

  // Sólo se desplaza el cuadro de la salida. Con `scrollIntoView` se
  // desplazaba también la página para enseñarlo, y durante una ejecución cada
  // línea te subía arriba (jose, 2-nov-2026).
  useEffect(() => {
    const el = log.current;
    if (el && following.current) el.scrollTop = el.scrollHeight;
  }, [lines.length]);

  const playbook = manifest?.playbooks.find((p) => p.id === prefs.playbookId) ?? manifest?.playbooks[0];
  const v2 = manifest?.version === 2;

  // Qué le falta a la config para este playbook. Lo calcula Rust, con la
  // misma receta con la que correrá.
  useEffect(() => {
    setGaps(null);
    if (!v2 || !playbook || !effective) return;
    let alive = true;
    invoke<PlanGaps>("ansible_plan_gaps", { projectDir: prefs.projectDir, playbookId: playbook.id, effective })
      .then((g) => alive && setGaps(g))
      .catch(() => alive && setGaps(null));
    return () => {
      alive = false;
    };
  }, [v2, playbook, effective, prefs.projectDir]);
  const groups = useMemo(() => [...new Set(hosts.flatMap((h) => h.groups))].sort(), [hosts]);
  const extraParsed = parseExtraVars(extra);
  const missing = (playbook?.vars ?? []).filter((v) => v.required && !v.from && !values[v.name]?.trim());
  const needsBecomePw = !!playbook?.become && !playbook.becomePasswordRef;
  const busy = !!inFlight || starting;
  /** Por qué no se puede correr nada todavía, o vacío. Un botón apagado siempre lo dice. */
  const hostBlock = busy
    ? t("common:provision.why.busy")
    : tools && !tools.platformSupported
      ? tools.reason
      : !tools?.ansiblePlaybook
        ? t("common:provision.why.noAnsible")
        : "";
  const runBlock = !playbook
    ? t("common:provision.why.noPlaybook")
    : hostBlock ||
      (v2
        ? !effective
          ? t("common:provision.why.noConfig")
          : !gaps
            ? t("common:provision.why.checking")
            : gaps.vars.length || gaps.secrets.length
              ? t("common:provision.why.missing")
              : ""
        : missing.length
          ? t("common:provision.why.vars", { names: missing.map((v) => v.name).join(", ") })
          : extraParsed.bad.length
            ? t("common:provision.why.extra")
            : needsBecomePw && !becomePw
              ? t("common:provision.why.sudo")
              : "");
  const canRun = !runBlock;
  // Un paquete trae su Ansible: sólo pide una plataforma que lo corra.
  const packageHostBlock = busy ? t("common:provision.why.busy") : tools && !tools.platformSupported ? tools.reason : "";
  const loadingVersions = !!pinned && !versions && !versionsFailed;
  /** Qué obligatorias faltan para esos playbooks, dichas por nombre. */
  const missingFor = (ids: string[]) => {
    const names = (key: "vars" | "secrets") => [...new Set(ids.flatMap((id) => packageGaps?.[id]?.[key] ?? []))].join(", ");
    return [
      names("vars") && t("common:provision.missingVars", { names: names("vars") }),
      names("secrets") && t("common:provision.missingSecrets", { names: names("secrets") }),
    ]
      .filter(Boolean)
      .join(" ");
  };
  const packageReady = (ids: string[]) =>
    packageHostBlock ||
    (declared.failed
      ? t("common:provisionSource.manifestFailed")
      : missingFor(ids) ||
        (!effective || effective.configSeq < 1 ? t("common:provision.why.noConfig") : !packageGaps ? t("common:provision.why.checking") : ""));
  const packageBlock = loadingVersions
    ? t("common:provisionSource.loadingVersions")
    : !packagePlaybook
      ? t("common:provisionSource.noPlaybooks")
      : packageReady([packagePlaybook.id]);
  const template = effective?.playbooks ?? [];
  const templateBlock = effective && effective.missing.length > 0 ? t("common:provision.why.missing") : hostBlock;
  const canEdit = superadmin || isAdmin;
  // Un ensayo no abre ejecución en cac: no está «aplicando» nada.
  const runningLabel = inFlight && !inFlight.backendRunId ? "common:provision.rehearsing" : "common:provision.running";
  const guide = provisionGuide(t, phone);

  const commitFolder = () => {
    if (dirDraft === null) return;
    const save = (dir: string) => {
      if (dir !== prefs.projectDir) setPrefs(server.id, { projectDir: dir, playbookId: "" });
      setDirDraft(null);
    };
    const typed = dirDraft.trim();
    if (!typed.startsWith("~/")) return save(typed);
    // Rust no expande `~`, y es lo que propone el propio campo.
    void homeDir().then((home) => save(`${home.replace(/\/$/, "")}/${typed.slice(2)}`), () => save(typed));
  };

  const pickFolder = async () => {
    // Sin carpeta recordada, la de casa: sin `defaultPath`, GTK abre en el
    // directorio del proceso, que en la AppImage es su montaje en /tmp.
    const start = prefs.projectDir || (await homeDir().catch(() => undefined));
    const dir = await openDialog({ directory: true, multiple: false, defaultPath: start }).catch(() => null);
    if (typeof dir !== "string") return;
    setDirDraft(null);
    setPrefs(server.id, { projectDir: dir, playbookId: "" });
  };

  /**
   * Una ejecución, de principio a fin: se abre en cac, se lanza en Rust, se va
   * pintando la salida y se cierra en cac al acabar. Contesta en cuanto Rust
   * la lanzó (o falló al lanzarla); `ended` dice cómo acabó.
   *
   * «En marcha» se apunta **antes** de lanzar: un playbook que falla en el
   * acto avisa de que acabó antes de que Rust conteste, y apuntarlo después lo
   * dejaba «aplicando» para siempre y borraba la salida que ya había llegado.
   */
  const execute = async (
    startBody: Record<string, unknown> | null,
    launch: (channel: Channel<AnsibleEvent>) => Promise<string>,
  ): Promise<{ ended: Promise<Ended> }> => {
    // Sin cuerpo es un ensayo: no cambia nada, así que no se abre ejecución
    // en cac (lo que queda es la petición con su ensayo).
    let backendRunId = "";
    if (startBody) {
      const res = await api.post<APIResponse<ProvisioningRun>>(`/api/v1/servers/${server.id}/provisioning-runs`, startBody, true);
      if (!res?.success || !res.data) throw new Error(res?.error ?? "provisioning-runs");
      backendRunId = res.data.id;
    }
    live.backendRunId = backendRunId;
    start({ serverId: server.id, runId: "", backendRunId });

    let settle: (e: Ended) => void = () => {};
    const ended = new Promise<Ended>((r) => (settle = r));
    const channel = new Channel<AnsibleEvent>();
    let buffer: string[] = [];
    const flush = () => {
      if (buffer.length) push(buffer);
      buffer = [];
    };
    const timer = setInterval(flush, 150);
    channel.onmessage = (ev) => {
      if (ev.event === "line") {
        buffer.push(ev.data.text);
        return;
      }
      clearInterval(timer);
      flush();
      live.backendRunId = null;
      const all = useProvisionStore.getState().lines;
      const status = finalStatus(ev.data.code, ev.data.cancelled);
      finished();
      if (!backendRunId) {
        settle({ status, code: ev.data.code, lines: all });
        return;
      }
      if (status === "succeeded") toast.success(t("common:provision.done"));
      else if (status === "failed") toast.error(t("common:provision.failed", { code: ev.data.code ?? "?" }));
      // `ended` espera a que cac haya cerrado la ejecución: cerrarla es lo que
      // pasa la petición a «verificando», y la verificación que arranca justo
      // después la necesita ahí. Contestando antes, las dos peticiones se
      // cruzaban, la verificación llegaba primero (409) y la petición se
      // quedaba «verificando» sin verificación (jose, 2-nov-2026, swarm y k8s).
      void api
        .patch(
          `/api/v1/servers/${server.id}/provisioning-runs/${backendRunId}`,
          { status, exitCode: ev.data.code, summary: playRecap(all), logTail: logTail(all) },
          true,
        )
        .catch(() => {})
        .finally(() => {
          void loadHistory(server.id);
          settle({ status, code: ev.data.code, lines: all });
        });
    };

    const runId = await launch(channel).catch(async (e) => {
      clearInterval(timer);
      live.backendRunId = null;
      finished();
      if (backendRunId) {
        // Rust no llegó a lanzar Ansible (1Password no contestó, el venv…):
        // el servidor no se tocó. Se dice (`notStarted`) para que cac devuelva
        // la petición a «aprobada» con su misma autorización, en vez de
        // gastarla y obligar a ensayar y aprobar otra vez (jose, 3-nov-2026).
        await api
          .patch(
            `/api/v1/servers/${server.id}/provisioning-runs/${backendRunId}`,
            { status: "failed", summary: String(e), logTail: "", notStarted: true },
            true,
          )
          .catch(() => {});
        void loadHistory(server.id);
      }
      throw e;
    });
    attach(backendRunId, runId);
    return { ended };
  };

  const run = async () => {
    if (!playbook || !manifest) return;
    if (v2) return rehearse([playbook.id]);
    const varNames = [...playbook.vars.map((v) => v.name), ...extraParsed.vars.map((v) => v.name)];
    const ok = await confirm({
      title: t("common:provision.confirmTitle", { playbook: playbook.name, server: server.name }),
      description: t("common:provision.confirmBody", {
        file: playbook.file,
        target: prefs.limit || t("common:provision.allHosts"),
        vars: varNames.length ? varNames.join(", ") : "—",
      }),
      confirmText: t("common:provision.run"),
    });
    if (!ok) return;

    setStarting(true);
    try {
      await execute(
        { kind: "playbook", project: projectName(prefs.projectDir), playbook: playbook.file, target: prefs.limit, varNames },
        (channel) =>
          invoke<string>("ansible_run", {
            spec: {
              projectDir: prefs.projectDir,
              venv: manifest.venv ?? null,
              playbook: playbook.file,
              inventory: manifest.inventory,
              limit: prefs.limit || null,
              vars: [
                ...playbook.vars.map((v) => ({ name: v.name, from: v.from ?? null, value: v.from ? null : values[v.name] ?? null, secret: v.secret })),
                ...extraParsed.vars.map((v) => ({ name: v.name, value: v.value, from: null, secret: false })),
              ],
              becomePassword: needsBecomePw ? becomePw : null,
              becomePasswordRef: playbook.becomePasswordRef ?? null,
            },
            onEvent: channel,
          }),
      );
      // La contraseña de sudo no se queda en pantalla más de lo necesario.
      setBecomePw("");
    } catch (e) {
      toast.error(enginePhrase(e));
    } finally {
      setStarting(false);
    }
  };

  /**
   * Manifiesto v2: el protocolo, también en persona (jose, 1-nov: «un
   * simulacro siempre»). Aplicar es **ensayar y pedir**: por cada playbook se
   * abre una petición, se corre su ensayo (`--check --diff`, no cambia nada)
   * y cac lo evalúa con sus banderas. Lo aprueba un admin en la bandeja, y se
   * corre con `runGrant`. Es el mismo camino que `cac provision request`.
   *
   * La plantilla se ensaya en orden y para en el primer ensayo que falla: el
   * de una etapa puede fallar porque la anterior aún no está aplicada, y eso
   * también se dice.
   */
  const rehearse = async (ids: string[]) => {
    if (!effective || ids.length === 0 || (!pinned && !manifest)) return;
    const known = pinned ? packagePlaybooks : manifest!.playbooks;
    const names = ids.map((id) => known.find((p) => p.id === id)?.name ?? id);
    const body = t("common:provision.rehearseBody", { seq: effective.configSeq, files: ids.join(" → ") });
    const ok = await confirm({
      title: t("common:provision.rehearseTitle", { playbook: names.join(" → "), server: server.name }),
      description: pinned ? [body, ...packageNotice(versions?.find((v) => v.seq === pinned.seq)?.source)].join(" ") : body,
      confirmText: t("common:provision.rehearse"),
    });
    if (!ok) return;
    setStarting(true);
    let source: Source | null = null;
    try {
      source = await openSource(pinned, manifest);
      const { dir } = source;
      for (const id of ids) {
        const pb = source.manifest.playbooks.find((p) => p.id === id);
        if (!pb) throw new Error(id);
        if (!pb.risk) throw new Error(t("common:provision.noRisk", { id }));
        // Con paquete los huecos sólo se saben con la copia delante, y se
        // miran antes de abrir la petición.
        if (pinned) await requireComplete(dir, id, effective);
        const res = await api.post<APIResponse<ProvisioningRequest>>(
          `/api/v1/servers/${server.id}/provisioning-requests`,
          {
            playbook: id,
            project: source.project,
            risk: pb.risk,
            verify: pb.verify ?? "",
            rollback: pb.rollback ?? "",
            configSeq: effective.configSeq,
            reason: "",
          },
          true,
        );
        if (!res?.success || !res.data) throw new Error(res?.error ?? "provisioning-requests");
        const checkPath = `/api/v1/servers/${server.id}/provisioning-requests/${res.data.id}/check`;
        const { ended } = await execute(null, (channel) =>
          invoke<StartedRun>("ansible_run_with_config", {
            projectDir: dir,
            playbookId: id,
            effective,
            check: true,
            onEvent: channel,
          }).then((r) => r.runId),
        ).catch(async (e) => {
          // El ensayo no llegó a arrancar (un secreto que no se lee, Ansible
          // que no está): la petición ya está abierta y, sin su ensayo, se
          // quedaba «ensayando» hasta caducar. Se cierra como ensayo fallido,
          // con el porqué, y no se puede aprobar sin reconocerlo.
          const report = await invoke<unknown>("ansible_check_report", { lines: [String(e instanceof Error ? e.message : e)], exitCode: -1 }).catch(() => null);
          if (report) await api.put(checkPath, pinned ? { ...(report as object), packageHash: pinned.hash } : report, true).catch(() => {});
          throw e;
        });
        const { status, code, lines: out } = await ended;
        if (status === "cancelled") throw new Error(t("common:provision.rehearseCancelled"));
        const report = await invoke<Record<string, unknown>>("ansible_check_report", { lines: out, exitCode: code ?? -1 });
        await api.put(checkPath, pinned ? { ...report, packageHash: pinned.hash } : report, true);
        setRequestsKey((k) => k + 1);
        if (code !== 0) break;
      }
      toast.success(t("common:provision.rehearsed"));
    } catch (e) {
      toast.error(enginePhrase(e));
    } finally {
      await source?.release();
      setStarting(false);
      setRequestsKey((k) => k + 1);
    }
  };

  const packageNotice = (source?: string) => [
    t("common:provisionSource.prepares"),
    ...(source === "mcp" ? [t("common:provisionSource.byToken")] : []),
  ];

  /**
   * De dónde se corre: la carpeta de esta máquina o una copia comprobada del
   * paquete, que se borra al soltarla (como `cac-mcp provision`).
   */
  const openSource = async (from: PinnedPackage | null, folderManifest: AnsibleManifest | null): Promise<Source> => {
    if (!from) {
      if (!folderManifest) throw new Error(t("common:provision.why.noPlaybook"));
      return { dir: prefs.projectDir, project: projectName(prefs.projectDir), manifest: folderManifest, release: async () => {} };
    }
    setPreparing(true);
    const prepared = invoke<string>("package_prepare", { orgId: server.orgId, packageId: from.id, seq: from.seq, hash: from.hash });
    const left = new Promise<never>((_, reject) => {
      leave.current = () => reject(new Error(t("common:provisionSource.prepareCancelled")));
    });
    const dir = await Promise.race([prepared, left])
      .catch((e) => {
        // Si se dejó a medias, la copia se borra cuando llegue.
        void prepared.then((late) => invoke("package_release", { dir: late }), () => {});
        throw e;
      })
      .finally(() => {
        leave.current = null;
        setPreparing(false);
      });
    const release = async () => {
      await invoke("package_release", { dir }).catch(() => {});
    };
    try {
      return { dir, project: from.name, manifest: await invoke<AnsibleManifest>("ansible_manifest", { projectDir: dir }), release };
    } catch (e) {
      await release();
      throw e;
    }
  };

  const requireComplete = async (dir: string, playbookId: string, config: EffectiveConfig) => {
    const found = await invoke<PlanGaps>("ansible_plan_gaps", { projectDir: dir, playbookId, effective: config });
    if (found.vars.length) throw new Error(t("common:provision.missingVars", { names: found.vars.join(", ") }));
    if (found.secrets.length) throw new Error(t("common:provision.missingSecrets", { names: found.secrets.join(", ") }));
  };

  /**
   * Corre una petición autorizada: gasta la autorización (el backend comprueba
   * playbook, versión y caducidad) y, si acaba bien, corre su verificación. El
   * riesgo aprobado tiene que seguir siendo el del manifiesto; si cambió, se
   * pide otra vez (como `cac provision run --grant`).
   */
  const runGrant = async (req: ProvisioningRequest) => {
    // La config con la que se aprobó dice de dónde se corre: carpeta o paquete.
    const eff = await api.get<APIResponse<EffectiveConfig>>(`/api/v1/servers/${server.id}/config/effective?seq=${req.configSeq}`, true).catch(() => null);
    const at = eff?.data;
    if (!at) {
      toast.error(eff?.error ?? "config/effective");
      return;
    }
    const from = at.package ?? null;
    let activeManifest = manifest;
    let playbooks: { id: string; name: string; risk?: string | null }[] = activeManifest?.playbooks ?? [];
    let publishedBy: string | undefined;
    if (from) {
      if (req.packageHash !== from.hash) {
        toast.error(t("common:provisionSource.approvedOther"));
        return;
      }
      const version = await api
        .get<APIResponse<PackageVersion>>(`/api/v1/organizations/${server.orgId}/provisioning-packages/${from.id}/versions/${from.seq}`, true)
        .catch(() => null);
      playbooks = version?.data?.playbooks ?? [];
      publishedBy = version?.data?.source;
    } else if (!activeManifest) {
      toast.error(t("common:provision.why.noPlaybook"));
      return;
    }
    let pb = playbooks.find((p) => p.id === req.playbook);
    if (!pb && !from && prefs.projectDir) {
      // The manifest in memory may predate a commit that added this playbook; re-read from disk before refusing.
      const fresh = await invoke<AnsibleManifest>("ansible_manifest", { projectDir: prefs.projectDir }).catch(() => null);
      if (fresh) {
        setManifest(fresh);
        activeManifest = fresh;
        playbooks = fresh.playbooks;
        pb = fresh.playbooks.find((p) => p.id === req.playbook);
      }
    }
    if (!pb) {
      toast.error(t("common:provision.playbookNotInManifest", { playbook: req.playbook }));
      return;
    }
    if (pb.risk !== req.risk) {
      toast.error(t("common:provision.riskChanged", { playbook: req.playbook }));
      return;
    }
    const body =
      req.status === "verifying"
        ? t("common:provision.confirmVerifyOnly", { playbook: pb.name })
        : t("common:provision.confirmGrant", { seq: req.configSeq, verify: req.verify || "—" });
    const ok = await confirm({
      title: t("common:provision.confirmTitle", {
        playbook: req.status === "verifying" ? (playbooks.find((p) => p.id === req.verify)?.name ?? req.verify) : pb.name,
        server: server.name,
      }),
      description: from ? [body, ...packageNotice(publishedBy)].join(" ") : body,
      confirmText: t("common:provision.run"),
      destructive: req.risk === "destructive",
    });
    if (!ok) return;
    setStarting(true);
    let source: Source | null = null;
    try {
      source = await openSource(from, activeManifest);
      const { dir, project } = source;
      const runManifest = source.manifest;
      // Antes de gastar la autorización: el riesgo del que se va a correr.
      if (from && runManifest.playbooks.find((p) => p.id === req.playbook)?.risk !== req.risk) {
        throw new Error(t("common:provision.riskChanged", { playbook: req.playbook }));
      }
      const one = async (id: string) => {
        const p = runManifest.playbooks.find((x) => x.id === id);
        const varNames = [...new Set([...(p?.vars ?? []).map((v) => v.name), ...Object.keys(at.vars)])].sort();
        const { ended } = await execute(
          {
            kind: "playbook",
            project,
            // Con autorización, el backend la casa por el id del playbook.
            playbook: id,
            target: at.connection.name,
            varNames,
            configSeq: req.configSeq,
            requestId: req.id,
            ...(from ? { packageHash: from.hash } : {}),
          },
          (channel) =>
            invoke<StartedRun>("ansible_run_with_config", {
              projectDir: dir,
              playbookId: id,
              effective: at,
              check: false,
              onEvent: channel,
            }).then((r) => r.runId),
        );
        return (await ended).status;
      };
      // Una que se quedó «verificando» sin verificación sólo corre la
      // verificación: el playbook ya se aplicó.
      if (req.status === "verifying") {
        if (req.verify) await one(req.verify);
        return;
      }
      const status = await one(req.playbook);
      if (status === "succeeded" && req.risk !== "read" && req.verify) await one(req.verify);
    } catch (e) {
      toast.error(enginePhrase(e));
    } finally {
      await source?.release();
      setStarting(false);
      setRequestsKey((k) => k + 1);
    }
  };

  // Si Rust ya no la tiene (acabó, o nunca llegó a arrancar), no hay nada que
  // parar: se suelta aquí, que es lo único que quedaba colgado.
  const cancel = () => {
    if (!inFlight) return;
    const release = () => {
      live.backendRunId = null;
      finished();
    };
    if (!inFlight.runId) return release();
    void invoke("ansible_cancel", { runId: inFlight.runId }).catch(release);
  };

  return (
    <div className="flex min-h-0 flex-col gap-2">
      <PageGuide id="provision" screens={guide.screens} steps={guide.steps} blocked={busy} />
    <div className="grid min-h-0 gap-4 lg:grid-cols-[minmax(0,26rem)_minmax(0,1fr)]">
      <div className="min-w-0 space-y-4">
        {/* La fuente primero: los playbooks se leen de ella. */}
        <Card data-guide="source">
          <CardHeader className="pb-2">
            <CardTitle className="text-sm font-medium">{t("common:provisionSource.title")}</CardTitle>
          </CardHeader>
          <CardContent className="space-y-3 text-sm">
            <PackageSource server={server} pinned={pinned} canEdit={canEdit} busy={busy} attempt={versionsAttempt} onChanged={() => void loadEffective()} />
            {!pinned && (
              <details open={!!prefs.projectDir}>
                <summary className="cursor-pointer text-xs font-medium">{t("common:provisionSource.folderAdvanced")}</summary>
                <div className="space-y-2 pt-2">
                  <p className="text-xs text-muted-foreground">{t("common:provisionSource.folderLead")}</p>
                  <div className="flex gap-2">
                    <Input
                      aria-label={t("common:provision.project")}
                      className="font-mono text-xs"
                      placeholder="~/projects/infra/ansible"
                      value={dirDraft ?? prefs.projectDir}
                      onChange={(e) => setDirDraft(e.target.value)}
                      onBlur={commitFolder}
                      onKeyDown={(e) => e.key === "Enter" && commitFolder()}
                    />
                    <Button variant="outline" size="sm" onClick={() => void pickFolder()} aria-label={t("common:provision.pick")}>
                      <FolderOpen className="size-4" />
                    </Button>
                  </div>
                </div>
              </details>
            )}
            {tools && !tools.platformSupported && <p className="text-destructive">{tools.reason}</p>}
            {tools?.platformSupported && !tools.ansiblePlaybook && <p className="text-destructive">{t("common:provision.noAnsible")}</p>}
            {manifestError && <p className="text-destructive">{manifestError}</p>}
            {manifest?.discovered && <p className="text-xs text-muted-foreground">{t("common:provision.noManifest")}</p>}
          </CardContent>
        </Card>
        {pinned && (
          <Card data-guide="playbook">
            <CardHeader className="pb-2">
              <CardTitle className="text-sm font-medium">{t("common:provision.playbook")}</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3 text-sm">
              {packagePlaybook ? (
                <>
                  <PlaybookPicker playbooks={packagePlaybooks} chosen={packagePlaybook} onChange={(v) => setPrefs(server.id, { playbookId: v })} />
                </>
              ) : (
                <p className="text-xs text-muted-foreground">{t(loadingVersions ? "common:provisionSource.loadingVersions" : "common:provisionSource.noPlaybooks")}</p>
              )}
              {(versionsFailed || declared.failed) && (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    setVersionsAttempt((n) => n + 1);
                    declared.retry();
                  }}
                >
                  {t("common:provisionSource.retry")}
                </Button>
              )}
              <div data-guide="rehearse" className="flex flex-wrap gap-2">
                <Button className="min-w-32 flex-1" disabled={!!packageBlock} onClick={() => void rehearse([packagePlaybook!.id])}>
                  {busy ? <Loader2 className="mr-1 size-4 animate-spin" /> : <Play className="mr-1 size-4" />}
                  {preparing ? t("common:provisionSource.preparing") : busy ? t(runningLabel) : t("common:provision.rehearse")}
                </Button>
                {template.length > 1 && (
                  <Button
                    variant="outline"
                    disabled={!!(loadingVersions || packageReady(template))}
                    onClick={() => void rehearse(template)}
                    title={template.join(" → ")}
                  >
                    <ListOrdered className="mr-1 size-4" />
                    {t("common:provision.rehearseTemplate")}
                  </Button>
                )}
                {(preparing || inFlight?.serverId === server.id) && (
                  <Button variant="destructive" onClick={() => (preparing ? leave.current?.() : cancel())}>
                    <Square className="mr-1 size-4" />
                    {t("common:provision.cancel")}
                  </Button>
                )}
              </div>
              <p className="text-xs text-muted-foreground">{packageBlock || t("common:provisionSource.prepares")}</p>
            </CardContent>
          </Card>
        )}
        {!pinned && !playbook && (
          <Card data-guide="playbook">
            <CardContent className="text-xs text-muted-foreground">{t("common:provisionSource.choosePlaybooks")}</CardContent>
          </Card>
        )}
        {!pinned && manifest && manifest.playbooks.length > 0 && playbook && (
          <Card data-guide="playbook">
            <CardHeader className="pb-2">
              <CardTitle className="text-sm font-medium">{t("common:provision.playbook")}</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3 text-sm">
              <PlaybookPicker
                playbooks={manifest.playbooks}
                chosen={playbook}
                onChange={(v) => {
                  setPrefs(server.id, { playbookId: v });
                  setValues({});
                }}
              />

              {v2 ? (
                <div className="space-y-2">
                  <p className="text-xs text-muted-foreground">
                    {effective && effective.configSeq > 0
                      ? t("common:provision.withConfig", { seq: effective.configSeq, host: `${effective.connection.sshUser}@${effective.connection.host}:${effective.connection.sshPort}` })
                      : t("common:provision.noConfig")}
                  </p>
                  {gaps && gaps.vars.length > 0 && (
                    <p className="text-xs text-destructive">{t("common:provision.missingVars", { names: gaps.vars.join(", ") })}</p>
                  )}
                  {gaps && gaps.secrets.length > 0 && (
                    <p className="text-xs text-destructive">{t("common:provision.missingSecrets", { names: gaps.secrets.join(", ") })}</p>
                  )}
                </div>
              ) : (
              <>
              <div className="space-y-1">
                <Label htmlFor="prov-limit" className="text-xs">{t("common:provision.target")}</Label>
                <Picker
                  id="prov-limit"
                  aria-label={t("common:provision.target")}
                  value={prefs.limit}
                  onChange={(v) => setPrefs(server.id, { limit: v })}
                  options={[
                    { value: "", label: `${t("common:provision.allHosts")}${playbook.hosts ? ` (${playbook.hosts})` : ""}` },
                    ...groups.map((g) => ({ value: g, label: t("common:provision.group", { name: g }) })),
                    ...hosts.map((h) => ({ value: h.name, label: `${h.name}${h.ansibleHost ? ` → ${h.ansibleHost}` : ""}` })),
                  ]}
                  className="w-full"
                />
              </div>

              {playbook.vars.map((v) => (
                <div key={v.name} className="space-y-1">
                  <Label htmlFor={`var-${v.name}`} className="font-mono text-xs">
                    {v.name}
                    {v.required && !v.from ? " *" : ""}
                  </Label>
                  {v.from ? (
                    <p className="truncate rounded-md border bg-muted px-2 py-1.5 font-mono text-xs text-muted-foreground" title={v.from}>
                      {t("common:provision.fromOp", { ref: v.from })}
                    </p>
                  ) : v.secret ? (
                    <PasswordInput id={`var-${v.name}`} value={values[v.name] ?? ""} onChange={(e) => setValues({ ...values, [v.name]: e.target.value })} />
                  ) : (
                    <Input id={`var-${v.name}`} value={values[v.name] ?? ""} onChange={(e) => setValues({ ...values, [v.name]: e.target.value })} />
                  )}
                  {v.description && <p className="text-xs text-muted-foreground">{v.description}</p>}
                </div>
              ))}

              {needsBecomePw && (
                <div className="space-y-1">
                  <Label htmlFor="prov-become" className="text-xs">{t("common:provision.becomePassword")}</Label>
                  <PasswordInput id="prov-become" value={becomePw} onChange={(e) => setBecomePw(e.target.value)} autoComplete="off" />
                </div>
              )}
              {playbook.become && playbook.becomePasswordRef && (
                <p className="text-xs text-muted-foreground">{t("common:provision.becomeFromOp", { ref: playbook.becomePasswordRef })}</p>
              )}

              <div className="space-y-1">
                <Label htmlFor="prov-extra" className="text-xs">{t("common:provision.extraVars")}</Label>
                <textarea
                  id="prov-extra"
                  className="min-h-16 w-full rounded-md border bg-background p-2 font-mono text-xs"
                  placeholder="nombre=valor"
                  value={extra}
                  onChange={(e) => setExtra(e.target.value)}
                />
                {extraParsed.bad.length > 0 && (
                  <p className="text-xs text-destructive">{t("common:provision.badVars", { lines: extraParsed.bad.join(", ") })}</p>
                )}
              </div>
              </>
              )}

              <div data-guide="rehearse" className="flex flex-wrap gap-2">
                <Button className="min-w-32 flex-1" disabled={!canRun} onClick={() => void run()}>
                  {busy ? <Loader2 className="mr-1 size-4 animate-spin" /> : <Play className="mr-1 size-4" />}
                  {busy ? t(runningLabel) : t(v2 ? "common:provision.rehearse" : "common:provision.run")}
                </Button>
                {v2 && effective && effective.playbooks.length > 1 && (
                  <Button
                    variant="outline"
                    disabled={!!templateBlock}
                    onClick={() => void rehearse(effective.playbooks)}
                    title={effective.playbooks.join(" → ")}
                  >
                    <ListOrdered className="mr-1 size-4" />
                    {t("common:provision.rehearseTemplate")}
                  </Button>
                )}
                {inFlight?.serverId === server.id && (
                  <Button variant="destructive" onClick={cancel}>
                    <Square className="mr-1 size-4" />
                    {t("common:provision.cancel")}
                  </Button>
                )}
              </div>
              {runBlock && <p className="text-xs text-muted-foreground">{runBlock}</p>}
              <p className="text-xs text-muted-foreground">{t("common:provision.redactionNote")}</p>
            </CardContent>
          </Card>
        )}
        <div data-guide="config">
          <ServerConfigPanel
            key={pinned ? `${pinned.id}:${pinned.seq}` : "folder"}
            server={server}
            manifest={pinned ? declared.manifest : manifest}
            playbooks={pinned && packagePlaybook ? [...new Set([packagePlaybook.id, ...template])] : undefined}
            effective={effective}
            onChanged={() => void loadEffective()}
          />
        </div>
      </div>

      <div className="min-w-0 space-y-4">
        {/* La salida se queda a la vista mientras se baja por la bandeja y el
            historial. */}
        <RunOutput
          ref={log}
          lines={preparing ? [t("common:provisionSource.preparingOutput"), t("common:provisionSource.serverUntouched")] : lines}
          data-guide="output"
          onScroll={(e) => {
            const el = e.currentTarget;
            following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
          className="z-10 lg:sticky lg:top-0"
        />

        <div data-guide="requests" className="space-y-1">
        <ProvisioningRequests
          server={server}
          canDecide={isAdmin || superadmin}
          refreshKey={requestsKey}
          onUpdated={() => {
            void loadHistory(server.id).catch(() => {});
            void loadEffective();
          }}
          onRun={(pinned ? !packageHostBlock : v2 && tools?.ansiblePlaybook && !busy) ? (r) => void runGrant(r) : undefined}
          runBlocked={pinned ? packageHostBlock : hostBlock || t("common:provision.why.noPlaybook")}
          blockedFor={(r) => (pinned && r.configSeq === effective?.configSeq ? missingFor([r.playbook]) : "")}
        />
        </div>


        <div data-guide="history" className="space-y-1">
          <p className="text-sm font-medium">{t("common:provision.history")}</p>
          {history.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t("common:provision.noHistory")}</p>
          ) : (
            <ul className="divide-y rounded-md border">
              {history.map((r) => (
                <HistoryRow key={r.id} run={r} open={openRun === r.id} onToggle={() => setOpenRun(openRun === r.id ? null : r.id)} />
              ))}
            </ul>
          )}
        </div>
      </div>
    </div>
    </div>
  );
}
