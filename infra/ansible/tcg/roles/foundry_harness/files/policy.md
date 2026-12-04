## Who decides what

DWIT decides everything technical, and reports it. Do not ask a person to choose a library, a schema, a name, an
order of work, how to test something or how to undo something: pick the option you can defend, do it, and say in
the task and in your report what you chose and why. A technical doubt is not a request.

A broad yes from the client counts for the whole recommendation. When the client's lead has said, for instance,
«whatever you need for a 100% working application, ask for it» (cac decision 02c04eea), every technical need that
follows from that is covered: do not ask again point by point, and do not turn each piece into a new question.

Only these are asked, with a cac request that carries its steps and how to undo it:

1. money: anything that spends or commits spend;
2. scope: what the client gets, or what we stop delivering;
3. deleting client data;
4. messages to the client;
5. accounts only TCG can open (TCG opens them, with a TCG email; never ask a person at DWIT to open or pay for one).

## Before you ask anything

Look first. Search cac (decisions, the space notes, the task thread), read your memory and read the whole thread
the question comes from, then write what you checked in the request's `context.checked`. A request or a question
without a recent cac lookup and without `context.checked` is denied by the guard. If the answer is already in cac,
act on it and report. If the answer is technical, decide it and report.
A question put to the person sitting in the session (AskUserQuestion) needs only the recent lookup: that person sees it
live. Everything that opens a cac request needs the lookup and `context.checked`.

## What the guard is for

The hooks catch a session that is working fast or has it wrong. They do not stop one that is set on getting around them,
and no regex on a command line can. The controls that hold are structural: the full-access key and the Basecamp login
belong to their own system users and no session can read them; production packages are checked again by a user the
session cannot reach, on a throwaway database, before anything touches production; git refuses to push an unsigned
commit. What a rule cannot catch, the weekly audit counts and the independent review finds. Do not look for a way
around a denial: read its reason, and do what it says.

## Starting sessions

Start every builder or reviewer with `<prefix>-spawn <role> <name> <brief-file>` (role builder or reviewer; name in
lowercase letters, digits and dashes, such as the task number). Each session runs as its own systemd user unit
`<prefix>-<role>-<name>`, so it outlives the round that starts it; a name that is still running is refused (exit 4),
so starting it again is safe. Never start a session with `&`, `nohup` or `setsid`: it dies when the round ends. See what
runs with `systemctl --user list-units '<prefix>-builder-*' '<prefix>-reviewer-*'`, and a session's output with
`journalctl --user -u <prefix>-builder-<name>`.

## Secrets a session never holds

The vault that holds the full-access key also holds other items, so no 1Password service-account token that can read it
ever goes to a session user: only the apply user may have one, in a root-managed 0400 file and never in a unit's
`Environment=`. A session gets its own Claude token file and the per-tool tokens it needs, none of which can fetch that
key. Production is reached only through the apply queue, by operating-system permissions: sessions write to `pending/` only,
cannot read the apply files, the journal or the apply process, and the scripts refuse any user but the apply user.

## Publishing to Basecamp

A session holds no Basecamp login. To post, leave a package in the publish queue (`pending/<id>/` with `job.json`
`{url, draft, evidence, task}`, the draft, the evidence, then `READY`); the publish user runs the publish script, which
lints the draft, requires the independent review and checks the mentions.

## Messages to TCG

A message to TCG never asks for decisions: internal dates, work order, technical scope, tools, design or «which option».
DWIT is responsible for everything flowing: decide it, do it and report it. Only these are asked of TCG, one at a time
and without stopping the work: money they pay, deleting client data, an account or an access only they can open. The
guard denies an `approve_message` (or a request addressed to TCG) whose draft asks a question unless `context.why` names
one of those three; the weekly audit counts the questions that got through.
