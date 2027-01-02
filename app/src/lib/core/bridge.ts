import type { LibraryAnswer, LibraryAsk, LibraryChange } from "cac-web";

import { isTauri } from "@/lib/platform";
import type { CallListsState, VoiceState } from "cac-web";
import type { OrgAsk, InvitationsState, OrgRights, OrgSkillsState, UsersState } from "cac-web";
import type { Session } from "@/types/auth";
import type { Organization } from "@/types/organization";
import type { OpenTask } from "@/types/task";
import type { CommsAction, CommsEvent } from "cac-web";

import type { ActivityView, OpenListState, TaskAsk, TaskState, TreeState } from "cac-web";

import type { TasksView } from "./tasks";
import type { OrgPieces } from "./org";
import { tauriBridge } from "./tauri";
import { webBridge } from "./web";

/**
 * The way to `cac-core`: Rust in both places, reached by `invoke` on the
 * desktop and as WebAssembly in a browser. The stores ask this and do not know
 * which one they got.
 *
 * What only one of them has is a piece that may be missing (`stream`,
 * `relay`, `adoptSession`), never a question about where we are.
 */
export interface CoreBridge {
  /** Brings the core up with whoever it had stored. Nothing answers before. */
  init(baseUrl: string): Promise<void>;
  /** Every change of a piece of state, whole each time. */
  on<K extends keyof CoreStates>(piece: K, heard: (state: CoreStates[K]) => void): Promise<void>;

  session(): Promise<SessionView>;
  /** Someone came in: the pair is the core's from here on. */
  signIn(session: Session, accessToken: string, refreshToken: string): Promise<void>;
  updateSession(session: Session): Promise<void>;
  /** Asks the server who is in. `null` if it did not say. */
  me(accessToken: string): Promise<Session | null>;
  /** A new access token for whoever was refused `refused`. */
  refresh(refused: string | null): Promise<string | null>;
  logout(): Promise<void>;
  /** Takes the pair an older desktop version left in `localStorage`. */
  adoptSession?(session: Session, accessToken: string, refreshToken: string): Promise<void>;

  /** An error status is an answer; it only throws when there was none. */
  request(method: string, path: string, body: string | undefined, auth: boolean): Promise<Reply>;

  myWork: {
    state(): Promise<WorkState>;
    load(orgId: string | null): Promise<void>;
    ensureLoaded(orgId: string | null): Promise<void>;
    setLens(lens: WorkState["lens"]): Promise<void>;
    setIncludeClosed(on: boolean): Promise<void>;
    setScope(scope: WorkState["scope"]): Promise<void>;
    setWatching(taskId: string, on: boolean): Promise<void>;
  };

  /** The tasks module: one door for what is asked (`ask`, in `./tasks`). */
  tasks: {
    ask(question: TaskAsk): Promise<unknown>;
    state(): Promise<TasksView>;
  };

  /** Documents and notes: `lib/core/library.ts` is who asks. */
  library: {
    /** What the server refused comes in the answer, along with the state. */
    ask(ask: LibraryAsk): Promise<LibraryAnswer>;
    state(): Promise<LibraryChange[]>;
    /** Notes from before the core are in this page and it cannot see them. */
    adoptsNotes: boolean;
  };

  /** See `./comms`. */
  comms(action: CommsAction): Promise<unknown>;

  /** Organizations and the account: one door for what is asked (`askOrg`, in `./org`). */
  org: {
    ask(question: OrgAsk): Promise<unknown>;
    state(): Promise<OrgPieces>;
    /** In the web it has happened when this returns. */
    lookAt(orgId: string): Promise<void>;
  };

  /** The one event stream, where it is the core's. */
  stream?: {
    start(): void;
    stop(): void;
  };
  /**
   * Where it is not: the desktop has its own (`sse_connect`), and everything it
   * hears is told here. What each event changes is the core's to say, as in the
   * browser; nobody picks which ones it gets.
   */
  relay?: {
    heard(event: string, data: string): void;
    /** It is back after a cut. */
    caughtUp(): void;
  };
}

export interface Reply {
  status: number;
  body: string;
}

/** Who is in. The refresh token never comes. */
export interface SessionView {
  session: Session | null;
  accessToken: string | null;
}

export interface OrgsView {
  orgs: Organization[];
  currentOrgId: string | null;
  loading: boolean;
  error: string | null;
  /** What whoever is in may do in each, by its id. */
  rights: Record<string, OrgRights>;
}

export interface WorkState {
  lens: "assigned" | "created" | "watching" | "clients" | "all";
  scope: { kind: "space" | "list"; id: string; name: string; orgId: string | null } | null;
  orgId: string | null;
  includeClosed: boolean;
  tasks: OpenTask[];
  loading: boolean;
  error: string | null;
  loadedKey: string | null;
}

export interface ConnectionView {
  status: "idle" | "connecting" | "open" | "down";
  failures: number;
  lastError: string | null;
}

export interface CoreStates {
  session: SessionView;
  myWork: WorkState;
  library: LibraryChange;
  tree: TreeState;
  openList: OpenListState;
  task: TaskState;
  activity: ActivityView | null;
  orgs: OrgsView;
  users: UsersState;
  invitations: InvitationsState;
  orgSkills: OrgSkillsState;
  connection: ConnectionView;
  comms: CommsEvent;
  voice: VoiceState;
  callLists: CallListsState;
  /** An event of the server, as it came. */
  server: { event: string; data: string };
}

/** The core could not renew: whoever was in no longer is. */
export function isSessionExpired(error: unknown): boolean {
  return String(error) === "session-expired" || (error as { code?: string } | null)?.code === "session-expired";
}

export const core: CoreBridge = isTauri ? tauriBridge : webBridge;
