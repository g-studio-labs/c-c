import type { PageTab, TabView } from "cac-web";
import { useCallback, useEffect, useState } from "react";

import { act } from "@/lib/core/comms";

/**
 * Una pestaña paginada del canal: Multimedia, Enlaces y lo que se busca en la
 * conversación. Las páginas las pega el core (`channel_tabs.rs`), que además
 * tira la que llega cuando ya se mira otro canal u otra búsqueda.
 */
export function useTabPage<T>(spaceId: string, tab: PageTab, query = "") {
  const [view, setView] = useState<TabView<T>>({ rows: [], hasMore: true });
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(false);

  const read = useCallback(async (asked: Promise<TabView<T> | null>) => {
    setLoading(true);
    try {
      const next = await asked;
      if (!next) return;
      setView(next);
      setError(false);
    } catch {
      // Sin toast: esto pasa al cambiar de pestaña, y un aviso que se va solo
      // deja la pantalla en blanco sin decir por qué.
      setError(true);
    }
    setLoading(false);
  }, []);

  useEffect(() => {
    setView({ rows: [], hasMore: true });
    void read(act<TabView<T> | null>({ do: "openTab", tab, spaceId, query: query.trim() }));
  }, [spaceId, tab, query, read]);

  const more = () => void read(act<TabView<T> | null>({ do: "moreOfTab", tab }));
  return { items: view.rows, loading, error, hasMore: view.hasMore && !error, more };
}
