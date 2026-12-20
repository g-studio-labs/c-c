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

- If an external integration auto-creates a mirror task per tracker ticket, link the ticket inside the deliverable task and close the mirror task as absorbed.
- Before creating a deliverable, check `get_context`, `search`, and `get_related` so duplicate tasks are avoided and dependencies (`blockedBy`) are explicit.

## 2. Source-first and the requirements gate

Before splitting a workstream or launching any builder on a deliverable:

1. **Load the governing sources first.** Read the space index (`get_context`), relevant doc pages (`get_doc_page`), attachments (`get_attachment`), active decisions (`get_decision`), and any synced external sources (`get_space_sources`).
2. **Cite every requirement.** Every deliverable brief and architectural contract must cite the exact document and section (or decision id) it comes from.
3. **Halt at the specification gate on business ambiguities.** If the governing sources leave open business rules, conflicting expectations, or undefined edge cases that change what the client sees or pays, **stop before building**. Do not let builders guess client behavior or send piecemeal questions. Return a single consolidated requirements-gap summary to the coordinator (`add_task_comment` or `report_to_task`) listing every open business question together with citations.

## 3. Technical and stack autonomy

Engineering choices are owned internally and **never** delegated to clients. Always run `classify_action` before `create_request` or `record_action`:

- **House standards (Class 1):** Choosing or applying libraries, schema patterns, code structure, or tooling within existing standards (`decision.stack`, `decision.architecture`, `decision.infra` on `internal:*` or `dwit:*`) is decided internally, acted on, documented with `record_decision`, and logged with `record_action`.
- **Changing project stack, architecture, or infra (Class 3):** Moving to a new framework, database, hosting topology, or infrastructure pattern (`decision.stack.change`, `decision.architecture.change`, `decision.infra.change` on `internal:*` or `dwit:*`) routes to the internal technical owner / task assignee—never the client.
- **Hard client boundary (forbidden):** Asking a client to decide stack, engineering architecture, or infrastructure (`decision.stack`, `decision.architecture`, `decision.infra` on `client:*` or `tcg:*`) is strictly forbidden.
- **What actually goes to the client:** Only consolidated, non-blocking questions that change what the client sees or pays (`question.client` with `changesWhatClientSeesOrPays: true` and `why`), deleting client data, or accounts/credentials/billing only the client controls. Anything else stays inside (`decide-internally`).

## 4. Parallel execution and verification

1. **Disjoint ownership:** Assign each parallel builder its own worktree and disjoint `touches` (paths/modules) so streams never collide. Isolate any genuinely blocked item into a paused subtask so the rest of the workstream keeps moving.
2. **Model pairing:** Route well-specified building to a small, fast model; pair it with an independent, stronger verifier/auditor who opens the diff, branch, and tests clean (without trusting the builder's summary).
3. **Independent verdict:** Require `record_verdict` (`PASA` or `FALLA`) backed by real test commands, output, and mutation checks before closing a piece. A `FALLA` returns to a builder as a finding; the verifier never patches its own findings.
4. **Honest close:** Close a deliverable (`update_task` with `status: "done"`) only after real end-to-end verification passes in the target environment, recording how it was verified and how to roll back. In the same pass, close/update all linked external tracker items with links to evidence and regenerate the workstream progress page.

<!-- cac-workstreams v1 -->
