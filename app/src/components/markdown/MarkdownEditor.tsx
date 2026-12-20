import { DocSkeleton } from "@/components/ui/skeletons";
import { useT } from "@/lib/i18n";
import i18next from "i18next";
import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState } from "react";
import { EditorContent, useEditor, useEditorState, type Editor } from "@tiptap/react";
import DragHandle from "@tiptap/extension-drag-handle-react";
import StarterKit from "@tiptap/starter-kit";
import Link from "@tiptap/extension-link";
import Image from "@tiptap/extension-image";
import TaskList from "@tiptap/extension-task-list";
import TaskItem from "@tiptap/extension-task-item";
import { Markdown } from "tiptap-markdown";
import {
  Bold,
  Italic,
  Code,
  List,
  ListOrdered,
  ListChecks,
  Quote,
  Link2,
  Paperclip,
  Heading2,
  ChevronRight,
  GripVertical,
  Table as TableIcon,
  Loader2,
} from "lucide-react";
import { toast } from "sonner";
import { cn } from "@/lib/utils";
import { usePrompt } from "@/components/PromptDialog";
import { useOptionalConfirm } from "@/components/ConfirmDialog";
import { attachmentPath, linkClickAction, mediaSrc, openAttachment } from "@/lib/media";
import PdfPreview from "@/components/PdfPreview";
import ZipPreview from "@/components/ZipPreview";
import { PdfCards } from "./pdf-cards";
import { looksLikeStrippedImage, readClipboardImage } from "@/lib/clipboard";
import { acceptFileDrag, carriesFiles, readDropped, takeTransfer } from "@/lib/dropped";
import { collapsibleExtensions } from "./details";
import { tableExtensions } from "./table";
import { DiagramCodeBlock } from "./code-block";
import TableToolbar from "./TableToolbar";
import LinkBubble from "./link-bubble";
import { EnviarConEnter } from "@/components/markdown/send-on-enter";
import { SlashMenu, type CreatedPage } from "./slash-menu";
import { PageBlock } from "./page-block";
import { DragSource } from "./drag-source";
import { HeadingFold, canFold, isHeadingFolded, toggleHeadingFold } from "./heading-fold";
import { CardMenu, type CardRef } from "./card-menu";
import { PageMenu, type DocLinkRef } from "@/components/markdown/page-menu";
import { MentionMenu, type PersonRef } from "./mention-menu";

/**
 * WYSIWYG editor whose stored value is **markdown**, not HTML or ProseMirror
 * JSON. That keeps descriptions readable by everything else (exports, the MCP
 * server, plain `grep`) instead of only by the editor that wrote them.
 *
 * The extension set is deliberately limited to what markdown can express: any
 * richer node (text colour, custom blocks) would be silently lost on the next
 * round-trip, so it isn't offered in the first place.
 */
/**
 * A `blob:`/`data:` image only exists inside the page that created it. Persisting
 * one stores a reference that renders in the current editor session and nowhere
 * ever again — which is exactly how a pasted image silently vanished. Anything
 * local is dropped here, at the single point where markdown leaves the editor.
 */
const LOCAL_IMAGE = /!\[[^\]]*\]\((?:blob|data):[^)]*\)/g;

/** tiptap-markdown augments `editor.storage` at runtime but ships no types. */
function getMarkdown(editor: Editor): string {
  const storage = editor.storage as unknown as {
    markdown?: { getMarkdown: () => string };
  };
  const md = (storage.markdown?.getMarkdown() ?? "").replace(LOCAL_IMAGE, "");
  // Belt and braces: whatever route an absolute/tokenized attachment URL took to
  // get here, it leaves as the canonical path.
  return md.replace(/(!?\[[^\]]*\]\()([^)\s]+)/g, (whole, head: string, url: string) => {
    const path = attachmentPath(url);
    return path ? head + path : whole;
  });
}

/**
 * A source that only resolves inside this page/session. Anything matching this
 * has to be uploaded before it can be stored, or it renders exactly once and
 * never again.
 */
const LOCAL_SRC = /^(blob:|data:|file:|webkit-fake-url:)/;
const isLocalSrc = (src: unknown): src is string =>
  typeof src === "string" && LOCAL_SRC.test(src);

/** Local image sources inside a pasted HTML fragment (either quote style). */
function localImageURLs(html: string): string[] {
  if (!html) return [];
  const out: string[] = [];
  for (const m of html.matchAll(/<img[^>]*\ssrc=["']([^"']+)["']/g)) {
    if (isLocalSrc(m[1])) out.push(m[1]);
  }
  return out;
}

export interface MarkdownEditorProps {
  value: string;
  onChange: (markdown: string) => void;
  placeholder?: string;
  /** Uploads a pasted/dropped file and returns its public URL. */
  onUpload?: (file: File) => Promise<{ url: string; fileName: string } | null>;
  /**
   * Hands pasted or dropped files to the caller instead of uploading them and
   * embedding a URL. Takes precedence over onUpload.
   *
   * Reports need this: their images are served through short-lived signed URLs
   * — the person who filed the report has no account, so a signature stands in
   * for auth — and a signed URL baked into a stored markdown body would expire.
   * They keep the files as rows attached to the comment, so the composer wants
   * the File, not a link.
   */
  onFiles?: (files: File[]) => void;
  /**
   * Offers collapsible sections, stored as `<details>`/`<summary>` — see
   * ./details.ts.
   *
   * Off by default, and that default is the security boundary: reports are
   * written by whoever hits the widget, and their markdown is rendered inside
   * this app's webview next to Tauri's IPC. Only content written by the team
   * (notes, the docs on spaces and lists) turns this on.
   *
   * Read once, when the editor is built — like every other option here, it
   * can't be flipped on a mounted editor.
   */
  collapsible?: boolean;
  /**
   * Block-level editing affordances: the `/` command menu and a handle to drag
   * blocks around.
   *
   * Kept apart from `collapsible` because they answer different questions.
   * `collapsible` changes what can end up in the stored markdown; this one is
   * only about how it's typed, so it can be turned on anywhere without
   * widening what the document may contain.
   */
  blockTools?: boolean;
  /**
   * Offers `#` to cite a card, from whatever this returns at trigger time.
   *
   * A getter and not an array: the board changes while the composer stays
   * mounted, and a snapshot taken when the editor was built would go on
   * offering the cards of a list nobody is looking at any more.
   *
   * Absent means the extension isn't loaded at all, so `#` keeps its ordinary
   * markdown meaning everywhere else.
   */
  cards?: () => CardRef[];
  /**
   * Offers `@` to name a colleague, from whatever this returns at trigger time.
   *
   * Absent means the extension isn't loaded, so `@` stays an ordinary
   * character. That default is the fence for client-visible text: a public
   * comment on a client's card must not offer to put a teammate's name in
   * something the client reads, so the caller simply doesn't pass this.
   */
  people?: () => PersonRef[];
  /**
   * Ofrece `[[` para enlazar una página de la documentación (ver
   * `page-menu.ts`). Puede ser asíncrono: busca también fuera del documento
   * abierto. Sin él, `[[` es texto corriente.
   */
  docLinks?: (query: string) => DocLinkRef[] | Promise<DocLinkRef[]>;
  className?: string;
  minHeight?: string;
  /**
   * Tope de alto, para un compositor de mensajes: más allá, el texto hace
   * scroll dentro, y las imágenes se ven en miniatura. Sin él (notas,
   * descripciones), el editor crece con lo que lleva. Una captura pegada en un
   * directo ocupaba la pantalla entera y echaba fuera la conversación (jose,
   * 6-oct-2026).
   */
  maxHeight?: string;
  /**
   * Qué hace Enter. Con esto puesto, **Enter manda** y Shift+Enter salta de
   * línea; sin ello, Enter hace lo de siempre —un párrafo nuevo—.
   *
   * Es una prop y no el comportamiento por defecto porque las dos formas son
   * correctas según dónde se escriba: en un chat, mandar con Enter es lo que
   * todo el mundo espera; en la descripción de una tarea o en una nota, mandar
   * al primer salto de línea sería insufrible.
   */
  onSubmit?: () => void;
  autoFocus?: boolean;
  /**
   * Un clic en un enlace (que no sea un adjunto) pasa primero por aquí: las
   * notas y los docs navegan dentro de la app a una de sus páginas. Devolver
   * `true` es «ya está»; si no, un enlace de fuera va al navegador y uno
   * relativo se queda donde está (seguirlo recargaría la app).
   */
  onLinkClick?: (href: string) => boolean | void;
  /**
   * Ofrece `/page`: crea una subpágina de la que se edita y deja su enlace como
   * bloque de página (ver `slash-menu.ts`). Sólo con `blockTools`. Se lee al
   * construir el editor, como las demás opciones.
   */
  onCreatePage?: () => Promise<CreatedPage | null>;
}

export interface MarkdownEditorHandle {
  /** Inserts `[title](href)` as a real link node at the cursor, then a space. */
  insertLink: (title: string, href: string) => void;
  /**
   * Sube estos ficheros y los mete en el texto, como si se hubieran pegado. Lo
   * usa la zona para soltar de un canal o un directo (`FileDropZone`), que
   * recoge lo que se suelta en cualquier parte de la conversación.
   */
  insertFiles: (files: File[]) => void;
  /** Pone el cursor al final. Lo usa «Responder»: eliges a qué y escribes. */
  focus: () => void;
}

/**
 * Point every image with `src` at `to`, or delete them when `to` is null.
 * Positions are collected first: mutating while descending would invalidate them.
 */
function retargetImage(editor: Editor, src: string, to: string | null, alt: string | null) {
  const hits: { pos: number; size: number; attrs: Record<string, unknown> }[] = [];
  editor.state.doc.descendants((node, pos) => {
    if (node.type.name === "image" && node.attrs.src === src) {
      hits.push({ pos, size: node.nodeSize, attrs: node.attrs });
    }
  });
  if (hits.length === 0) return;

  const tr = editor.state.tr;
  // Back to front so earlier edits don't shift later positions.
  for (const h of hits.reverse()) {
    if (to === null) tr.delete(h.pos, h.pos + h.size);
    else tr.setNodeMarkup(h.pos, undefined, { ...h.attrs, src: to, alt: alt ?? h.attrs.alt });
  }
  editor.view.dispatch(tr);
}

const MarkdownEditor = forwardRef<MarkdownEditorHandle, MarkdownEditorProps>(function MarkdownEditor(
  {
    value,
    onChange,
    placeholder,
    onUpload,
    onFiles,
    collapsible = false,
    blockTools = false,
    cards,
    people,
    docLinks,
    className,
    minHeight = "8rem",
    maxHeight,
    autoFocus,
    onLinkClick,
    onCreatePage,
    onSubmit,
  },
  ref,
) {
  const { t } = useT();
  // Enter manda, y por eso el handler se lee por ref: se instala una vez en la
  // extensión y `send` cambia en cada render con el borrador que cierra dentro.
  const onSubmitRef = useRef(onSubmit);
  onSubmitRef.current = onSubmit;
  // The paste/drop handlers live inside the editor's own options, so they can't
  // close over `editor` itself — that would be a circular reference (and an
  // untypeable one). They read it back through this ref instead.
  const editorRef = useRef<Editor | null>(null);
  const uploadRef = useRef<MarkdownEditorProps["onUpload"]>(onUpload);
  uploadRef.current = onUpload;
  const filesRef = useRef<MarkdownEditorProps["onFiles"]>(onFiles);
  filesRef.current = onFiles;
  // onUpdate is wired before the sweep is defined, so it calls through a ref.
  const sweepLocalImagesRef = useRef<(() => void) | null>(null);
  const onLinkClickRef = useRef(onLinkClick);
  onLinkClickRef.current = onLinkClick;
  const onCreatePageRef = useRef(onCreatePage);
  onCreatePageRef.current = onCreatePage;
  const confirm = useOptionalConfirm();
  const confirmRef = useRef(confirm);
  confirmRef.current = confirm;
  // Si ahora mismo pasa un fichero por encima: el recuadro se resalta, para
  // que se vea dónde va a caer.
  const [fileOver, setFileOver] = useState(false);
  // Se apaga con cualquier soltado o arrastre cancelado de la ventana, en
  // captura: la zona para soltar de una conversación se lo queda sin dejarlo
  // llegar aquí, y el resaltado se quedaría encendido.
  useEffect(() => {
    if (!fileOver) return;
    const off = () => setFileOver(false);
    window.addEventListener("drop", off, true);
    window.addEventListener("dragend", off, true);
    return () => {
      window.removeEventListener("drop", off, true);
      window.removeEventListener("dragend", off, true);
    };
  }, [fileOver]);
  // El bloque bajo el asa de arrastrar (si es un encabezado, el asa ofrece
  // plegarlo), y si se está arrastrando: mientras, el bloque de origen se
  // atenúa (antes no se notaba si se estaba arrastrando algo). El de origen
  // lo marca ProseMirror: al empezar, el asa lo selecciona como nodo
  // (`ProseMirror-selectednode`); ver el CSS de `[data-dragging]`.
  const [handleAt, setHandleAt] = useState<{ pos: number; heading: boolean } | null>(null);
  const [dragging, setDragging] = useState(false);
  // El PDF adjunto que se está viendo, en el visor de la app.
  const [pdf, setPdf] = useState<{ url: string; fileName: string } | null>(null);
  const [zip, setZip] = useState<{ url: string; fileName: string } | null>(null);

  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        heading: { levels: [1, 2, 3] },
        // Markdown has no notion of these, so leave them out entirely.
        horizontalRule: {},
        // StarterKit ships Link; configuring ours below without disabling it
        // registered the extension twice ("Duplicate extension names found").
        link: false,
        // El nuestro, que dibuja los ```mermaid (ver ./code-block.tsx).
        codeBlock: false,
        // Dónde cae un bloque al arrastrarlo: una raya del color de la app,
        // gruesa. La de por defecto (negra, 1 px) no se veía en el tema oscuro.
        dropcursor: { color: "var(--primary)", width: 3, class: "drop-cursor" },
      }),
      DiagramCodeBlock,
      Link.configure({ openOnClick: false, autolink: true }),
      // Un PDF adjunto, con su tarjeta (primera página) debajo del enlace.
      PdfCards.configure({
        onOpen: (p) => setPdf(p),
        // Sin diálogo (pruebas, o el editor fuera de la app), se quita sin más.
        confirmRemove: (name) =>
          confirmRef.current
            ? confirmRef.current({
                title: i18next.t("common:last.removePdfTitle", { name }),
                description: i18next.t("common:last.removePdfBody"),
                confirmText: i18next.t("common:last.removePdf"),
                destructive: true,
              })
            : Promise.resolve(true),
      }),
      // renderHTML only touches the DOM: `node.attrs.src` keeps the canonical
      // relative path, so serializing back to markdown never leaks a token.
      Image.extend({
        renderHTML({ HTMLAttributes }) {
          return ["img", { ...HTMLAttributes, src: mediaSrc(HTMLAttributes.src as string) }];
        },
      }).configure({ inline: false }),
      TaskList,
      TaskItem.configure({ nested: true }),
      // Not behind a prop, unlike the collapsibles: a table is plain GFM
      // markdown, so it widens nothing. And it isn't optional — without these
      // nodes the schema has nowhere to put a table it was handed, so opening
      // a description that already had one and saving flattened it to
      // "ColumnaOtraunodostrescuatro". Every editor needs them for that reason
      // alone, whether or not anyone types a table into it. See ./table.ts.
      ...tableExtensions,
      ...(collapsible ? collapsibleExtensions : []),
      ...(onSubmit ? [EnviarConEnter.configure({ onSubmit: () => onSubmitRef.current?.() })] : []),
      ...(blockTools
        ? [
            SlashMenu.configure(
              onCreatePage ? { createPage: () => onCreatePageRef.current?.() ?? Promise.resolve(null) } : {},
            ),
          ]
        : []),
      PageBlock,
      ...(blockTools ? [HeadingFold, DragSource] : []),
      ...(cards ? [CardMenu.configure({ cards })] : []),
      ...(people ? [MentionMenu.configure({ people })] : []),
      ...(docLinks ? [PageMenu.configure({ links: docLinks })] : []),
      Markdown.configure({
        html: false, // never smuggle raw HTML into the stored markdown
        transformPastedText: true,
        linkify: true,
        breaks: true,
      }),
    ],
    content: value,
    autofocus: autoFocus,
    editorProps: {
      attributes: {
        class: cn(
          "prose-editor focus:outline-none",
          "text-sm leading-relaxed",
        ),
        style: `min-height:${minHeight}`,
      },
      handlePaste: (_view, event) => takePasted(event.clipboardData, true),
      handleDrop: (_view, event) => takePasted((event as DragEvent).dataTransfer, false),
      // El `click` del navegador, aparte: `handleClick` de abajo lo llama
      // ProseMirror desde el `mouseup`, y cancelar ése no cancela el clic que
      // viene después. Y los enlaces llevan `target="_blank"`, así que el
      // webview abría el del adjunto en una ventana nueva —el navegador del
      // sistema, con la app en el resumen— (jose, 6-oct-2026). Qué hace cada
      // clic lo decide `handleClick`; aquí sólo se impide que la ventana lo siga.
      handleDOMEvents: {
        // Ver acceptFileDrag: sin «copiar», WebKit no entrega el `drop`.
        dragenter: (_view, event) => {
          acceptFileDrag(event);
          return false;
        },
        dragover: (_view, event) => {
          acceptFileDrag(event);
          return false;
        },
        click: (_view, event) => {
          if ((event.target as HTMLElement)?.closest?.("a")) event.preventDefault();
          return false;
        },
      },
      // Un clic abre el enlace, como en Notion (ver `linkClickAction`); su
      // texto se edita desde la burbuja (`LinkBubble`). Con Mayúsculas el clic
      // sigue siendo de editar: es como se alarga una selección.
      //
      // Y un enlace nunca navega la ventana: el de un adjunto es una ruta
      // relativa (`/api/…/raw`), y seguirlo recargaba la app entera y la dejaba
      // en el resumen (jose, 6-oct-2026).
      handleClick: (_view, _pos, event) => {
        const anchor = (event.target as HTMLElement)?.closest("a");
        const href = anchor?.getAttribute("href");
        if (!href || event.shiftKey) return false;
        event.preventDefault();
        openLinkRef.current(href, anchor?.textContent?.trim() || "file");
        return true;
      },
    },
    onUpdate: ({ editor }) => {
      onChange(getMarkdown(editor));
      sweepLocalImagesRef.current?.();
    },
  });

  editorRef.current = editor ?? null;

  // Abrir un enlace, desde un clic o desde la burbuja. Por ref porque
  // `handleClick` se instala una vez, con el editor.
  const openLink = (href: string, label: string) => {
    const action = linkClickAction(href, label || "file");
    if (action === "preview-pdf") {
      setPdf({ url: href, fileName: label || "file" });
      return;
    }
    if (action === "preview-zip") {
      setZip({ url: href, fileName: label || "file" });
      return;
    }
    if (action === "open-file") {
      void openAttachment(href, label || "file").catch(() => {});
      return;
    }
    if (onLinkClickRef.current?.(href) === true) return;
    // Uno relativo es de la app y nadie lo ha reclamado: seguirlo recargaría.
    if (href.startsWith("/")) return;
    void openAttachment(href, label).catch(() => {});
  };
  const openLinkRef = useRef(openLink);
  openLinkRef.current = openLink;
  const prompt = usePrompt();

  useImperativeHandle(
    ref,
    () => ({
      insertLink: (title, href) => {
        const ed = editorRef.current;
        if (!ed) return;
        ed.chain()
          .focus()
          .insertContent([
            { type: "text", text: title, marks: [{ type: "link", attrs: { href } }] },
            { type: "text", text: " " },
          ])
          .run();
      },
      insertFiles: (files) => {
        editorRef.current?.commands.focus("end");
        void (async () => {
          for (const f of files) await insertUploadRef.current?.(f);
        })();
      },
      focus: () => {
        const ed = editorRef.current;
        if (!ed) return;
        // Ya, no en el siguiente frame (que es lo que hace `focus` de tiptap
        // con un editor sin foco): pasar del título al cuerpo con Enter perdía
        // las primeras letras, que caían todavía en el título.
        ed.commands.setTextSelection(ed.state.doc.content.size);
        ed.view.focus();
        ed.commands.scrollIntoView();
      },
    }),
    [],
  );

  // Every local src we've already taken charge of, so the sweep below doesn't
  // fire twice for the same image (it runs on every update).
  const claimed = useRef(new Set<string>());

  /**
   * Uploads in flight, by name.
   *
   * A count was the first attempt and it wasn't enough: attaching a big PDF sat
   * there with nothing on screen, so the button read as broken and got pressed
   * again — five copies of the same file. Naming each one makes a second press
   * a decision instead of a guess, which is why the button stays enabled.
   */
  const [uploads, setUploads] = useState<{ id: number; name: string }[]>([]);
  const nextUploadId = useRef(0);
  const startUpload = useCallback((name: string) => {
    const id = nextUploadId.current++;
    setUploads((u) => [...u, { id, name }]);
    return () => setUploads((u) => u.filter((x) => x.id !== id));
  }, []);

  /**
   * Upload any local image sitting in the document and repoint it at the stored
   * copy.
   *
   * This exists because the clipboard route can't be trusted: WebKitGTK (the
   * Tauri webview on Linux) may hand a pasted screenshot over with no usable
   * `files`/`items` and no readable HTML flavour, so `handlePaste` sees nothing
   * and ProseMirror inserts an <img src="blob:…"> on its own. Whatever path the
   * image took in, by the time it is a node in the document we can see it — and
   * the blob is still alive, so it can be fetched and uploaded.
   */
  const sweepLocalImages = useCallback(() => {
    const ed = editorRef.current;
    const up = uploadRef.current;
    if (!ed || !up) return;

    const found: string[] = [];
    const stray: [string, string][] = [];
    ed.state.doc.descendants((node) => {
      if (node.type.name !== "image") return;
      const src = node.attrs.src;
      if (isLocalSrc(src)) {
        if (!claimed.current.has(src)) found.push(src);
        return;
      }
      // renderHTML() hands the DOM an absolute, tokenized URL; a DOM round-trip
      // can write that back into the node. Left alone it would be serialized —
      // storing the backend host and, worse, an access token. Canonicalize.
      if (typeof src === "string") {
        const path = attachmentPath(src);
        if (path && path !== src) stray.push([src, path]);
      }
    });

    for (const [src, path] of stray) retargetImage(ed, src, path, null);

    for (const src of found) {
      claimed.current.add(src);
      const done = startUpload("pasted image");
      void (async () => {
        try {
          const blob = await (await fetch(src)).blob();
          const type = blob.type || "image/png";
          const ext = (type.split("/")[1] ?? "png").replace("jpeg", "jpg");
          const res = await up(new File([blob], `pasted.${ext}`, { type }));
          if (!res) throw new Error("upload rejected");
          retargetImage(ed, src, res.url, res.fileName);
        } catch {
          // A dead reference is worse than no image: drop it and say so, instead
          // of leaving something that looks fine until the next reload.
          retargetImage(ed, src, null, null);
          toast.error(i18next.t("common:editor.errPastedImage"), {
            description: i18next.t("common:editor.errPastedImageBody"),
          });
        } finally {
          done();
        }
      })();
    }
  }, [startUpload]);

  sweepLocalImagesRef.current = sweepLocalImages;

  // Insert an uploaded file at the cursor: images as markdown images, anything
  // else as a link — markdown can't embed a PDF.
  //
  // The counter is the whole point of this being here and not inline: a big
  // file took seconds with nothing on screen, so it read as "the button does
  // nothing" and got clicked again. Five copies of the same PDF is what that
  // looks like from the other side.
  // `insertFiles` (en el handle, más arriba) lo llama a través de esto.
  const insertUploadRef = useRef<((file: File) => Promise<void>) | null>(null);
  const insertUpload = useCallback(async (file: File) => {
    const upload = uploadRef.current;
    const ed = editorRef.current;
    if (!upload || !ed) return;
    const done = startUpload(file.name);
    try {
      const res = await upload(file);
      if (!res) throw new Error("upload rejected");
      if (file.type.startsWith("image/")) {
        // Con un párrafo detrás, y el cursor en él: la imagen es un bloque, y
        // el cursor se quedaba sobre ella, así que el siguiente fichero (soltar
        // o pegar varios) la sustituía (6-oct-2026).
        ed.chain()
          .focus()
          .insertContent([{ type: "image", attrs: { src: res.url, alt: res.fileName } }, { type: "paragraph" }])
          .run();
      } else {
        ed.chain().focus().insertContent(`[${res.fileName}](${res.url})`).run();
      }
    } catch {
      toast.error(i18next.t("common:editor.errAttach", { name: file.name }), {
        description: i18next.t("common:editor.errAttachBody"),
      });
    } finally {
      done();
    }
  }, [startUpload]);
  insertUploadRef.current = insertUpload;

  /** Sends one recovered image down whichever route the caller asked for. */
  const acceptFile = useCallback(async (file: File) => {
    if (filesRef.current) filesRef.current([file]);
    else await insertUpload(file);
  }, [insertUpload]);

  // Returning true tells ProseMirror we handled the event, so it won't also
  // paste the file name as plain text (or, worse, an <img src="blob:…">).
  //
  // `fromClipboard` separates a paste from a drop: only a paste may fall
  // through to reading the OS clipboard, since on a drop that would attach
  // whatever the user happened to copy earlier.
  const takePasted = (dt?: DataTransfer | null, fromClipboard = false): boolean => {
    if (!dt || (!uploadRef.current && !filesRef.current)) return false;

    // `files` is the happy path, but pasting a screenshot in a WebKit webview
    // often exposes the bitmap only through `items` — and then the HTML flavour
    // carries an <img src="blob:…">, which is what ProseMirror would have
    // inserted: a reference that dies with the page. Ver takeTransfer.
    const { files: unique, uris } = takeTransfer(dt);

    if (unique.length > 0) {
      if (filesRef.current) {
        filesRef.current(unique);
      } else {
        void (async () => {
          for (const f of unique) await insertUpload(f);
        })();
      }
      return true;
    }

    // Un gestor de ficheros que sólo manda la dirección (`file:///…`: Thunar
    // en Linux). Los bytes los pide a Rust, y se suben como cualquier otro.
    if (uris.length > 0) {
      void (async () => {
        const read = await readDropped(uris);
        if (read.length === 0) {
          toast.error(i18next.t("common:editor.cannotAttachThat"));
          return;
        }
        if (filesRef.current) filesRef.current(read);
        else for (const f of read) await insertUpload(f);
      })();
      return true;
    }

    // Next: pull the bitmaps out of the pasted HTML. The blob URLs are still
    // alive at this instant, so they can be fetched and uploaded — after the
    // paste settles they'd be unreachable.
    const local = localImageURLs(dt.getData("text/html"));
    if (local.length > 0) {
      void (async () => {
        for (const url of local) {
          try {
            const blob = await (await fetch(url)).blob();
            const ext = blob.type.split("/")[1] ?? "png";
            await insertUpload(new File([blob], `pasted.${ext}`, { type: blob.type }));
          } catch {
            // Unreachable blob: better to drop it than to store a dead link.
          }
        }
      })();
      return true;
    }

    // Last resort: the event carries an image the webview refused to hand
    // over — an <img> with its src stripped, or nothing at all. Ask the OS.
    // Swallowing the paste costs nothing here: neither shape would have
    // produced anything, since Tiptap only parses `img[src]`.
    if (fromClipboard && looksLikeStrippedImage(dt)) {
      void (async () => {
        const file = await readClipboardImage();
        if (!file) {
          toast.error(i18next.t("common:editor.errClipboard"), {
            description: i18next.t("common:editor.errClipboardBody"),
          });
          return;
        }
        await acceptFile(file);
      })();
      return true;
    }

    return false;
  };

  // Adopt external changes (e.g. the drawer switched to another task) without
  // clobbering what the user is typing.
  //
  // En una microtarea, fuera del efecto: el contenido nuevo puede traer nodos
  // con vista de React (un diagrama), y tiptap los monta con `flushSync`, que
  // React no puede cumplir en mitad de un efecto («flushSync was called from
  // inside a lifecycle method»): el diagrama salía un render más tarde. Pasaba
  // al cambiar de nota, no al montar.
  useEffect(() => {
    if (!editor) return;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled || editor.isDestroyed) return;
      if (value !== getMarkdown(editor)) editor.commands.setContent(value, { emitUpdate: false });
    });
    return () => {
      cancelled = true;
    };
  }, [value, editor]);

  // Por suscripción: leído en el render, se quedaba con el valor de cuando se
  // pintó, y un contenido que llega por `setContent` (sin evento de cambio)
  // dejaba el «Escribe…» encima del texto. Se veía al volver a una nota.
  const isEmpty = useEditorState({ editor, selector: ({ editor: ed }) => ed?.isEmpty ?? true });

  if (!editor) {
    return (
      <div className="rounded-md border p-4" style={{ minHeight }}>
        <DocSkeleton label={t("common:servers.loading")} />
      </div>
    );
  }

  const canTakeFiles = !!(onUpload || onFiles);
  return (
    <div
      className={cn(
        "rounded-md border bg-background transition-shadow",
        fileOver && "ring-2 ring-primary",
        dragging && "cursor-grabbing",
        className,
      )}
      data-file-over={fileOver ? "" : undefined}
      data-dragging={dragging ? "" : undefined}
      style={{ "--summary-placeholder": JSON.stringify(t("common:editor.sectionTitle")) } as React.CSSProperties}
      onDragEnter={(e) => {
        if (canTakeFiles && carriesFiles(e.dataTransfer)) setFileOver(true);
      }}
      onDragLeave={(e) => {
        // Sólo al salir del recuadro, no al pasar de un hijo a otro.
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFileOver(false);
      }}
      onDrop={() => setFileOver(false)}
    >
      <Toolbar
        editor={editor}
        onPickFile={onUpload ? insertUpload : undefined}
        collapsible={collapsible}
      />
      {uploads.length > 0 && (
        <ul className="border-b bg-muted/40 px-3 py-1">
          {uploads.map((u) => (
            <li key={u.id} className="flex items-center gap-1.5 py-0.5 text-xs text-muted-foreground">
              <Loader2 className="size-3 shrink-0 animate-spin" />
              <span className="truncate">{u.name}</span>
              <span className="ml-auto shrink-0">uploading… don't save yet</span>
            </li>
          ))}
        </ul>
      )}
      <div
        className={cn("px-3 py-2", maxHeight && "overflow-y-auto")}
        style={maxHeight ? { maxHeight } : undefined}
        data-compact={maxHeight ? "" : undefined}
      >
        <TableToolbar editor={editor} />
        {blockTools && (
          <DragHandle
            editor={editor}
            onNodeChange={({ node, pos }) =>
              setHandleAt(node ? { pos, heading: node.type.name === "heading" } : null)
            }
            onElementDragStart={() => setDragging(true)}
            onElementDragEnd={() => setDragging(false)}
          >
            <div className="flex items-center">
              {/* El hueco de la flechita está siempre, con o sin ella: el asa
                  se coloca midiendo su ancho, y si creciera al llegar a un
                  encabezado, los puntos de arrastrar acababan encima del texto. */}
              <div className="size-6">
                {handleAt?.heading && canFold(editor.state.doc, handleAt.pos) && (
                  <FoldToggle editor={editor} pos={handleAt.pos} />
                )}
              </div>
              <div
                className={cn(
                  "flex size-6 cursor-grab items-center justify-center rounded text-muted-foreground/60",
                  "hover:bg-accent hover:text-foreground active:cursor-grabbing",
                  dragging && "cursor-grabbing bg-accent text-foreground",
                )}
                title={t("common:editor.dragBlock")}
              >
                <GripVertical className="size-4" />
              </div>
            </div>
          </DragHandle>
        )}
        <EditorContent editor={editor} />
        <LinkBubble editor={editor} onOpen={openLink} onEdit={() => void promptForLink(editor, prompt, t)} />
        {pdf && <PdfPreview {...pdf} onClose={() => setPdf(null)} />}
        {zip && <ZipPreview {...zip} onClose={() => setZip(null)} />}
        {isEmpty && (
          <p className="pointer-events-none -mt-[1.6rem] text-sm text-muted-foreground/60">
            {placeholder ?? t("common:editor.writeInMarkdown")}
          </p>
        )}
      </div>
    </div>
  );
});

export default MarkdownEditor;

/** La flechita del asa que pliega la sección de un encabezado. */
function FoldToggle({ editor, pos }: { editor: Editor; pos: number }) {
  const { t } = useT();
  const folded = useEditorState({ editor, selector: ({ editor: ed }) => (ed ? isHeadingFolded(ed.state, pos) : false) });
  const label = folded ? t("common:editor.unfold") : t("common:editor.fold");
  return (
    <button
      type="button"
      aria-label={label}
      aria-expanded={!folded}
      title={label}
      draggable={false}
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => toggleHeadingFold(editor, pos)}
      className="motion-press flex size-6 items-center justify-center rounded text-muted-foreground
                 hover:bg-accent hover:text-foreground"
    >
      <ChevronRight className={cn("size-4 transition-transform", !folded && "rotate-90")} />
    </button>
  );
}

/**
 * Pide la URL del enlace de la selección (o de uno nuevo) y la aplica. Lo usan
 * el botón de la barra y «Editar» de la burbuja.
 */
async function promptForLink(
  editor: Editor,
  prompt: ReturnType<typeof usePrompt>,
  t: ReturnType<typeof useT>["t"],
) {
  const prev = editor.getAttributes("link").href as string | undefined;
  // allowEmpty: clearing the field is how you remove an existing link,
  // which has to stay distinguishable from cancelling (null).
  const url = await prompt({
    title: prev ? t("common:editor.editLink") : t("common:editor.addLink"),
    label: "URL",
    defaultValue: prev ?? "https://",
    allowEmpty: true,
    confirmText: t("common:editor.apply"),
  });
  if (url === null) return;
  if (url.trim() === "") {
    editor.chain().focus().extendMarkRange("link").unsetLink().run();
    return;
  }
  editor.chain().focus().extendMarkRange("link").setLink({ href: url }).run();
}

function Toolbar({
  editor,
  onPickFile,
  collapsible,
}: {
  editor: Editor;
  onPickFile?: (file: File) => void;
  collapsible?: boolean;
}) {
  const { t } = useT();
  const fileRef = useRef<HTMLInputElement>(null);
  const prompt = usePrompt();

  const Btn = ({
    icon: Icon,
    label,
    active,
    onClick,
  }: {
    icon: typeof Bold;
    label: string;
    active?: boolean;
    onClick: () => void;
  }) => (
    <button
      type="button"
      title={label}
      aria-label={label}
      onClick={onClick}
      className={cn(
        "motion-press rounded p-1 text-muted-foreground hover:bg-accent hover:text-foreground",
        active && "bg-accent text-foreground",
      )}
    >
      <Icon className="size-3.5" />
    </button>
  );

  return (
    <div className="flex flex-wrap items-center gap-0.5 border-b px-2 py-1">
      <Btn icon={Bold} label={t("common:editor.bold")} active={editor.isActive("bold")}
        onClick={() => editor.chain().focus().toggleBold().run()} />
      <Btn icon={Italic} label={t("common:editor.italic")} active={editor.isActive("italic")}
        onClick={() => editor.chain().focus().toggleItalic().run()} />
      <Btn icon={Code} label={t("common:editor.code")} active={editor.isActive("code")}
        onClick={() => editor.chain().focus().toggleCode().run()} />
      <span className="mx-1 h-4 w-px bg-border" />
      <Btn icon={Heading2} label={t("common:editor.heading")} active={editor.isActive("heading", { level: 2 })}
        onClick={() => editor.chain().focus().toggleHeading({ level: 2 }).run()} />
      <Btn icon={List} label={t("common:editor.bulletList")} active={editor.isActive("bulletList")}
        onClick={() => editor.chain().focus().toggleBulletList().run()} />
      <Btn icon={ListOrdered} label={t("common:editor.numberedList")} active={editor.isActive("orderedList")}
        onClick={() => editor.chain().focus().toggleOrderedList().run()} />
      <Btn icon={ListChecks} label={t("common:editor.checklist")} active={editor.isActive("taskList")}
        onClick={() => editor.chain().focus().toggleTaskList().run()} />
      <Btn icon={Quote} label={t("common:editor.quote")} active={editor.isActive("blockquote")}
        onClick={() => editor.chain().focus().toggleBlockquote().run()} />
      <Btn
        icon={TableIcon}
        label={t("common:editor.table")}
        active={editor.isActive("table")}
        onClick={() =>
          editor.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run()
        }
      />
      {collapsible && (
        <Btn
          icon={ChevronRight}
          label={t("common:editor.collapsible")}
          active={editor.isActive("details")}
          onClick={() => {
            if (editor.isActive("details")) editor.chain().focus().unsetDetails().run();
            else editor.chain().focus().setDetails().run();
          }}
        />
      )}
      <Btn icon={Link2} label={t("common:editor.link")} active={editor.isActive("link")}
        onClick={() => void promptForLink(editor, prompt, t)} />
      {onPickFile && (
        <>
          <span className="mx-1 h-4 w-px bg-border" />
          <Btn icon={Paperclip} label={t("common:editor.attachFile")} onClick={() => fileRef.current?.click()} />
          <input
            ref={fileRef}
            type="file"
            className="hidden"
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) onPickFile(f);
              e.target.value = "";
            }}
          />
        </>
      )}
      <span className="ml-auto text-xs text-muted-foreground">
        markdown · paste or drop files
      </span>
    </div>
  );
}
