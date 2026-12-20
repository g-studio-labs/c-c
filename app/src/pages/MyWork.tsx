import ScopeSheet from "@/components/mobile/ScopeSheet";
import { findScope, scopeGroups, scopeValue } from "@/lib/scope-options";
import { useIsMobile } from "@/hooks/use-mobile";
import Picker from "@/components/ui/picker";
import TabIndicator from "@/components/ui/tab-indicator";
import { useSlidingIndicator } from "@/lib/use-sliding-indicator";
import TaskFilters from "@/components/tasks/TaskFilters";
import { EMPTY_FILTER, fromOpenTask, isFiltering, matchesFilter, type TaskFilter } from "@/lib/task-filter";
import PriorityChip from "@/components/tasks/PriorityChip";
import i18next from "i18next";

import { useT, type MessageKey } from "@/lib/i18n";
import { STATUS_LABEL_KEYS } from "@/types/report";
import { useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { AlertCircle, CalendarDays, ChevronDown, Eye, EyeOff, FileText, Folder, KanbanSquare, List, Plus, X } from "lucide-react";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "sonner";
import CopyId from "@/components/CopyId";
import { useReportsStore } from "@/store/reports.store";
import KanbanBoard from "@/components/kanban/KanbanBoard";
import ItemCalendar from "@/components/ItemCalendar";
import PinnedLine from "@/components/docs/PinnedLine";
import NewTaskRow from "@/components/tasks/NewTaskRow";
import TaskCardMini, { cuando, dueClass, dueTitle, parentCrumb } from "@/components/tasks/TaskCardMini";
import { useMyWorkStore, type WorkLens } from "@/store/mywork.store";
import type { TaskView } from "@/types/task";
import { useOrgsStore } from "@/store/orgs.store";
import { useNavigate } from "react-router-dom";
import { useTasksStore } from "@/store/tasks.store";
import type { OpenTask } from "@/types/task";
import { normalizeStatus, puedeIr, type ReportStatus } from "@/types/report";
import { cn } from "@/lib/utils";
import { statusTone } from "@/lib/status-color";
import { dueCalendarItems, taskEntry } from "@/components/tasks/due-calendar";
import { priorityTones } from "@/components/calendar/tones";

/**
 * Everything open, across every space, one question at a time.
 *
 * The tabs are lenses and not filters over a downloaded list: each one is a
 * different question asked of the server. That matters beyond tidiness — "all
 * the open work in this organization" is not something worth shipping to a
 * client so it can throw most of it away.
 *
 * Grouped by space because that is how people hold their work in their head:
 * not "forty tasks" but "three for this client, two for that one".
 */

const LENSES: { key: WorkLens; labelKey: MessageKey }[] = [
  { key: "assigned", labelKey: "work:myWork.lens.assigned" },
  { key: "created", labelKey: "work:myWork.lens.created" },
  { key: "watching", labelKey: "work:myWork.lens.watching" },
  { key: "clients", labelKey: "work:myWork.lens.clients" },
  { key: "all", labelKey: "work:myWork.lens.all" },
];

/**
 * The three ways to look at the same answer.
 *
 * All three read the rows already fetched — none of them asks the server
 * again. A board across many lists groups by state and not by column, because
 * the columns are a rendering of one shared state machine, so "in progress"
 * means the same thing in every list; grouping by column would invent as many
 * boards as there are lists.
 */
const VIEWS = [
  { key: "list", labelKey: "work:myWork.view.list", icon: List },
  { key: "board", labelKey: "work:myWork.view.board", icon: KanbanSquare },
  { key: "calendar", labelKey: "work:myWork.view.calendar", icon: CalendarDays },
] as const satisfies readonly { key: TaskView; labelKey: MessageKey; icon: unknown }[];

// El tipo lo pone `types/task`, y el `satisfies` de arriba lo comprueba: añadir
// una vista a la tabla sin añadirla a la unión deja de compilar, en vez de
// guardar en disco un valor que luego nadie sabe pintar.

/**
 * Las cuatro columnas, por **estado** y no por clase.
 *
 * La clase junta `done` y `closed`, así que una tarea cerrada aparecía dentro
 * de «terminadas» sin forma de distinguirla. Y cerrada no es lo mismo que
 * hecha: un reporte se puede cerrar sin arreglarlo, y por la integración
 * server-to-server llegan así de verdad.
 */
const STATUS_COLUMNS: { status: ReportStatus }[] = [
  { status: "open" },
  { status: "in_progress" },
  { status: "done" },
  { status: "closed" },
];

/** Terminadas y cerradas sólo se piden cuando pides «todos los estados». */
const FINISHED: ReportStatus[] = ["done", "closed"];

/**
 * Mientras llega la lista, su forma.
 *
 * Un aspa girando de cuatro píxeles no dice nada de lo que viene; el hueco con
 * la forma que va a tener sí, y de paso la pantalla no da un salto cuando las
 * filas aparecen. Dos grupos porque esta pantalla agrupa por espacio, que es lo
 * primero que se reconoce al mirarla.
 */
function WorkSkeleton() {
  return (
    <div aria-hidden className="space-y-5">
      {[0, 1].map((g) => (
        <div key={g} className="space-y-2">
          <Skeleton className="h-3 w-28" />
          {[0, 1, 2].map((f) => (
            <div key={f} className="flex items-center gap-2 rounded border p-2">
              <Skeleton className="size-4 rounded-full" />
              <Skeleton className="h-3 flex-1" />
              <Skeleton className="h-3 w-16" />
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}

export default function MyWork() {
  const { t } = useT();
  // Del store, no de la pantalla: es una preferencia de quien mira y tiene que
  // sobrevivir al arranque. Quien prefiere el kanban lo prefiere siempre, y
  // volver a la lista cada vez es pedirle el mismo clic todos los días.
  const view = useMyWorkStore((s) => s.vista);
  const setView = useMyWorkStore((s) => s.setVista);
  const [creating, setCreating] = useState(false);
  // El día con el que nace la tarea nueva, si se pidió desde un día del
  // calendario («+ Nueva tarea para este día»). Vacío desde el botón de arriba.
  const [createDue, setCreateDue] = useState("");
  const setDueLocal = useMyWorkStore((s) => s.setDueLocal);
  // Cambiar una fecha desde el calendario se ve al instante y se deshace si el
  // servidor no la acepta.
  const reschedule = (id: string, dueAt: string | null) => {
    const prev = setDueLocal(id, dueAt);
    const patch = dueAt ? { dueAt } : { clearDueAt: true as const };
    updateTask(id, patch).catch((e) => {
      setDueLocal(id, prev ?? null);
      toast.error(String(e));
    });
  };
  const [params, setParams] = useSearchParams();
  useEffect(() => {
    if (params.get("new") !== "1") return;
    setCreating(true);
    const rest = new URLSearchParams(params);
    rest.delete("new");
    setParams(rest, { replace: true });
  }, [params, setParams]);
  const { lens, includeClosed, tasks, loading, error, scope } = useMyWorkStore();
  const setScope = useMyWorkStore((s) => s.setScope);
  const setLens = useMyWorkStore((s) => s.setLens);
  const setIncludeClosed = useMyWorkStore((s) => s.setIncludeClosed);
  const load = useMyWorkStore((s) => s.load);
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const openTask = useTasksStore((s) => s.openTask);
  // El documento se pinta en `/tasks`, así que hay que ir allí además de
  // abrirlo. Abrirlo sin navegar deja el estado puesto y la pantalla igual.
  const openDocInTasks = useTasksStore((s) => s.openDoc);
  const navigate = useNavigate();
  const statusesOf = useTasksStore((s) => s.statusesOf);
  const moveTask = useTasksStore((s) => s.moveTask);
  const updateTask = useTasksStore((s) => s.updateTask);

  /**
   * Arrastrar una tarjeta a otra columna, aquí, significa **cambiarle el estado
   * en su propia lista**.
   *
   * Las columnas de esta pantalla son transversales: las tarjetas vienen de
   * listas y de espacios distintos, y «Done» no es una columna de ningún
   * tablero concreto sino el mismo estado visto en todos a la vez. Soltar algo
   * ahí no lo mueve de lista — eso sería una operación completamente distinta y
   * nadie la pidió arrastrando.
   *
   * El id de la columna de destino se le **pregunta al servidor** en vez de
   * componerlo aquí. Se podría: son `<listId>/<estado>`. Pero esa forma es una
   * regla suya, y copiarla al cliente es cómo se acaba con dos versiones de la
   * misma verdad — hoy mismo costó dos fallos con la API del SFU.
   */
  const moveToColumn = async (taskId: string, column: string) => {
    const t = visible.find((x) => x.id === taskId);
    if (!t || normalizeStatus(t.status) === column) return;
    try {
      const columns = await statusesOf(t.listId);
      const target = columns.find((c) => normalizeStatus(c.status) === column);
      if (!target) {
        throw new Error(i18next.t("common:crash.columnMissing", { column: column, list: t.listName }));
      }
      // Sin vecinos: se añade al final. Es el sitio menos sorprendente cuando
      // la columna de la que vienes ni siquiera es del mismo tablero.
      await moveTask(t.id, target.id, "", "");
      await load(orgId);
    } catch (e) {
      toast.error(String(e));
    }
  };

  // La máquina de estados del servidor, para no ofrecer destinos imposibles.
  //
  // `fetchTransitions` no vuelve a pedirla si ya la tiene, así que llamarla en
  // cada montaje no cuesta nada. Estaba escrita desde hace tiempo y no la
  // llamaba nadie.
  const transitions = useReportsStore((s) => s.transitions);
  const internalTransitions = useReportsStore((s) => s.internalTransitions);
  // Ante la duda, la estricta: proteger de más no rompe nada de nadie, y es lo
  // que contesta un servidor anterior a que existieran las dos.
  const transitionsFor = (flow?: string) =>
    flow === "internal" && internalTransitions ? internalTransitions : transitions;
  const fetchTransitions = useReportsStore((s) => s.fetchTransitions);
  useEffect(() => {
    fetchTransitions().catch(() => {});
  }, [fetchTransitions]);

  // Sólo si lo que hay no responde ya a la pregunta: volver a esta pantalla
  // no vuelve a pedir nada (ver `ensureLoaded`).
  const ensureLoaded = useMyWorkStore((s) => s.ensureLoaded);
  const lensBar = useSlidingIndicator<HTMLDivElement>(lens);
  const mobile = useIsMobile();
  // El árbol lo pide la barra lateral, que en el teléfono no se monta.
  const spaces = useTasksStore((s) => s.tree);
  const fetchTree = useTasksStore((s) => s.fetchTree);
  useEffect(() => {
    if (mobile && spaces.length === 0) void Promise.resolve(fetchTree()).catch(() => {});
  }, [mobile, spaces.length, fetchTree]);
  const scopeOptions = useMemo(() => scopeGroups(spaces, t("work:myWork.wholeSpace")), [spaces, t]);
  const [scopeSheet, setScopeSheet] = useState(false);
  // Lo que dice el botón: la lista con su ruta, el espacio, o «todo».
  const scopeLabel = (() => {
    if (!scope) return t("work:myWork.everywhere");
    const g = scopeOptions.find((x) => x.options.some((o) => o.value === scopeValue(scope)));
    const o = findScope(scopeOptions, scopeValue(scope));
    if (!g || !o) return scope.name;
    return o.kind === "space" ? g.label : `${g.label} › ${o.label}`;
  })();
  const viewBar = useSlidingIndicator<HTMLSpanElement>(view);
  useEffect(() => {
    ensureLoaded(orgId).catch(() => {});
  }, [ensureLoaded, orgId, lens, includeClosed, scope?.kind, scope?.id]);

  // Space and list scopes re-ask the server (`spaceId` / `listId`) so active
  // tasks inside the chosen scope are never evicted by completed work in other
  // spaces; this client-side filter keeps the view consistent during reloads
  // and handles scopes (such as folders) that aggregate multiple lists locally.
  const visible = useMemo(() => {
    if (!scope) return tasks;
    return tasks.filter((t) =>
      scope.kind === "list" ? t.listId === scope.id : t.spaceId === scope.id,
    );
  }, [tasks, scope]);

  // El buscador y los filtros, sobre lo que ya se ve (18-oct-2026). Son del
  // ámbito en el que se pusieron: al pulsar otra lista en el árbol vuelven a
  // vacío, o una búsqueda olvidada la dejaría en blanco sin decir por qué.
  const scopeKey = scope ? `${scope.kind}:${scope.id}` : "";
  const [filterOf, setFilterOf] = useState<{ key: string; filter: TaskFilter }>({ key: "", filter: EMPTY_FILTER });
  const filter = filterOf.key === scopeKey ? filterOf.filter : EMPTY_FILTER;
  const filterable = useMemo(() => visible.map(fromOpenTask), [visible]);
  const shown = useMemo(
    () => (isFiltering(filter) ? visible.filter((_, i) => matchesFilter(filterable[i], filter)) : visible),
    [visible, filterable, filter],
  );

  // Grouped in the order the tree shows spaces, so the two read the same way.
  //
  // The tree itself is selected, and the order derived out here. A selector
  // must return the same reference when nothing changed, and `.map()` never
  // does: zustand compares with Object.is, sees a new array every render, and
  // renders again — which is the infinite loop, not a slow one.
  const tree = useTasksStore((s) => s.tree);
  const spaceOrder = useMemo(() => tree.map((t) => t.id), [tree]);
  const groups = useMemo(() => {
    const by = new Map<string, { name: string; items: OpenTask[] }>();
    for (const t of shown) {
      const g = by.get(t.spaceId) ?? { name: t.spaceName, items: [] };
      g.items.push(t);
      by.set(t.spaceId, g);
    }
    return [...by.entries()].sort(
      (a, b) => (spaceOrder.indexOf(a[0]) + 1 || 99) - (spaceOrder.indexOf(b[0]) + 1 || 99),
    );
  }, [shown, spaceOrder]);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="shrink-0 border-b px-4 pt-3">
        <div className="flex items-baseline gap-2">
          <h1 className="text-lg font-semibold">{t("work:myWork.title")}</h1>
          <span className="text-xs text-muted-foreground">
            {loading ? "…" : t("work:myWork.visible", { count: shown.length })}
          </span>
          {/* En el teléfono, sólo el icono: el rótulo empujaba al resto y las
              pestañas de debajo se partían en dos líneas. */}
          <button
            onClick={() => {
              setCreateDue("");
              setCreating(true);
            }}
            aria-label={t("work:myWork.newTask")}
            title={t("work:myWork.newTask")}
            className="motion-press ml-auto flex items-center gap-1 self-center rounded bg-primary px-2 py-1 text-xs font-medium text-primary-foreground"
          >
            <Plus className="size-3.5 md:hidden" />
            <span className="hidden md:inline">{t("work:myWork.newTask")}</span>
          </button>
          <button
            onClick={() => setIncludeClosed(!includeClosed)}
            className="motion-press flex items-center gap-1.5 self-center rounded border px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
            title={includeClosed ? t("work:myWork.hideFinished") : t("work:myWork.showFinished")}
            aria-label={includeClosed ? t("work:myWork.allStates") : t("work:myWork.openOnly")}
          >
            {includeClosed ? <Eye className="size-3" /> : <EyeOff className="size-3" />}
            <span className="hidden sm:inline">
              {includeClosed ? t("work:myWork.allStates") : t("work:myWork.openOnly")}
            </span>
          </button>
        </div>
        {/* En escritorio, el chip, que se pone desde el árbol. En el teléfono,
            dónde se mira va en la fila de abajo (ver «Dónde»). */}
        {!mobile && scope && (
          <div className="mt-1 flex items-center gap-1.5">
            <button
              onClick={() => setScope(null)}
              className="motion-press flex items-center gap-1 self-start rounded-full border bg-accent/40 px-2 py-0.5 text-xs hover:bg-accent"
              title={t("work:myWork.showEverything")}
            >
              {/* Says out loud that you are seeing part of it. A filtered list with
                  nothing announcing the filter reads as "there is nothing here". */}
              {scope.kind === "list" ? t("work:myWork.scopeList") : t("work:myWork.scopeSpace")}: {scope.name}
              <X className="size-3" />
            </button>
            {/* El id, para dárselo a un agente. El tablero de Tasks ya lo
                enseña; aquí no, y era donde hacía falta: se llega a esta
                pantalla pinchando una lista del árbol, y copiar el uuid a mano
                de otro sitio es donde se tuerce una sesión de MCP. */}
            <CopyId id={scope.id} label={scope.kind} />
          </div>
        )}
        <nav className="-mb-px flex items-center gap-4 pt-2 text-sm">
          {/* Cada grupo con su indicador, que se desliza al elegir otra: la raya
              bajo la lente, la pastilla bajo la vista. */}
          {/* En el teléfono, las lentes en un selector con la que está puesta
              («Todo ▾»): las cinco pestañas no caben, se partían en «Asignado /
              a mí» y empujaban fuera los iconos de vista; y deslizar una barra
              de lado no es como se hace en una pantalla así (jose, 18-oct-2026). */}
          {/* En el teléfono, una sola fila: dónde («📁 Boaty › Tasks ▾»), qué
              (la lente, «Todo ▾») y las vistas. En tres filas con aire entre
              ellas, la cabecera se veía vacía (jose, 18-oct-2026). Sin cajas:
              se leen como rótulos, no como campos de un formulario. */}
          {mobile ? (
            <div className="mb-1.5 flex min-w-0 flex-1 items-center gap-1.5 text-sm">
              <button
                type="button"
                onClick={() => setScopeSheet(true)}
                aria-label={t("work:myWork.scopePicker")}
                className="motion-press flex min-w-0 items-center gap-1"
              >
                <Folder aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
                <span className="truncate">{scopeLabel}</span>
                <ChevronDown aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
              </button>
              <ScopeSheet
                open={scopeSheet}
                onOpenChange={setScopeSheet}
                groups={scopeOptions}
                value={scopeValue(scope)}
                onPick={(v) => {
                  const o = findScope(scopeOptions, v);
                  setScope(o ? { kind: o.kind, id: o.id, name: o.name } : null);
                }}
              />
              <span aria-hidden className="text-muted-foreground">·</span>
              <Picker
                aria-label={t("work:myWork.lensPicker")}
                value={lens}
                onChange={(v) => setLens(v as typeof lens)}
                options={LENSES.map((l) => ({ value: l.key, label: t(l.labelKey) }))}
                size="sm"
                className="shrink-0 text-sm font-medium h-auto! border-0 bg-transparent! px-0 shadow-none dark:bg-transparent! dark:hover:bg-transparent!"
              />
            </div>
          ) : (
          <div ref={lensBar.ref} className="relative flex items-center gap-4">
            {LENSES.map((l) => (
              <button
                key={l.key}
                onClick={() => setLens(l.key)}
                data-active={l.key === lens}
                className={cn(
                  "border-b-2 pb-2 transition-colors",
                  l.key === lens
                    ? cn("font-medium text-foreground", lensBar.rect ? "border-transparent" : "border-primary")
                    : "border-transparent text-muted-foreground hover:text-foreground",
                )}
              >
                {t(l.labelKey)}
              </button>
            ))}
            <TabIndicator rect={lensBar.rect} first={lensBar.first} />
          </div>
          )}
          <span className="ml-auto flex shrink-0 items-center gap-0.5 pb-1.5">
            <span ref={viewBar.ref} className="relative flex items-center gap-0.5">
              <TabIndicator rect={viewBar.rect} first={viewBar.first} variant="pill" />
              {VIEWS.map((v) => (
                <button
                  key={v.key}
                  onClick={() => setView(v.key)}
                  title={t(v.labelKey)}
                  aria-pressed={v.key === view}
                  className={cn(
                    "motion-press relative rounded px-1.5 py-1",
                    v.key === view
                      ? cn("text-accent-foreground", !viewBar.rect && "bg-accent")
                      : "text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                  )}
                >
                  <v.icon className="size-3.5" />
                </button>
              ))}
            </span>
            {/* La documentación, detrás de un divisor.
                Aquí y no sólo en el tablero porque **aquí** es donde se aterriza
                al pulsar una lista en el árbol: el tablero está a dos clics, en
                el menú de la fila. Una cuarta vista que sólo existiera allí es
                una cuarta vista que no ve nadie.
                Sólo con una lista delante: la documentación cuelga de un nodo, y
                «mi trabajo» sin acotar cruza todos. */}
            {scope?.kind === "list" && (
              <>
                <span aria-hidden className="mx-0.5 h-4 w-px bg-border" />
                <button
                  onClick={() => {
                    void openDocInTasks("list", scope.id, scope.name).catch(() => {});
                    navigate("/tasks");
                  }}
                  title={t("work:board.view.docs")}
                  className="motion-press rounded px-1.5 py-1 text-muted-foreground hover:bg-accent/50 hover:text-foreground"
                >
                  <FileText className="size-3.5" />
                </button>
              </>
            )}
          </span>
        </nav>
      </header>

      <TaskFilters
        cards={filterable}
        shown={shown.length}
        value={filter}
        onChange={(f) => setFilterOf({ key: scopeKey, filter: f })}
        showCount={false}
      />

      {/* Lo que hay que saber antes de coger una tarjeta, donde se cogen. */}
      {scope?.kind === "list" && <PinnedLine listId={scope.id} />}

      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        {creating && (
          <div className="motion-reveal">
          <NewTaskRow
            scope={scope ? { kind: scope.kind, id: scope.id } : null}
            initialDueAt={createDue}
            // Tras cada Enter, no sólo al cerrar. La fila se queda abierta a
            // propósito —se escriben cuatro seguidas—, así que preguntar sólo al
            // cerrarla dejaba la tarea recién creada sin aparecer por ninguna
            // parte hasta cambiar de pestaña y volver.
            onCreated={() => load(orgId).catch(() => {})}
            onClose={() => {
              setCreating(false);
              // Re-ask: what you just raised may or may not belong in the lens
              // you are looking at, and guessing which would be a list that
              // disagrees with the server.
              load(orgId).catch(() => {});
            }}
          />
          </div>
        )}
        {error && (
          <p className="flex items-center gap-1.5 text-xs text-destructive">
            <AlertCircle className="size-3" /> {error}
          </p>
        )}
        {loading && visible.length === 0 ? (
          <WorkSkeleton />
        ) : shown.length === 0 && visible.length > 0 ? (
          <p className="text-sm text-muted-foreground">{t("work:board.filter.noMatch")}</p>
        ) : visible.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {lens === "watching"
              ? t("work:myWork.nothingFollowed")
              : t("work:myWork.nothingHere")}
          </p>
        ) : (
          view === "calendar" ? (
            <ItemCalendar
              // Placed by when it is due, not by when it was raised: this
              // screen answers "what is coming", and a month view of creation
              // dates answers nothing anybody asked.
              items={dueCalendarItems(shown)}
              tones={priorityTones(t)}
              calendarId="mywork"
              // Lo que no tiene fecha, debajo en vez de descartado.
              //
              // Casi nadie pone vencimientos, así que esta vista enseñaba **una**
              // de sesenta y cinco tareas mientras la cabecera decía sesenta y
              // cinco. No estaba filtrando: estaba escondiendo.
              undated={shown.filter((t) => !t.dueAt).map((t) => taskEntry(t))}
              // Arrastrar una a un día le pone el vencimiento. Es la única forma
              // de ponerlo sin abrir la tarjeta, y lo que convierte esta vista en
              // el sitio donde se planifica en vez de uno donde se mira.
              onSchedule={(id, iso) => reschedule(id, new Date(iso).toISOString())}
              // Soltarla en «Por programar» le quita la fecha. Con
              // `clearDueAt` y no `dueAt: null`, que el servidor lee como «no
              // tocar» (#95, ver `dueDatePatch`).
              onUnschedule={(id) => reschedule(id, null)}
              onCreateForDay={(iso) => {
                setCreateDue(iso);
                setCreating(true);
              }}
              onOpen={(id) => openTask(id).catch(() => {})}
              countKey="common:count.tasks"
            />
          ) : view === "board" ? (
            <KanbanBoard
              columns={STATUS_COLUMNS.map((col) => {
                // Con «sólo abiertas» lo terminado ni se pide al servidor, así
                // que esa columna no está vacía: está fuera de la pregunta.
                // Decir «0» era afirmar que no hay ninguna.
                const notAsked = !includeClosed && FINISHED.includes(col.status);
                return {
                  id: col.status,
                  title: t(STATUS_LABEL_KEYS[col.status]),
                  // Hasta el 18-oct-2026 cada columna tenía su punto escrito
                  // aquí y nadie lo leía: las cuatro salían iguales.
                  tone: statusTone(col.status),
                  // El guion en vez del cero, y el porqué escrito abajo: «0»
                  // afirmaría que no hay ninguna, y lo que pasa es que no se
                  // preguntó.
                  accessory: notAsked ? <span className="text-muted-foreground">—</span> : undefined,
                  emptyHint: notAsked ? t("work:myWork.notAsked") : undefined,
                };
              })}
              items={shown.map((t) => ({
                ...t,
                // La columna es el estado **normalizado**: las tarjetas vienen
                // de listas distintas y cada una trae el suyo en crudo.
                columnId: normalizeStatus(t.status),
              }))}
              renderItem={(t) => (
                <TaskCardMini task={t} onOpen={() => openTask(t.id).catch(() => {})} />
              )}
              onMove={(m) => void moveToColumn(m.itemId, m.toColumnId)}
              // Las columnas de aquí ya son el estado plegado, así que la
              // comparación es directa: el mapa que trae `fetchTransitions`
              // viene plegado en las dos direcciones por el mismo motivo.
              puedeSoltar={(t, column) =>
                // La máquina de **esa** fila. Aquí se cruzan listas, así que se
                // mezclan trabajo interno y tickets de cliente más todavía que
                // en un tablero: con una sola máquina para todas había que
                // elegir a quién mentirle.
                puedeIr(transitionsFor(t.flow), normalizeStatus(t.status), column as ReportStatus)
              }
              emptyColumnHint={t("work:myWork.nothing")}
            />
          ) : (
          <div className="space-y-5">
            {groups.map(([spaceId, g]) => (
              <section key={spaceId}>
                <h2 className="mb-1 text-xs font-medium uppercase tracking-wide text-muted-foreground">
                  {g.name} · {g.items.length}
                </h2>
                <ul className="divide-y overflow-hidden rounded-xl border bg-card">
                  {g.items.map((t) => (
                    <li key={t.id}>
                      <button
                        onClick={() => openTask(t.id).catch(() => {})}
                        className="flex w-full items-center gap-2 px-3 py-2 text-left hover:bg-accent/40"
                      >
                        <span className="w-10 shrink-0 font-mono text-xs text-muted-foreground">
                          #{t.seq}
                        </span>
                        <span className="min-w-0 flex-1 truncate text-sm">
                          {t.title}
                          {t.parentSeq ? (
                            <span className="text-xs text-muted-foreground">{parentCrumb(t)}</span>
                          ) : null}
                        </span>
                        {/* Through the helper, never indexed: the table has
                            been missing a value the server grew before, and
                            reading a field off the resulting undefined took a
                            whole screen down. */}
                        <PriorityChip priority={t.priority} />
                        {t.dueAt && (
                          <span
                            title={dueTitle()}
                            className={cn(
                              "w-20 shrink-0 text-right text-xs",
                              dueClass(cuando(t.dueAt)),
                            )}
                          >
                            {cuando(t.dueAt).texto}
                          </span>
                        )}
                        <span className="w-28 shrink-0 truncate text-right text-xs text-muted-foreground">
                          {t.listName}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </section>
            ))}
          </div>
          )
        )}
      </div>
    </div>
  );
}
