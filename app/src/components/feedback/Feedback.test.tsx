import { forwardRef } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/**
 * El muro en pantalla. Lo que se fija:
 * 1. Al abrirlo se dice que está delante y se abre; que se pida antes de
 *    marcarlo visto lo guarda el core (`core/tests/wall.rs`).
 * 2. Publicar: un member manda feedback de su org con la audiencia que elige;
 *    un viewer no ve el botón; un superadmin puede publicar comunicados, y si
 *    no es de la org sólo eso.
 * 3. En el modal: comentar manda el cuerpo; «Borrar» sólo si se puede, y
 *    preguntando.
 * 4. `?post=<id>` (el enlace de un aviso) abre esa publicación.
 */
const confirm = vi.hoisted(() => vi.fn());
vi.mock("@/lib/core/comms", () => import("@/test-comms"));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => confirm }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));
vi.mock("@/components/markdown/Markdown", () => ({ default: ({ children }: { children: string }) => <div>{children}</div> }));
vi.mock("@/components/markdown/MarkdownEditor", () => ({
  default: forwardRef(function Editor(
    { value, onChange, onSubmit, placeholder }: { value: string; onChange: (v: string) => void; onSubmit?: () => void; placeholder?: string },
    _ref,
  ) {
    return (
      <textarea
        aria-label={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && onSubmit?.()}
      />
    );
  }),
}));

const { done, doneOf, forget, replies, sayComms } = await import("@/test-comms");
const { default: Feedback } = await import("@/pages/Feedback");
const { usePostsStore } = await import("@/store/posts.store");
const { useAuthStore } = await import("@/store/auth.store");
const { useOrgsStore } = await import("@/store/orgs.store");

const card = (id: string, over: Record<string, unknown> = {}) => ({
  id, kind: "feedback", audience: "platform", orgId: "org-1", orgName: "Uno", authorId: "u-x", authorName: "Ana",
  title: `t-${id}`, body: "cuerpo", createdAt: "2026-10-19T10:00:00Z", comments: 0, reactions: [],
  unseen: false, canDelete: false, canEdit: false, canPin: false, pinned: false, ...over,
});

function setup({ role = "member", superadmin = false, orgId = "org-1" as string | null } = {}) {
  useAuthStore.setState({ session: { id: "u-me", username: "yo", superadmin } } as never);
  useOrgsStore.setState({
    orgs: orgId ? [{ id: orgId, name: "Uno", slug: "uno", role }] : [],
    currentOrgId: orgId,
  } as never);
}

const last = <T,>(xs: T[]) => xs[xs.length - 1];

const montar = (path = "/feedback") =>
  render(
    <MemoryRouter initialEntries={[path]}>
      <Feedback />
    </MemoryRouter>,
  );

const detail = (id: string, over: Record<string, unknown> = {}) => ({ ...card(id, over), commentList: [] as unknown[] });
const wall = (posts: unknown[], open: unknown = null) =>
  sayComms("wall", { posts, nextCursor: null, loaded: true, loading: false, failed: false, open, hasNew: false } as never);
/** El muro que tiene el core: lo que lista, y la que se abre. */
function holds(posts: unknown[], opened: (id: string) => unknown = (id) => detail(id, { canDelete: true })) {
  replies.openWall = () => wall(posts);
  replies.openPost = ({ id }) => wall(posts, opened(id));
}

beforeEach(() => {
  forget();
  confirm.mockReset();
  usePostsStore.getState().reset();
  holds([card("a", { kind: "announcement" }), card("b")]);
});
afterEach(cleanup);

describe("el muro", () => {
  it("se abre estando delante, y al salir deja de estarlo", async () => {
    setup();
    const { unmount } = montar();
    expect(await screen.findByText("t-a")).toBeTruthy();
    expect(done.slice(0, 2)).toEqual([{ do: "look", at: { on: "wall" } }, { do: "openWall" }]);
    unmount();
    expect(last(done)).toEqual({ do: "look", at: { on: "elsewhere" } });
  });

  it("un member publica feedback de su org con la audiencia que elige", async () => {
    setup();
    montar();
    fireEvent.click(await screen.findByRole("button", { name: /^Post$/ }));
    expect(screen.queryByText("Post as an announcement")).toBeNull();
    // La audiencia nombra la org («Solo Uno»), no «Solo cac».
    expect(screen.getByRole("radio", { name: /Only Uno/ })).toBeTruthy();
    fireEvent.change(screen.getByLabelText(/Share your idea/), { target: { value: "que el muro tenga encuestas" } });
    fireEvent.click(screen.getByRole("radio", { name: /Everyone/ }));
    fireEvent.click(last(screen.getAllByRole("button", { name: /^Post$/ })));
    await waitFor(() =>
      expect(doneOf("createPost").map(({ post }) => post)).toEqual([
        { announce: false, audience: "everyone", title: "", body: "que el muro tenga encuestas" },
      ]),
    );
  });

  it("un viewer no ve «Publicar»", async () => {
    setup({ role: "viewer" });
    montar();
    await screen.findByText("t-a");
    expect(screen.queryByRole("button", { name: /^Post$/ })).toBeNull();
    expect(screen.getByText(/With your role you can react and comment, but not post/)).toBeTruthy();
  });

  it("un superadmin publica comunicados; si no es de la org, sólo eso", async () => {
    setup({ superadmin: true, orgId: null });
    montar();
    fireEvent.click(await screen.findByRole("button", { name: /^Post$/ }));
    expect(screen.queryByRole("radio", { name: /Everyone/ })).toBeNull();
    fireEvent.change(screen.getByLabelText(/Share your idea/), { target: { value: "mantenimiento el sábado" } });
    fireEvent.click(last(screen.getAllByRole("button", { name: /^Post$/ })));
    await waitFor(() =>
      expect(doneOf("createPost").map(({ post }) => post)).toEqual([expect.objectContaining({ announce: true, title: "", body: "mantenimiento el sábado" })]),
    );
  });

  // El formulario sigue montado al cambiar de org: un superadmin que pasa a
  // una donde no publica feedback sigue pudiendo publicar comunicados.
  it("un superadmin que cambia a una org sin feedback sigue publicando comunicados", async () => {
    setup({ superadmin: true });
    montar();
    await screen.findByText("t-a");
    act(() => useOrgsStore.setState({ orgs: [{ id: "org-1", name: "Uno", slug: "uno", role: "viewer" }] } as never));
    fireEvent.click(screen.getByRole("button", { name: /^Post$/ }));
    fireEvent.change(screen.getByLabelText(/Share your idea/), { target: { value: "aviso" } });
    fireEvent.click(last(screen.getAllByRole("button", { name: /^Post$/ })));
    await waitFor(() =>
      expect(doneOf("createPost").map(({ post }) => post)).toEqual([expect.objectContaining({ announce: true, title: "", body: "aviso" })]),
    );
  });

  it("en el modal se comenta, y borrar pregunta antes", async () => {
    setup();
    montar();
    fireEvent.click(await screen.findByRole("button", { name: "t-b" }));
    fireEvent.change(await screen.findByLabelText("Write a comment…"), { target: { value: "+1" } });
    fireEvent.keyDown(screen.getByLabelText("Write a comment…"), { key: "Enter" });
    await waitFor(() => expect(doneOf("commentPost")).toEqual([{ do: "commentPost", id: "b", body: "+1" }]));

    confirm.mockResolvedValue(false);
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(confirm).toHaveBeenCalled());
    expect(doneOf("removePost")).toEqual([]);
    confirm.mockResolvedValue(true);
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(doneOf("removePost")).toEqual([{ do: "removePost", id: "b" }]));
  });

  it("sin poder borrar, no hay «Borrar»; y ?post= la abre", async () => {
    setup();
    holds([], (id) => detail(id));
    montar("/feedback?post=z");
    expect(await screen.findByLabelText("Write a comment…")).toBeTruthy();
    expect(doneOf("openPost")).toEqual([{ do: "openPost", id: "z" }]);
    expect(screen.queryByRole("button", { name: "Delete" })).toBeNull();
  });
});

describe("editar, fijar y reaccionar a un comentario", () => {
  const conComentario = (over: Record<string, unknown> = {}) => ({
    ...card("b", over),
    commentList: [{ id: "c1", postId: "b", authorId: "u-y", authorName: "Bea", body: "de acuerdo", createdAt: "2026-10-19T11:00:00Z",
      canDelete: false, reactions: [{ emoji: "👍", count: 1, mine: false, names: ["Ana"] }] }],
  });

  it("su autor la edita: título, texto y audiencia", async () => {
    setup();
    holds([card("b")], () => conComentario({ canEdit: true }));
    replies.updatePost = () => wall([card("b")], conComentario({ canEdit: true, title: "nuevo", editedAt: "2026-10-19T12:00:00Z" }));
    montar();
    fireEvent.click(await screen.findByRole("button", { name: "t-b" }));
    fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
    fireEvent.change(screen.getByLabelText("Title (optional)"), { target: { value: "nuevo" } });
    fireEvent.click(screen.getByRole("radio", { name: "Everyone" }));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(doneOf("updatePost")).toEqual([{ do: "updatePost", id: "b", title: "nuevo", body: "cuerpo", audience: "everyone" }]),
    );
    expect((await screen.findAllByText(/edited/)).length).toBeGreaterThan(0);
  });

  it("sin poder editar ni fijar, no se ofrece", async () => {
    setup();
    holds([card("b")], () => conComentario());
    montar();
    fireEvent.click(await screen.findByRole("button", { name: "t-b" }));
    await screen.findByText("de acuerdo");
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Pin to top" })).toBeNull();
  });

  it("un superadmin la fija, y se reacciona a un comentario", async () => {
    setup({ superadmin: true });
    holds([card("b")], () => conComentario({ canPin: true }));
    replies.pinPost = ({ pinned }) => wall([card("b")], conComentario({ canPin: true, pinned }));
    montar();
    fireEvent.click(await screen.findByRole("button", { name: "t-b" }));
    fireEvent.click(await screen.findByRole("button", { name: "Pin to top" }));
    await waitFor(() => expect(doneOf("pinPost")).toContainEqual({ do: "pinPost", id: "b", pinned: true }));
    fireEvent.click(await screen.findByRole("button", { name: "Unpin" }));
    await waitFor(() => expect(doneOf("pinPost")).toContainEqual({ do: "pinPost", id: "b", pinned: false }));

    fireEvent.click(screen.getByRole("button", { name: /👍/ }));
    await waitFor(() =>
      expect(doneOf("reactComment")).toEqual([{ do: "reactComment", postId: "b", commentId: "c1", emoji: "👍", on: true }]),
    );
  });
});

// Lo que redacta un agente se ve como tal, y el borrador lo publica su autor
// desde el modal. Rotura que esto detecta: ofrecer «Publicar» sin poder, no
// marcar lo del agente, publicar por otra ruta.
describe("lo que hace un agente", () => {
  it("se marca «vía agente», y el borrador se publica desde el modal sólo si se puede", async () => {
    setup({ superadmin: true });
    const draft = card("d", { kind: "announcement", draft: true, via: "mcp", canPublish: true });
    holds([draft], () => ({ ...draft, commentList: [] }));
    replies.publishPost = () => wall([draft], { ...draft, draft: false, canPublish: false, commentList: [] });
    montar();
    expect(await screen.findByText("Draft")).toBeTruthy();
    expect(screen.getAllByText(/via agent/).length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("button", { name: "t-d" }));
    fireEvent.click(await screen.findByRole("button", { name: "Publish" }));
    await waitFor(() => expect(doneOf("publishPost")).toEqual([{ do: "publishPost", id: "d" }]));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Publish" })).toBeNull());
  });

  it("sin poder publicar, no se ofrece", async () => {
    setup({ superadmin: true });
    const draft = card("d", { kind: "announcement", draft: true, canPublish: false });
    holds([draft], () => ({ ...draft, commentList: [] }));
    montar();
    fireEvent.click(await screen.findByRole("button", { name: "t-d" }));
    await screen.findByLabelText("Write a comment…");
    expect(screen.queryByRole("button", { name: "Publish" })).toBeNull();
  });
});
