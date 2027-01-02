import type { ActivityView, AskError, OpenListState, TaskAsk, TaskState, TreeState } from "cac-web";

import { core } from "@/lib/core/bridge";
import { phraseFor } from "@/lib/server-errors";
import { useConnectionStore } from "@/store/connection.store";

/** What there is now of each piece, for whoever starts listening late. */
export interface TasksView {
  tree: TreeState;
  openList: OpenListState;
  task: TaskState;
  activity: ActivityView | null;
}

/** Nothing of these says how the connection is: they ask the server nothing, or do not tell. */
const SAYS_NOTHING: ReadonlySet<TaskAsk["ask"]> = new Set([
  "selectList",
  "closeTask",
  "refreshTask",
  "transitions",
  "heard",
  "caughtUp",
]);

/** What is being looked at is told in order, and before anything else asked after it. */
let told: Promise<unknown> = Promise.resolve();

function inTurn(question: TaskAsk): Promise<unknown> {
  const answer = told.then(() => core.tasks.ask(question));
  if (question.ask === "selectList" || question.ask === "closeTask") told = answer.catch(() => {});
  return answer;
}

/**
 * Asks the core for something of the tasks module, and throws what the screens
 * already know how to show: the phrase of the catalogue, with its `code`.
 *
 * Also where the health of the link is noted, as `lib/api` does for the rest:
 * these calls do not pass through there.
 */
export async function ask<T = void>(question: TaskAsk): Promise<T> {
  try {
    const answer = await inTurn(question);
    if (!SAYS_NOTHING.has(question.ask)) useConnectionStore.getState().markOk();
    return answer as T;
  } catch (error) {
    if (!isAskError(error)) throw error;
    const { markOk, markFail } = useConnectionStore.getState();
    if (error.code === "network-error") markFail("Can't reach the server");
    else if (error.status >= 500) markFail(`Server error (${error.status})`);
    else if (error.status > 0) markOk();
    throw Object.assign(new Error(phraseOf(error)), { code: error.code });
  }
}

function isAskError(error: unknown): error is AskError {
  return typeof (error as AskError | null)?.code === "string" && typeof (error as AskError).status === "number";
}

/** How a failure reads: these two are told by who shows them, by their code. */
export function phraseOf(failure: AskError): string {
  const { code, message } = failure;
  return code === "network-error" || code === "session-expired" ? code : phraseFor(code, message);
}

/** The same for what a piece of state keeps of its last reading. */
export const failureOf = (state: { failure?: AskError | null }) => (state.failure ? phraseOf(state.failure) : null);
