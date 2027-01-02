import { hueVar } from "@/lib/person-color";
import { useT } from "@/lib/i18n";
import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Plus } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useTasksStore } from "@/store/tasks.store";
import { useReportsStore } from "@/store/reports.store";
import { useOrgsStore } from "@/store/orgs.store";
import { usePrompt } from "@/components/PromptDialog";
import { askOrg } from "@/lib/core/org";
import type { SpaceCard } from "cac-web";

/**
 * Los espacios de la organización, como fichas y no como árbol.
 *
 * El navegador ya deja recorrerlos; lo que no puede decir de un vistazo es cuán
 * grande es cada uno y —lo que de verdad importa— **en cuál puede ver un
 * cliente**. Eso es una propiedad del sitio entero, así que va en la pantalla
 * de la organización, al lado de quiénes son sus personas.
 *
 * Las caras de cada ficha son quien **carga trabajo abierto** ahí. No hay
 * miembros por espacio —quien está en la organización llega a todos, salvo el
 * cliente atado a su canal— así que repetir la misma plantilla en cada ficha
 * sería ruido con aspecto de información; lo que cada sitio tiene de suyo es
 * quién lo sostiene.
 */

/** What the chip says of who can see a space. */
function useAccessText() {
  const { t } = useT();
  return (access: SpaceCard["access"]) =>
    access.kind === "client" ? access.name || t("org:spaceAccess.someClient") : t(`org:spaceAccess.${access.kind}`);
}

export default function OrgSpaces({ canManage = false }: { canManage?: boolean }) {
  const { t } = useT();
  const navigate = useNavigate();
  const prompt = usePrompt();
  const allSpaces = useTasksStore((s) => s.tree);
  const fetchTree = useTasksStore((s) => s.fetchTree);
  const createSpace = useTasksStore((s) => s.createSpace);
  const projects = useReportsStore((s) => s.projects);
  const fetchProjects = useReportsStore((s) => s.fetchProjects);
  const orgId = useOrgsStore((s) => s.currentOrgId);
  // The tree stays as it was until the one of another organization arrives.
  const tree = useMemo(() => allSpaces.filter((space) => space.orgId === orgId), [allSpaces, orgId]);
  const [creando, setCreando] = useState(false);
  const [cards, setCards] = useState<SpaceCard[]>([]);
  const accessText = useAccessText();

  useEffect(() => {
    fetchTree().catch(() => {});
    fetchProjects().catch(() => {});
  }, [fetchTree, fetchProjects]);

  useEffect(() => {
    let current = true;
    void askOrg<SpaceCard[]>({ ask: "spaceCards", spaces: tree, projects }).then(
      (answer) => current && setCards(answer),
    );
    return () => {
      current = false;
    };
  }, [tree, projects]);

  const nuevo = async () => {
    if (!orgId) return;
    // Y no `window.prompt`: en la webview de Tauri sale un cuadro nativo sin
    // tema y titulado «tauri://localhost».
    const name = await prompt({ title: t("common:misc.newSpace"), label: t("common:misc.name") });
    if (!name?.trim()) return;
    setCreando(true);
    try {
      await createSpace(orgId, name.trim());
    } catch (e) {
      toast.error(t("common:misc.errCreateSpace"), {
        description: e instanceof Error ? e.message : String(e),
      });
    } finally {
      setCreando(false);
    }
  };

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <p className="text-sm text-muted-foreground">
          {t("common:misc.spacesLead")}
        </p>
        {canManage && (
          <Button size="sm" variant="outline" className="ml-auto" onClick={nuevo} disabled={creando}>
            <Plus className="mr-1 size-4" /> New space
          </Button>
        )}
      </div>

      {tree.length === 0 ? (
        <p className="rounded-xl border border-dashed px-3 py-8 text-center text-sm text-muted-foreground">
          {t("common:misc.noSpaces")}
        </p>
      ) : (
        <ul className="grid gap-3 [grid-template-columns:repeat(auto-fit,minmax(290px,1fr))]">
          {cards.map((sp) => (
            <li
              key={sp.id}
              className="flex flex-col gap-2.5 rounded-xl border bg-card px-3.5 py-3"
            >
              <div className="flex items-center gap-2">
                <span
                  className="size-2.5 shrink-0 rounded-full"
                  style={{ backgroundColor: sp.color || hueVar(sp.id) }}
                />
                <span className="min-w-0 flex-1 truncate font-semibold">{sp.name}</span>
              </div>

              {/* Dos columnas fijas y no filas sueltas: con el ancho de la
                  etiqueta suelto, los valores de cada ficha caen en un sitio
                  distinto y la rejilla deja de leerse en vertical. */}
              <dl className="grid grid-cols-[78px_1fr] gap-x-2.5 gap-y-1.5 text-xs">
                <dt className="text-muted-foreground">{t("common:misc.channel")}</dt>
                <dd className="min-w-0 truncate">#{sp.name}</dd>

                <dt className="text-muted-foreground">{t("common:misc.tasks")}</dt>
                <dd className="min-w-0 truncate text-muted-foreground">
                  {t("org:spaceTasks", { all: sp.tasks, open: sp.open })}
                </dd>

                <dt className="text-muted-foreground">{t("common:misc.access")}</dt>
                <dd className="min-w-0 truncate text-muted-foreground">
                  {accessText(sp.access)}
                </dd>
              </dl>

              <div className="flex items-center gap-1.5">
                {sp.people.map((person) => (
                  <span
                    key={person.username}
                    title={`@${person.username}`}
                    className="flex size-6 items-center justify-center rounded-full bg-muted text-[10px] font-medium"
                  >
                    {person.initials}
                  </span>
                ))}
                {sp.more > 0 && <span className="text-[11px] text-muted-foreground">+{sp.more}</span>}
                {sp.people.length === 0 && (
                  <span className="text-[11px] text-muted-foreground">{t("org:nobodyOnIt")}</span>
                )}
                <button
                  className="ml-auto shrink-0 text-[11.5px] text-primary hover:underline"
                  onClick={() => navigate(`/tasks?space=${sp.id}`)}
                >
                  {t("common:misc.manage")}
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
