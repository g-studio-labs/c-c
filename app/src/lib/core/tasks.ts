import type { ActivityView, AskError, OpenListState, TaskAsk, TaskState, TreeState } from "cac-web";

import { core } from "@/lib/core/bridge";
import { failed, isAskError, phraseOf } from "@/lib/core/answers";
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
    throw isAskError(error) ? failed(error) : error;
  }
}

/** How what a piece of state keeps of its last reading went wrong. */
export const failureOf = (state: { failure?: AskError | null }) => (state.failure ? phraseOf(state.failure) : null);
