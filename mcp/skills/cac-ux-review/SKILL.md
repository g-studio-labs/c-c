---
name: cac-ux-review
description: >-
  Portable UX review rubric for cac apps (native GPUI desktop and Tauri reference). Use when auditing an area (Communications, Requests, My Work, Organization, Profile and Connect) for workflow friction, visual parity with Tauri, missing states, copy quality, keyboard navigation, and accessibility.
---

# UX Review

Review one area of cac's interface from a real team member's perspective. Do not modify product code during a review; leave structured, severity-rated findings on the task.

## Audience

The team coordinates client work and agent sessions: teammates open cac to see what is waiting for them (notifications, channel messages, DMs, tasks, and agent requests), respond, and configure organizations. They scan rather than read word-for-word and switch frequently between cac and other tools. Most users are non-developers.

## House UX Rules

1. **Tauri is the visual reference:** Native GPUI screens should match what the Tauri app shows and where actions live, unless there is a clear platform reason to differ. Missing capabilities or displaced controls are findings.
2. **No shrunk inputs:** Text inputs must never use `small` or `xsmall` sizing; choice chips must not be shrunk below readable touch/click targets.
3. **Stable reading context in Requests:** Opening or answering an item in Requests must never jump or shift what the user is currently reading.
4. **Confirm before shared creation:** Any button that creates a shared resource asks first and previews what will be sent.
5. **Confirm irreversible actions:** Every destructive or irreversible action requires a confirmation dialog stating what will be lost.
6. **Never refuse silently:** When an action is blocked, explain the reason clearly in the UI.

## Review Method

1. **List the area's jobs (3-8):** Write one line per job: `Here the user wants to ___; to do that they need to see ___; the action is ___.`
2. **Walk every job in code (and screenshots if available):** Trace from navigation rail to completion. Verify discoverability, clarity, post-action feedback (H1), and click count compared to Tauri.
3. **Heuristic pass (Nielsen H1-H10):** System status, user's language, undo/control, consistency, error prevention, recognition over recall, keyboard shortcuts, minimalism, actionable errors, contextual help.
4. **Verify all states for every list and panel:** Loading (never blank), empty (explains why and next step), error (plain language + retry), offline/reconnecting, and overflow (long names, long URLs, 300+ items).
5. **Audit UI copy:** Proper locale usage, zero internal IDs or `snake_case`, zero agent jargon, outcome-oriented button labels, readable dates and times.
6. **Check keyboard and accessibility:** Visible focus order, Enter/Escape handling, icon-only button tooltips and accessible names, and muted text contrast on dark themes.

## Severity Scale (Nielsen 0-4)

- **S4 (Critical):** User cannot complete the job, loses data, hits a misleading action, or triggers an irreversible action without confirmation.
- **S3 (Major):** Main path fails a step, or a daily workflow is significantly worse than Tauri.
- **S2 (Minor):** Slows the user down or causes hesitation, though the job can still be finished.
- **S1 (Cosmetic):** Visual polish or minor spacing issue.
- **S0:** Not an issue; omit from findings.

## Report Format

Post findings as one comment on the task via `add_task_comment`:

- `area`: reviewed area name
- `jobs`: one-line job list from step 1
- `findings` (highest severity first):
  - `[S<n>] <file:line> - <what happens, at which job step, and how Tauri handles it> -> <concrete fix>`
- `working_well`: 2-4 concise lines on what builders must preserve
- `checked`: files inspected and whether screenshots or live runs were performed

<!-- cac-ux-review v1 -->
