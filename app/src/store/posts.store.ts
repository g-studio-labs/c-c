import { create } from "zustand";

import { api } from "@/lib/api";
import { act, lookAt, onComms } from "@/lib/core/comms";
import type { CreatePostPayload, Post, PostDetail, UpdatePostPayload } from "@/types/post";

/**
 * El muro de feedback y comunicados, como lo tiene `cac-core` (`core/src/wall.rs`).
 * Quién ve qué lo decide el servidor; las subidas son lo único que no pasa por
 * el core (ver `postForm` en `lib/api.ts`).
 */
interface PostsState {
  posts: Post[];
  nextCursor: string | null;
  loaded: boolean;
  loading: boolean;
  /** La publicación abierta en el modal. */
  open: PostDetail | null;
  /** Hay algo publicado desde la última vez que se abrió el muro (el punto de la barra). */
  hasNew: boolean;

  load: () => Promise<void>;
  loadMore: () => Promise<void>;
  openPost: (id: string) => Promise<void>;
  closePost: () => void;
  create: (p: CreatePostPayload) => Promise<void>;
  remove: (id: string) => Promise<void>;
  update: (id: string, p: UpdatePostPayload) => Promise<void>;
  pin: (id: string, pinned: boolean) => Promise<void>;
  /** Saca un borrador: deja de serlo y sale como nuevo para todos. */
  publish: (id: string) => Promise<void>;
  reactComment: (postId: string, commentId: string, emoji: string, on: boolean) => Promise<void>;
  comment: (id: string, body: string) => Promise<void>;
  removeComment: (postId: string, commentId: string) => Promise<void>;
  react: (id: string, emoji: string, on: boolean) => Promise<void>;
  /** The wall is in front: what arrives is already being seen. */
  enter: () => Promise<void>;
  leave: () => void;
  upload: (file: File) => Promise<{ url: string; fileName: string }>;
  reset: () => void;
}

const nothing = { posts: [], nextCursor: null, loaded: false, loading: false, open: null, hasNew: false };

export const usePostsStore = create<PostsState>((set, get) => ({
  ...nothing,

  load: () => act({ do: "loadWall" }),
  loadMore: () => act({ do: "moreWall" }),
  openPost: (id) => act({ do: "openPost", id }),
  closePost: () => void act({ do: "closePost" }).catch(() => {}),

  create: (p) =>
    act({
      do: "createPost",
      post: { announce: p.kind === "announcement", audience: p.audience ?? "platform", title: p.title ?? "", body: p.body },
    }),
  remove: (id) => act({ do: "removePost", id }),
  update: (id, p) => {
    const post = get().open;
    return act({
      do: "updatePost",
      id,
      title: p.title ?? post?.title ?? "",
      body: p.body ?? post?.body ?? "",
      audience: p.audience ?? post?.audience ?? "platform",
    });
  },
  publish: (id) => act({ do: "publishPost", id }),
  pin: (id, pinned) => act({ do: "pinPost", id, pinned }),
  react: (id, emoji, on) => act({ do: "reactPost", id, emoji, on }),
  comment: (id, body) => act({ do: "commentPost", id, body }),
  removeComment: (postId, commentId) => act({ do: "removeComment", postId, commentId }),
  reactComment: (postId, commentId, emoji, on) => act({ do: "reactComment", postId, commentId, emoji, on }),

  enter: async () => {
    await lookAt({ on: "wall" });
    await act({ do: "openWall" });
  },
  leave: () => void lookAt({ on: "elsewhere" }).catch(() => {}),

  upload: async (file) => {
    const form = new FormData();
    form.append("file", file);
    const res = await api.postForm<{ data: { url: string; fileName: string } }>("/api/v1/posts/attachments", form);
    return { url: res.data.url, fileName: res.data.fileName };
  },

  reset: () => set(nothing),
}));

onComms("wall", ({ posts, nextCursor, loaded, loading, open, hasNew }) =>
  usePostsStore.setState({ posts, nextCursor, loaded, loading, open, hasNew }),
);
