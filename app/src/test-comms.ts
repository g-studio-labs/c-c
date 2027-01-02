import type { CommsAction, CommsEvent, CommsPlace } from "cac-web";

/**
 * Stands where Communication's way to the core goes, for the tests of its
 * screens: `vi.mock("@/lib/core/comms", () => import("@/test-comms"))`. It
 * remembers what it was asked and answers what the test left in `replies`.
 */
type Piece = CommsEvent["piece"];
type Do = CommsAction["do"];

export const done: CommsAction[] = [];
export const replies: { [K in Do]?: (action: Extract<CommsAction, { do: K }>) => unknown } = {};

export const doneOf = <K extends Do>(what: K) => done.filter((a) => a.do === what) as Extract<CommsAction, { do: K }>[];
export function forget() {
  done.length = 0;
  for (const what of Object.keys(replies)) delete replies[what as Do];
}

const heard = new Map<Piece, (state: never) => void>();
/** What the core would say of a piece of its state. */
export const sayComms = <K extends Piece>(piece: K, state: Extract<CommsEvent, { piece: K }>["state"]) =>
  heard.get(piece)?.(state as never);

export const onComms = (piece: Piece, listener: (state: never) => void) => void heard.set(piece, listener);
export async function act(action: CommsAction): Promise<unknown> {
  done.push(action);
  return (replies[action.do] as ((a: CommsAction) => unknown) | undefined)?.(action);
}
export const lookAt = async (at: CommsPlace) => void (await act({ do: "look", at }));
export const inChannel = (spaceId: string) => ({ kind: "channel", spaceId });
export const inDirect = (conversationId: string) => ({ kind: "direct", conversationId });
export const commsHeard = () => {};
