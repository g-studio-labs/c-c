import { answers } from "@/test-core";

/**
 * A core that remembers which list and which task it was told, as the real one
 * does, for the tests that go from one place to another. `details` are the
 * tasks it can open.
 */
export function answerTasks(details: Record<string, unknown> = {}) {
  let listId: string | null = null;
  let taskId: string | null = null;
  answers.askTasks = (question: { ask: string; listId?: string | null; taskId?: string }) => {
    if (question.ask === "selectList") listId = question.listId ?? null;
    if (question.ask === "openTask") taskId = question.taskId ?? null;
    if (question.ask === "closeTask") taskId = null;
    return null;
  };
  answers.openList = () => ({ listId, board: null, loading: false });
  answers.task = () => ({
    taskId,
    detail: (taskId && details[taskId]) ?? null,
    statuses: [], tags: [], team: [], agents: [], loading: false, crash: "No",
  });
}
