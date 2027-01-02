import type { SearchKind, SearchSection } from "cac-web";
import { useT } from "@/lib/i18n";
import { goInOrg } from "@/lib/ir-en-org";
import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  Search, Loader2, KanbanSquare, NotebookPen, User, Hash, MessageSquare,
  Plus, Boxes, CornerDownLeft, FileText,
} from "lucide-react";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { askOrg } from "@/lib/core/org";
import { useLocaleStore } from "@/store/locale.store";
import { useOrgsStore } from "@/store/orgs.store";
import { cn } from "@/lib/utils";

/**
 * ⌘K: one box for everything.
 *
 * The results arrive from the server already separated by source and are shown
 * that way, rather than merged into one ranked list. That is not a display
 * choice — every source has a different rule about who may see it, and keeping
 * them apart is what lets each be fenced by itself. A single list would invite
 * a single query, and the first person to add a source would have to rediscover
 * four authorization rules to keep it honest.
 *
 * No message bodies beyond a one-line snippet: this is for finding a thing, not
 * for reading it somewhere it wasn't meant to be read.
 */

/**
 * What you can do from here, as opposed to what you can find.
 *
 * Shown when the box is empty, which is the moment somebody opened it without
 * knowing what they wanted yet — and hidden as soon as they type, because from
 * then on they are looking for something and a list of actions is in the way.
 *
 * Each one hands off to the screen that already knows how to do it rather than
 * reimplementing creation in a dialog: the tree knows where a folder goes and
 * what it may be called, and a second place that also decided that would be a
 * second place to get it wrong.
 */
const ACCIONES = [
  { key: "task", labelKey: "common:palette.newTask", icon: Plus, to: "/my-work?new=1" },
  { key: "space", labelKey: "common:palette.newSpace", icon: Boxes, to: "/my-work?newSpace=1" },
  // No "new folder" or "new list" here. Both need a parent, and a palette entry
  // that then asks "inside what?" would be a second place deciding something
  // the tree already decides — with its own idea of what is allowed. The tree
  // is two clicks away and knows the answer.
] as const;

const ICONS: Record<SearchKind, typeof Search> = {
  tasks: KanbanSquare,
  docs: FileText,
  channels: Hash,
  dms: MessageSquare,
  notes: NotebookPen,
  people: User,
};

export default function CommandPalette({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (v: boolean) => void;
}) {
  const { t } = useT();
  const [q, setQ] = useState("");
  const [res, setRes] = useState<SearchSection[]>([]);
  const [loading, setLoading] = useState(false);
  const orgId = useOrgsStore((s) => s.currentOrgId);
  const locale = useLocaleStore((s) => s.resolved);
  const navigate = useNavigate();
  const pedido = useRef(0);

  useEffect(() => {
    if (!open) {
      setQ("");
      setRes([]);
      return;
    }
  }, [open]);

  useEffect(() => {
    if (!open || q.trim().length < 2) {
      setRes([]);
      return;
    }
    // Debounced, and every answer carries the number of the request that asked
    // for it: typing fast otherwise lets a slow early reply land on top of a
    // later one, and the list shows results for a query nobody is looking at.
    const mio = ++pedido.current;
    const t = setTimeout(async () => {
      setLoading(true);
      try {
        const found = await askOrg<SearchSection[]>({ ask: "search", query: q, locale, groups: false });
        if (mio === pedido.current) setRes(found);
      } catch {
        if (mio === pedido.current) setRes([]);
      } finally {
        if (mio === pedido.current) setLoading(false);
      }
    }, 180);
    return () => clearTimeout(t);
  }, [q, open, orgId, locale]);

  // En la org de lo encontrado: un directo de otra org se abre en la suya.
  const ir = (link: string, org?: string) => {
    onOpenChange(false);
    goInOrg(navigate, link, org);
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="top-[15%] max-w-xl translate-y-0 gap-0 p-0" showCloseButton={false}>
        <div className="flex items-center gap-2 border-b px-3">
          <Search className="size-4 shrink-0 text-muted-foreground" />
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={t("common:palette.searchPlaceholder")}
            aria-label={t("common:palette.search")}
            className="h-11 w-full bg-transparent text-sm outline-none"
          />
          {loading && <Loader2 className="size-4 shrink-0 animate-spin text-muted-foreground" />}
        </div>

        <div className="max-h-[60vh] overflow-y-auto p-1">
          {q.trim().length < 2 ? (
            <>
              <p className="px-3 py-1 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                {t("common:palette.create")}
              </p>
              {ACCIONES.map((a) => (
                <button
                  key={a.key}
                  onClick={() => ir(a.to)}
                  className="flex w-full items-center gap-2 rounded px-3 py-1.5 text-left text-sm hover:bg-accent"
                >
                  <a.icon className="size-3.5 shrink-0 text-muted-foreground" />
                  <span className="flex-1">{t(a.labelKey)}</span>
                  <CornerDownLeft className="size-3 text-muted-foreground" />
                </button>
              ))}
              <p className="px-3 pb-2 pt-3 text-center text-xs text-muted-foreground">
                {t("common:palette.typeTwoLetters")}
              </p>
            </>
          ) : res.length === 0 && !loading ? (
            <p className="px-3 py-6 text-center text-xs text-muted-foreground">{t("common:palette.nothingFound")}</p>
          ) : (
            res.map((section) => {
              const Icon = ICONS[section.kind];
              return (
                <section key={section.kind} className="mb-1">
                  <p className="px-3 py-1 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                    {section.label}
                  </p>
                  {section.rows.map((row) => (
                    <button
                      key={row.key}
                      onClick={() => ir(row.link, row.orgId ?? undefined)}
                      className={cn(
                        "flex w-full items-start gap-2 rounded px-3 py-1.5 text-left text-sm",
                        "hover:bg-accent",
                      )}
                    >
                      <Icon className="mt-0.5 size-3.5 shrink-0 text-muted-foreground" />
                      <span className="min-w-0 flex-1">
                        <span className="flex items-center gap-2">
                          <span className="min-w-0 flex-1 truncate">{row.title}</span>
                          {row.place && (
                            <span className="max-w-[45%] shrink-0 truncate text-xs text-muted-foreground">
                              {row.place}
                            </span>
                          )}
                        </span>
                        {row.snippet.length > 0 && (
                          <span className="mt-0.5 line-clamp-2 text-xs text-muted-foreground">
                            {row.snippet.map((part, i) =>
                              part.found ? (
                                <mark
                                  key={i}
                                  className="rounded-sm bg-yellow-200/70 px-0.5 text-foreground dark:bg-yellow-500/30"
                                >
                                  {part.text}
                                </mark>
                              ) : (
                                part.text
                              ),
                            )}
                          </span>
                        )}
                      </span>
                    </button>
                  ))}
                </section>
              );
            })
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
