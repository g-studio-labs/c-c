import { Fragment, useMemo } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";

import { copyText } from "@/lib/clipboard";
import { useT } from "@/lib/i18n";
import { requestSegments } from "@/lib/linkify";
import { isTauri, openExternal, openLocalPath } from "@/lib/platform";

const LINK = "text-primary underline-offset-2 hover:underline cursor-pointer";

/**
 * Un texto del pedido con sus enlaces vivos: direcciones al navegador, rutas de
 * la app dentro, y rutas de ficheros al sistema (sólo en escritorio: en la web
 * la ruta es de otra máquina, y se deja como código que se copia). Lo que se
 * copia con el botón de un bloque de comando es el texto crudo, no esto.
 */
export default function RequestText({ text, inButton }: { text: string; inButton?: boolean }) {
  const { t } = useT();
  const navigate = useNavigate();
  const parts = useMemo(() => requestSegments(text), [text]);
  // Dentro de un botón (la consecuencia de una opción) un `<a>` no es válido y
  // pulsarlo elegiría la opción: se pinta un `span` que no deja pasar el clic.
  const Link = ({ onOpen, ...rest }: { onOpen: () => void; href: string; title?: string; className: string; children: React.ReactNode }) =>
    inButton ? (
      <span
        role="link"
        tabIndex={0}
        title={rest.title ?? rest.href}
        className={rest.className}
        onClick={(e) => { e.preventDefault(); e.stopPropagation(); onOpen(); }}
        onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); onOpen(); } }}
      >
        {rest.children}
      </span>
    ) : (
      <a href={rest.href} title={rest.title} className={rest.className} onClick={(e) => { e.preventDefault(); onOpen(); }}>
        {rest.children}
      </a>
    );

  return (
    <>
      {parts.map((part, i) => {
        switch (part.kind) {
          case "text":
            return <Fragment key={i}>{part.text}</Fragment>;
          case "url":
            return (
              <Link key={i} href={part.url} className={LINK} onOpen={() => void openExternal(part.url).catch(() => {})}>
                {part.url}
              </Link>
            );
          case "route":
            return (
              <Link key={i} href={part.route} className={LINK} onOpen={() => navigate(part.route)}>
                {part.shown}
              </Link>
            );
          case "path":
            return isTauri ? (
              <Link key={i} href={part.path} title={t("work:requests.revealPath")} className={LINK} onOpen={() => void openLocalPath(part.path)}>
                {part.shown}
              </Link>
            ) : (
              <code
                key={i}
                className="cursor-copy rounded bg-muted px-1"
                title={part.path}
                onClick={(e) => { e.stopPropagation(); void copyText(part.path).then(() => toast.success(t("work:requests.pathCopied")));}}
              >
                {part.shown}
              </code>
            );
        }
      })}
    </>
  );
}
