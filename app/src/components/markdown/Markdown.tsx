import { slugify } from "@/lib/headings";
import { useT } from "@/lib/i18n";
import { createContext, createElement, useContext, useMemo, useState, type ReactNode } from "react";
import ReactMarkdown, { defaultUrlTransform, type Components } from "react-markdown";
import { isPageHref } from "./page-block";
import MermaidDiagram from "@/components/markdown/MermaidDiagram";
import remarkGfm from "remark-gfm";
import rehypeRaw from "rehype-raw";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";
import { openExternal } from "@/lib/platform";
import { FileText, ImageOff, Paperclip } from "lucide-react";
import { cn } from "@/lib/utils";
import { attachmentPath, isPdfAttachment, mediaSrc, openAttachment } from "@/lib/media";
import { mediaCredential, useMediaFailure } from "@/lib/media-failure";
import Lightbox from "@/components/Lightbox";
import PdfPreview from "@/components/PdfPreview";
import PdfCard from "@/components/PdfCard";
import ZipPreview from "@/components/ZipPreview";
import ZipCard from "@/components/ZipCard";
import { isZipAttachment } from "@/lib/zip";
import RepoInclude from "@/components/docs/RepoInclude";
import { matchRepoBlobUrl } from "@/lib/repo-links";
import { sectionsByLine } from "@/lib/doc-sections";
import { remarkPointMarkers } from "@/lib/point-marker";
import { docRefFromHref } from "@/components/markdown/card-menu";
import type { DocSection, TaskDocPage } from "@/types/task";

/**
 * Read-only markdown. Used wherever stored markdown is displayed (task
 * descriptions, comments, report bodies) so authoring and reading agree on one
 * format.
 *
 * Raw HTML is off by default, and that default is load-bearing: a report's
 * description and comments are written by whoever hits the widget — people
 * outside the company — and rendering their HTML inside the app's own webview
 * would be an XSS foothold next to Tauri's IPC.
 *
 * `allowHtml` opts in, and only notes use it: they are private and written by
 * their owner. Even there the HTML goes through a sanitizer, because "I wrote
 * it" stops being true the moment content is pasted in from somewhere else —
 * a migration from another tool, for instance.
 */

// Collapsible sections are the reason allowHtml exists: markdown has no toggle,
// but <details>/<summary> is the standard way to write one and survives a round
// trip through the file, so exporting a note to .md keeps them.
const noteSchema = {
  ...defaultSchema,
  tagNames: [...(defaultSchema.tagNames ?? []), "details", "summary", "point-chip"],
  // La ficha de un punto (la deja remarkPointMarkers) sólo conserva un id con
  // forma de punto; un <point-chip> escrito a mano con otra cosa pierde el atributo.
  attributes: {
    ...defaultSchema.attributes,
    "point-chip": [["dataPointId", /^[0-9A-Za-z][0-9A-Za-z.-]{0,19}$/]],
  },
};
/**
 * Deja pasar el esquema `cac:`, y nada más que eso.
 *
 * react-markdown vacía por defecto el `href` de cualquier protocolo que no
 * reconoce, y `cac:` es uno de los nuestros: es como este repo apunta a algo de
 * dentro desde dentro de un cuerpo (`domain/mention.go`, `domain/refs.go`). Sin
 * esta excepción el enlace llega con `href=""`, así que `onInternalLink` no ve
 * nada que reclamar y el clic se cae a la rama de los adjuntos — que es donde
 * estaban cayendo ya las menciones, calladamente, desde que se escribieron.
 *
 * El resto sigue pasando por el transformador de siempre: esto **añade** un
 * esquema inerte, no abre la puerta a `javascript:`.
 */
function urlTransform(url: string): string {
  return url.startsWith("cac:") ? url : defaultUrlTransform(url);
}

/**
 * El texto de un bloque ```mermaid, o null si el `<pre>` es otra cosa. Del
 * árbol (hast) y no de los hijos ya pintados: ahí la clase del lenguaje está
 * sin ambigüedad en el `<code>` de dentro.
 */
export function mermaidSource(node: unknown): string | null {
  const pre = node as { children?: { tagName?: string; properties?: { className?: unknown }; children?: { value?: string }[] }[] } | undefined;
  const code = pre?.children?.find((c) => c.tagName === "code");
  const clases = code?.properties?.className;
  const lista = Array.isArray(clases) ? clases.map(String) : typeof clases === "string" ? clases.split(" ") : [];
  if (!lista.includes("language-mermaid")) return null;
  const texto = (code?.children ?? []).map((c) => c.value ?? "").join("");
  return texto.replace(/\n$/, "");
}

/**
 * Si un párrafo no es más que un enlace a un .md en GitHub, su URL. Lo que se
 * pega solo en su línea es lo que se quiere ver entero; un enlace en mitad de
 * una frase es una referencia, y se queda como enlace.
 */
export function loneLink(node: unknown): string | null {
  const p = node as { children?: { type: string; tagName?: string; value?: string; properties?: { href?: unknown } }[] } | undefined;
  const kids = (p?.children ?? []).filter((c) => !(c.type === "text" && !c.value?.trim()));
  if (kids.length !== 1 || kids[0].tagName !== "a") return null;
  const href = kids[0].properties?.href;
  return typeof href === "string" && matchRepoBlobUrl(href) ? href : null;
}

/** Si un párrafo no es más que un enlace a otra página de la app. */
export function lonePageLink(node: unknown): boolean {
  const p = node as { children?: { type: string; tagName?: string; value?: string; properties?: { href?: unknown } }[] } | undefined;
  const kids = (p?.children ?? []).filter((c) => !(c.type === "text" && !c.value?.trim()));
  return kids.length === 1 && kids[0].tagName === "a" && isPageHref(kids[0].properties?.href);
}

export default function Markdown({
  children,
  className,
  onInternalLink,
  allowHtml = false,
  imageSrc,
  includes = false,
  sections,
  sectionMark,
  pointChip,
  docPages,
}: {
  /**
   * Live-resolved documentation pages for the surrounding task. When present,
   * matching page links render as chips displaying the current page title.
   */
  docPages?: TaskDocPage[];
  /**
   * Qué se pinta donde la página tiene un marcador de punto (`[[1.1 aprobar]]`).
   * Sin esto, una ficha pequeña con el id: el marcador crudo es ruido en una
   * tabla, y aquí lo leen también las vistas de miembro.
   */
  pointChip?: (id: string) => ReactNode;
  /**
   * Las secciones del documento, con su id (ver `DocSection`). Con ellas,
   * cada título lleva `data-section-id` —a donde salta un enlace a una
   * sección— y, si se da `sectionMark`, lo que se pinta a su lado.
   */
  sections?: DocSection[];
  sectionMark?: (s: DocSection) => ReactNode;
  /**
   * Reescribe el `src` de una imagen antes de pedirla: un .md del repo pide
   * las suyas relativas a su ruta (ver `repoImageSrc`).
   */
  imageSrc?: (src: string) => string | null;
  /**
   * Un párrafo que sólo es la URL de GitHub de un .md de un repo de la org se
   * pinta con su contenido (el «include» de Confluence; ver `RepoInclude`).
   * Sólo en documentación, y nunca dentro de un include.
   */
  includes?: boolean;
  children: string;
  className?: string;
  /** Render a sanitized subset of raw HTML — collapsible sections. Notes only. */
  allowHtml?: boolean;
  /**
   * Handles an href before it falls through to the attachment/browser paths
   * below. Return true to say "handled, stop here". Used by notes to route a
   * `[Title](/notes/<id>)` link to `navigate()` instead of the OS browser —
   * kept as a prop rather than importing react-router here, since this
   * component is shared by reports and tasks too.
   */
  onInternalLink?: (href: string) => boolean;
}) {
  const { t } = useT();
  const byLine = useMemo(() => sectionsByLine(children, sections), [children, sections]);
  const docPageById = useMemo(
    () => new Map((docPages ?? []).map((p) => [p.pageId, p])),
    [docPages],
  );
  const heading = (level: number) =>
    function Heading({ children, node }: { children?: ReactNode; node?: HastNode }) {
      // Los títulos llevan ancla, con **la misma** función que usa el índice
      // de un documento: si cada uno calculara su slug, el índice apuntaría a
      // anclas que no existen. Inofensivo donde no se usa. Con la ficha de un
      // punto dentro, el ancla sale del texto: la ficha no es parte del título.
      const withChip = node?.children?.some((c) => c.tagName === "point-chip");
      const id = slugify(withChip ? hastText(node) : String(children));
      const line = node?.position?.start.line;
      const sec = line ? byLine.get(line) : undefined;
      return createElement(
        `h${level}`,
        { id, "data-section-id": sec?.id },
        children,
        sec && sectionMark ? sectionMark(sec) : null,
      );
    };
  const [zoomed, setZoomed] = useState<{ src: string; alt: string } | null>(null);
  const [pdf, setPdf] = useState<{ url: string; fileName: string } | null>(null);
  const [zip, setZip] = useState<{ url: string; fileName: string } | null>(null);

  const drawn: Drawn = {
    h1: heading(1),
    h2: heading(2),
    h3: heading(3),
    h4: heading(4),
    h5: heading(5),
    h6: heading(6),
    // Links must not navigate the webview away from the app; hand them to
    // the OS browser instead.
    a: ({ href, children }) => {
      const docRef = href && docPages ? docRefFromHref(href) : null;
      const livePage = docRef?.page ? docPageById.get(docRef.page) : undefined;
      if (href && livePage) {
        const liveTitle = livePage.title || t("work:docs.untitled");
        const tooltip = livePage.path ? `${livePage.path} › ${liveTitle}` : liveTitle;
        return (
          <a
            href={href}
            title={tooltip}
            data-doc-page-chip="true"
            data-page-id={livePage.pageId}
            onClick={(e) => {
              e.preventDefault();
              onInternalLink?.(href);
            }}
            className="mx-0.5 inline-flex max-w-full items-center gap-1 rounded-md border bg-muted/60 px-1.5 py-0.5 align-baseline text-xs font-medium text-foreground no-underline transition-colors hover:bg-accent"
          >
            <FileText className="size-3 shrink-0 text-muted-foreground" />
            <span className="truncate">{liveTitle}</span>
          </a>
        );
      }
      // A file reads differently from a link to somewhere: it downloads
      // and opens in another program. Marking it says so before it's
      // clicked, instead of leaving a PDF looking like a web address.
      const isFile = !!href && !!attachmentPath(href);
      const label = children?.toString() ?? "file";
      const isPdf = isPdfAttachment(href, label);
      const isZip = isZipAttachment(href, label);
      // Un PDF adjunto se ve como tarjeta con su primera página, como en
      // Slack, y no como un enlace con su nombre.
      if (isPdf && href) {
        return <PdfCard key={href} url={href} fileName={label} onOpen={() => setPdf({ url: href, fileName: label })} />;
      }
      if (isZip && href) {
        return <ZipCard key={href} fileName={label} onOpen={() => setZip({ url: href, fileName: label })} />;
      }
      return (
        <a
          href={href}
          title={isPdf ? t("common:last.preview") : isFile ? t("common:last.openWithSystem") : undefined}
          onClick={(e) => {
            e.preventDefault();
            if (!href) return;
            if (onInternalLink?.(href)) return;
            // A PDF stays in the app; everything else goes out to the OS,
            // which knows what to do with it and we don't.
            if (isPdf) {
              setPdf({ url: href, fileName: label });
              return;
            }
            // Attachments are downloaded by Rust (with the header) and opened
            // by the OS; external links go straight to the browser.
            openAttachment(href, label).catch(() => {
              const target = mediaSrc(href);
              if (target) openExternal(target).catch(() => window.open(target, "_blank"));
            });
          }}
          className="text-primary underline decoration-primary/40 hover:decoration-primary"
        >
          {isFile && <Paperclip className="mr-0.5 inline size-3 align-[-0.1em]" />}
          {children}
        </a>
      );
    },
    // Un bloque ```mermaid se dibuja (ver `MermaidDiagram`); el resto
    // de bloques de código siguen como siempre.
    pre: ({ children, node, ...rest }) => {
      const codigo = mermaidSource(node);
      if (codigo !== null) return <MermaidDiagram source={codigo} />;
      return <pre {...rest}>{children}</pre>;
    },
    // Capped at max-h-80 so a screenshot doesn't push the rest of the
    // comment off the screen; clicking it lifts that cap.
    p: ({ children, node, ...rest }) => {
      const href = includes ? loneLink(node) : null;
      if (href) return <RepoInclude key={href} href={href}>{children}</RepoInclude>;
      // Un enlace a otra página, solo en su línea: bloque de página, como
      // en el editor (ver `page-block.ts`).
      if (!docPages && lonePageLink(node)) return <p {...rest} className="page-block">{children}</p>;
      // Con lo que traiga (un `<p align="center">` de un README).
      return <p {...rest}>{children}</p>;
    },
    // Una celda dice a sus imágenes que van en una tabla: ahí son
    // miniaturas (una columna «hoy | propuesta» las pone lado a lado).
    td: ({ node: _node, ...rest }) => (
      <InCell.Provider value={true}>
        <td {...rest} />
      </InCell.Provider>
    ),
    th: ({ node: _node, ...rest }) => (
      <InCell.Provider value={true}>
        <th {...rest} />
      </InCell.Provider>
    ),
    img: ({ src, alt, width, height }) => (
      <Imagen
        url={typeof src === "string" ? (imageSrc ? (imageSrc(src) ?? undefined) : src) : undefined}
        alt={alt ?? ""}
        width={width}
        height={height}
        onZoom={setZoomed}
      />
    ),
  };

  return (
    <PointChipRender.Provider value={pointChip}>
      <DrawnBy.Provider value={drawn}>
        <div className={cn("md-body text-sm leading-relaxed", className)}>
          {zoomed && <Lightbox {...zoomed} onClose={() => setZoomed(null)} />}
          {pdf && <PdfPreview {...pdf} onClose={() => setPdf(null)} />}
          {zip && <ZipPreview {...zip} onClose={() => setZip(null)} />}
          <ReactMarkdown
            urlTransform={urlTransform}
            remarkPlugins={[remarkGfm, remarkPointMarkers]}
            // Order matters: raw HTML is parsed first, then stripped down to the
            // allowlist. Skipping the sanitizer would hand every pasted <script> a
            // home.
            rehypePlugins={allowHtml ? [rehypeRaw, [rehypeSanitize, noteSchema]] : []}
            components={SLOTS}
          >
            {children}
          </ReactMarkdown>
        </div>
      </DrawnBy.Provider>
    </PointChipRender.Provider>
  );
}

interface HastNode {
  position?: { start: { line: number } };
  tagName?: string;
  value?: string;
  children?: HastNode[];
}

/** El texto de un nodo del árbol, sin las fichas de punto. */
function hastText(node?: HastNode): string {
  if (!node || node.tagName === "point-chip") return "";
  return node.value ?? (node.children ?? []).map(hastText).join("");
}

/**
 * El elemento `point-chip` que deja `remarkPointMarkers`. Es un componente de
 * **tipo fijo** que lee de un contexto cómo pintar la ficha: si cada
 * render creara su propio componente, React lo tomaría por otro y volvería a
 * montar todas las fichas, con un clic en vuelo sobre un botón ya soltado.
 */
const PointChipRender = createContext<((id: string) => ReactNode) | undefined>(undefined);

function PointChipSlot({ "data-point-id": id }: { "data-point-id"?: string }) {
  const render = useContext(PointChipRender);
  if (!id) return null;
  return <>{render ? render(id) : <PlainChip id={id} />}</>;
}

// No es una etiqueta conocida, así que sus tipos no la nombran: de ahí el `unknown`.
const POINT_CHIP_COMPONENTS = { "point-chip": PointChipSlot } as unknown as Components;

const TAGS = ["h1", "h2", "h3", "h4", "h5", "h6", "a", "pre", "p", "td", "th", "img"] as const;
type Drawn = Required<Pick<Components, (typeof TAGS)[number]>>;

/** How each tag of this text is drawn, as of the last render. */
const DrawnBy = createContext<Drawn | null>(null);

/**
 * One component of a fixed type for each tag, for the same reason as the chips:
 * with one made in each render, React took the whole text down and put it up
 * again every time: the PDF of one message was asked for three times, and its
 * card went blank in between. What draws a tag can have no hooks of its own.
 */
function slotFor(tag: (typeof TAGS)[number]) {
  return function Slot(props: object) {
    const draw = useContext(DrawnBy)?.[tag] as ((props: object) => ReactNode) | undefined;
    return <>{draw?.(props)}</>;
  };
}

const SLOTS = { ...POINT_CHIP_COMPONENTS, ...Object.fromEntries(TAGS.map((tag) => [tag, slotFor(tag)])) } as Components;

/** La ficha de un punto donde nadie responde: sólo dice cuál es. */
function PlainChip({ id }: { id: string }) {
  return (
    <span className="mx-0.5 inline-flex items-center rounded-md border bg-muted/50 px-1.5 text-xs font-medium text-muted-foreground tabular-nums">
      {id}
    </span>
  );
}

/**
 * The full-size view of one image.
 *
 * Portalled to `document.body` on purpose: a `fixed` overlay rendered in place
 * would be trapped by any ancestor with a transform or its own scroll — and
 * comments live inside exactly that kind of drawer.
 */

/** Si lo que se pinta está dentro de una celda de tabla. */
const InCell = createContext(false);

/** El tope de alto de una imagen en una celda: una miniatura, que abre entera al pulsarla. */
const CELL_IMAGE_MAX = "max-h-40";

/**
 * Una imagen del texto, y qué se enseña cuando ya no está.
 *
 * Un `<img>` que no carga sale como un icono roto: no dice qué falta, ni que
 * faltaba a propósito, ni que alguien lo borró. Y donde más se ve es en un
 * reporte, que es el artefacto que se lee meses después.
 *
 * El fallo se detecta al cargar y no antes porque no hay forma de saberlo antes:
 * la única prueba de que un adjunto sigue existiendo es pedirlo.
 */
function Imagen({
  url,
  alt,
  width,
  height,
  onZoom,
}: {
  /** As it is stored: the credential goes on here, so that another try takes the new one. */
  url?: string;
  alt: string;
  /** Los de un `<img width=…>` de un README: quien lo escribió eligió el tamaño. */
  width?: number | string;
  height?: number | string;
  onZoom: (v: { src: string; alt: string }) => void;
}) {
  const { t } = useT();
  const [failed, fail] = useMediaFailure(url);
  const inCell = useContext(InCell);
  const credential = mediaCredential();
  const src = mediaSrc(url);

  if (!src || failed) {
    return (
      <span className="my-2 inline-flex items-center gap-1.5 rounded-md border border-dashed px-2 py-1 text-xs text-muted-foreground">
        <ImageOff className="size-3.5 shrink-0" />
        {/* El texto alternativo si lo hay: quien escribió «captura del error»
            dejó ahí la única pista de qué se perdió. */}
        {alt ? t("common:last.imageGoneNamed", { name: alt }) : t("common:last.imageGone")}
      </span>
    );
  }

  return (
    <img
      src={src}
      alt={alt}
      width={width}
      height={height}
      loading="lazy"
      onError={() => fail(credential)}
      onClick={(e) => {
        // Dentro de un enlace (una insignia, un logo que lleva a su web), el
        // clic es del enlace, no de ampliarla.
        if ((e.target as HTMLElement).closest("a")) return;
        onZoom({ src, alt });
      }}
      className={cn(
        "my-2 cursor-zoom-in rounded-md border object-contain",
        // Con tamaño puesto a mano, ése manda; sin él, el tope de siempre.
        width || height ? "max-w-full" : inCell ? CELL_IMAGE_MAX : "max-h-80",
        // Una imagen en un enlace va en línea y sin marco: es una insignia o
        // un logo, y una fila de ellas tiene que quedar en una fila.
        "[a_&]:my-0 [a_&]:inline [a_&]:cursor-pointer [a_&]:rounded-none [a_&]:border-0 [a_&]:align-middle",
      )}
    />
  );
}
