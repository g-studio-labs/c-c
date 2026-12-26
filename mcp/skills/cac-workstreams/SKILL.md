---
name: cac-workstreams
description: Organize work in cac by parallel deliverables and workstreams over any ingested source rather than fragmented tracker tickets. Enforce a source-first requirements gate before building, keep stack/architecture/infrastructure decisions internal, and close deliverables only after independent end-to-end verification.
---

# Workstreams in cac: parallel deliverables

**cac is where work is organized, decided, and verified; external trackers and client docs are only inputs and status mirrors.** Working ticket-by-ticket inherits fragmented requests and produces piecemeal questions. Group work by deliverable (a cohesive, user-verifiable outcome), run independent streams in parallel, and close all linked external tickets in one pass when the deliverable passes end-to-end verification.

## 1. Workstream layout

| Artifact | Where in cac | Rule |
|---|---|---|
| Governing requirements | Space doc subpage / attachments (`get_doc_page`, `get_attachment`) | Never split or build from memory; cite the doc and section |
| Workstream plan | Space doc page (`write_doc_page`, `write_doc_page_section`) | Governs scope, ordering, and dependencies; update the plan before tasks |
| Deliverable | One task in the workstream list (`create_task`) | Title = visible outcome; acceptance criterion = real end-to-end verification |
| Parallel implementation piece | Subtask (`create_task` with `parentId`) or goal piece (`split_goal`) | Owns its branch/PR and disjoint `touches`; never one task per fragmented client ticket |
| Client-facing progress | Read-only shared page (`share_doc_page`) | Summarizes deliverable status without internal codes; regenerated, never hand-edited |

**Every incoming request gets exactly one outcome.** Read it whole at its source first (notices arrive cut).

| It is | Do |
|---|---|
| Work a deliverable already covers | Link it inside that task; no new task |
| Really new work | Add the deliverable to the plan (source, dependency), then its task |
| A question | Answer in its thread with what already works; no task |
| Duplicate, delivered or moot | Close it with one line and the evidence |
| The client's own to do | No task; if a deliverable of ours depends on it, record the wait inside that deliverable |

- If an external integration auto-creates a mirror task per tracker ticket, link the ticket inside the deliverable task and close the mirror task as absorbed.
- Before creating a deliverable, check `get_context`, `search`, and `get_related` so duplicate tasks are avoided and dependencies (`blockedBy`) are explicit.

## 2. Source-first and the requirements gate

Before splitting a workstream or launching any builder on a deliverable:

1. **Load the governing sources first.** Read the space index (`get_context`), relevant doc pages (`get_doc_page`), attachments (`get_attachment`), active decisions (`get_decision`), and any synced external sources (`get_space_sources`).
2. **Cite every requirement.** Every deliverable brief and architectural contract must cite the exact document and section (or decision id) it comes from.
3. **Cross the plan with the sources before dispatching.** A plan ages in days: look for new decisions, work already covered and asks that no longer apply.
4. **Carry what matters in each brief**, so whoever builds does not need to ask.
5. **Decide with a recommendation and keep going.** Open business questions do not stop the deliverable: record the recommended choice, build on it, and report it in one consolidated list. Only what spends money, deletes data or needs an account the client alone can open waits, isolated in its own subtask while the rest moves.

**Search before asking.** Before any question to the client, search their thread, their documents and the knowledge base, and say in the request where you looked, with link and date. Without that the question does not go out. Before answering or asking, read the whole thread and what it points to (threads it names, task, decisions, pages), not only the last comment, and reread it right before publishing.

## 3. Technical and stack autonomy

Engineering choices are owned internally and **never** delegated to clients. Always run `classify_action` before `create_request` or `record_action`:

- **House standards (Class 1):** Choosing or applying libraries, schema patterns, code structure, or tooling within existing standards (`decision.stack`, `decision.architecture`, `decision.infra` on `internal:*` or `dwit:*`) is decided internally, acted on, documented with `record_decision`, and logged with `record_action`.
- **Changing project stack, architecture, or infra (Class 3):** Moving to a new framework, database, hosting topology, or infrastructure pattern (`decision.stack.change`, `decision.architecture.change`, `decision.infra.change` on `internal:*` or `dwit:*`) routes to the internal technical owner / task assignee—never the client.
- **Hard client boundary (forbidden):** Asking a client to decide stack, engineering architecture, or infrastructure (`decision.stack`, `decision.architecture`, `decision.infra` on `client:*` or `tcg:*`) is strictly forbidden.
- **What actually goes to the client:** Only consolidated, non-blocking questions that change what the client sees or pays (`question.client` with `changesWhatClientSeesOrPays: true` and `why`), deleting client data, or accounts/credentials/billing only the client controls. Anything else stays inside (`decide-internally`).

## 4. Order of work and the coordinator round

1. **Close what is already won** (passed its test, answered elsewhere, duplicate).
2. **Answer** every open question.
3. **Finish before starting:** first the deliverable closest to its real-use test with most external items hanging from it.
4. **Start in parallel** everything that does not depend on another deliverable.

At the start and end of each round: closes, answers, every "in progress" task either closed, current or stopped with its reason, progress page regenerated, handoff written in the coordination task.

| Sign of disorder | Fix |
|---|---|
| Hundreds of open tasks in a list | They are mirrors: link to the deliverable and close as absorbed |
| Task without a deliverable in the plan | Attach it, or add the deliverable to the plan |
| Work launched without opening the plan | Stop, open the plan, link |
| Reviewing tracker item by item | Go back to the plan and review by deliverable |

## 5. Parallel execution and verification

1. **Disjoint ownership:** Assign each parallel builder its own worktree and disjoint `touches` (paths/modules) so streams never collide. Isolate any genuinely blocked item into a paused subtask so the rest of the workstream keeps moving.
2. **Model pairing:** Route well-specified building to a small, fast model; pair it with an independent, stronger verifier/auditor who opens the diff, branch, and tests clean (without trusting the builder's summary).
3. **Independent verdict:** Require `record_verdict` (`PASA` or `FALLA`) backed by real test commands, output, and mutation checks before closing a piece. A `FALLA` returns to a builder as a finding; the verifier never patches its own findings.
4. **Honest close:** Close a deliverable (`update_task` with `status: "done"`) only after real end-to-end verification passes in the target environment, recording how it was verified and how to roll back. In the same pass, close/update all linked external tracker items with links to evidence and regenerate the workstream progress page.

<!-- cac-workstreams v2 -->
