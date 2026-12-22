import { findList } from "@/lib/tree-path";
import { nombreDe } from "@/lib/nombres";
import { useT } from "@/lib/i18n";
import DatePicker from "@/components/DatePicker";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { Loader2, X } from "lucide-react";
import { useTasksStore } from "@/store/tasks.store";
import { usePeopleStore } from "@/store/people.store";
import { useOrgsStore } from "@/store/orgs.store";
import { PRIORITIES, priorityMeta, type ItemVisibility, type TaskPriority } from "@/types/task";
import Picker from "@/components/ui/picker";

/**
 * Raising a task without leaving the screen you are on.
 *
 * A row rather than a dialog, and it stays open after each one: work arrives in
 * runs — a call ends and you have four things to write down — and a modal
 * between each of them is four context switches for four sentences.
 *
 * Everything is decided before it exists. Creating first and editing after
 * would put a task on everyone's board for a moment with nobody on it and no
 * date, which is a thing other people can see and act on while it is wrong.
 */
export default function NewTaskRow({
  onClose,
  onCreated,
  scope,
  initialDueAt = "",
}: {
  onClose: () => void;
  /**
   * Lo que se está mirando. En una lista, la tarea va ahí y no se pregunta:
   * arrancaba siempre en la primera lista del árbol, así que quien creaba desde
   * su lista la mandaba a otra sin verlo (jose, 11-nov-2026). En un espacio,
   * sólo se ofrecen las listas de ese espacio.
   */
  scope?: { kind: "list" | "space"; id: string } | null;
  /**
   * El vencimiento con el que arranca, `YYYY-MM-DD`: el día del calendario
   * desde el que se pidió (command-and-control-338).
   */
  initialDueAt?: string;
  /**
   * Una tarea acaba de existir. Hace falta porque esta fila **se queda
   * abierta** tras cada Enter: quien la mira ve el título vaciarse y su lista
   * exactamente igual que antes, y concluye que no se creó nada. Se creó — sólo
   * que la pantalla no volvía a preguntar hasta cerrar la fila.
   */
  onCreated?: () => void;
}) {
  const { t } = useT();
  const tree = useTasksStore((s) => s.tree);
  const createTaskIn = useTasksStore((s) => s.createTaskIn);
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const people = usePeopleStore((s) => (orgId ? s.byOrg[orgId] : undefined)) ?? [];
  const fetchPeople = usePeopleStore((s) => s.fetchPeople);

  const [title, setTitle] = useState("");
  const [listId, setListId] = useState("");
  const [priority, setPriority] = useState<TaskPriority>("normal");
  // El valor inicial sólo ahorra un fotograma vacío: el efecto de abajo pone
  // la misma fecha al montar, así que arrancar con "" no se puede distinguir
  // desde una prueba (mutante equivalente, anotado aquí para no inventarle una).
  const [dueAt, setDueAt] = useState(initialDueAt);
  // Otro día del calendario con la fila ya abierta: la fecha es la nueva.
  useEffect(() => setDueAt(initialDueAt), [initialDueAt]);
  const [assignee, setAssignee] = useState("");
  const [visibility, setVisibility] = useState<ItemVisibility | "">("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    fetchPeople().catch(() => {});
  }, [fetchPeople]);

  // Every list in the organization, labelled with the path that tells two lists
  // called "tasks" apart — which is most of them.
  const destinos = useMemo(() => {
    const out: { id: string; label: string; channel?: string }[] = [];
    for (const sp of tree) {
      if (orgId && sp.orgId && sp.orgId !== orgId) continue;
      if (scope?.kind === "space" && sp.id !== scope.id) continue;
      for (const l of sp.lists) {
        out.push({ id: l.id, label: `${sp.name} / ${l.name}`, channel: findList(tree, l.id)?.channel });
      }
      const bajar = (fs: typeof sp.folders, prefijo: string) => {
        for (const f of fs) {
          for (const l of f.lists) {
            out.push({ id: l.id, label: `${prefijo} / ${f.name} / ${l.name}`, channel: findList(tree, l.id)?.channel });
          }
          bajar(f.folders ?? [], `${prefijo} / ${f.name}`);
        }
      };
      bajar(sp.folders, sp.name);
    }
    return out;
  }, [tree, orgId, scope?.kind, scope?.id]);

  // La lista de la vista manda; si no hay, la primera de lo que se ofrece. Se
  // recalcula al cambiar de vista con la fila abierta: quedarse con la de antes
  // es crear en una lista que ya no se está mirando.
  const fija = scope?.kind === "list" ? destinos.find((d) => d.id === scope.id) : undefined;
  useEffect(() => {
    if (fija) {
      if (listId !== fija.id) setListId(fija.id);
    } else if (!destinos.some((d) => d.id === listId) && destinos.length > 0) {
      setListId(destinos[0].id);
    }
  }, [fija, destinos, listId]);

  const destino = destinos.find((d) => d.id === listId);
  // Visibility is only a question in a list a client can see into. Anywhere
  // else the control would be asking about a distinction that does not exist.
  const preguntaVisibilidad = !!destino?.channel;

  const crear = async () => {
    const limpio = title.trim();
    // A list that is no longer offered (the tree emptied or changed) cannot be
    // asked about, so nothing is created in it.
    if (!limpio || !destino || busy) return;
    setBusy(true);
    try {
      await createTaskIn({
        listId: destino.id,
        title: limpio,
        priority,
        dueAt: dueAt ? new Date(dueAt).toISOString() : null,
        assigneeIds: assignee ? [assignee] : [],
        visibility: preguntaVisibilidad && visibility ? visibility : undefined,
      });
      // Only the title clears. The next thing you write down almost always
      // belongs in the same list with the same urgency.
      setTitle("");
      onCreated?.();
    } catch (e) {
      toast.error(t("work:board.errCreate"), { description: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mb-3 rounded-md border border-primary/40 bg-card p-2">
      <div className="flex items-center gap-2">
        <input
          autoFocus
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              void crear();
            } else if (e.key === "Escape") {
              onClose();
            }
          }}
          placeholder={t("work:board.whatNeedsDoing")}
          aria-label={t("work:board.taskTitle")}
          className="h-8 w-full bg-transparent text-sm outline-none"
        />
        {busy && <Loader2 className="size-4 shrink-0 animate-spin text-muted-foreground" />}
        <button
          onClick={onClose}
          aria-label={t("work:board.closeComposer")}
          className="shrink-0 text-muted-foreground hover:text-foreground"
        >
          <X className="size-4" />
        </button>
      </div>

      <div className="mt-2 flex flex-wrap items-center gap-1.5 text-xs">
        {fija ? (
          // Ya se sabe dónde va: se dice, no se pregunta.
          <span className="max-w-[16rem] truncate px-1 text-muted-foreground" title={fija.label}>
            {fija.label}
          </span>
        ) : (
          <Picker
            aria-label={t("work:board.whereItGoes")}
            value={listId}
            onChange={setListId}
            options={destinos.map((d) => ({ value: d.id, label: d.label }))}
            size="sm"
            className="max-w-[16rem] text-xs"
          />
        )}

        <Picker
          aria-label={t("work:board.priority")}
          value={priority}
          onChange={(v) => setPriority(v as TaskPriority)}
          options={PRIORITIES.map((p) => ({ value: p, label: priorityMeta(p).label }))}
          size="sm"
          className="text-xs"
        />

        <DatePicker
          value={dueAt}
          onChange={setDueAt}
          placeholder={t("work:board.dueDate")}
          className="h-7"
        />

        <Picker
          aria-label={t("work:board.assignee")}
          value={assignee}
          onChange={setAssignee}
          options={[
            { value: "", label: t("work:board.nobodyYet") },
            ...people.map((p) => ({ value: p.id, label: nombreDe(p) })),
          ]}
          size="sm"
          className="text-xs"
        />

        {preguntaVisibilidad && (
          // The empty option is the server's default and says so out loud: in
          // a list bound to a client, work is theirs to see unless somebody
          // decides otherwise.
          <Picker
            aria-label={t("work:board.visibility")}
            value={visibility}
            onChange={(v) => setVisibility(v as ItemVisibility | "")}
            options={[
              { value: "", label: t("work:board.clientSeesIt") },
              { value: "internal", label: t("work:board.internalOnly") },
            ]}
            size="sm"
            className="text-xs"
          />
        )}

        <span className="ml-auto font-mono text-[10px] text-muted-foreground">
          ↵ creates and stays · esc closes
        </span>
      </div>
    </div>
  );
}
