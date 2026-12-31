"""«Today» and a long «my work» for the fake server: invented data only.

    python3 -I mobile/scripts/fake_server.py 8787 long

gives sixty tasks in five spaces, with subtasks. `brief` picks what «Today»
answers: `ok`, `empty`, `none` or `failing`.

    curl -X POST localhost:8787/control -d '{"brief": "empty"}'
"""

from datetime import datetime, timedelta, timezone

SPACES = [("s1", "Product", "l1", "Backlog"), ("s2", "Operations", "l2", "This week"),
          ("s5", "Website", "l5", "Pages"), ("s6", "Billing", "l6", "Invoices"), ("s7", "Research", "l7", "Ideas")]

VERBS = ["Review", "Write", "Check", "Renew", "Plan", "Fix", "Tidy up", "Measure", "Agree", "Draft", "Test", "Move"]
THINGS = ["the welcome screen", "the invoice layout", "the staging certificate", "the search results",
          "the onboarding email", "the weekly report", "the backup schedule", "the price table",
          "the support notes", "the release checklist", "the contact form, and say who answers it when nobody is in"]


def title(n):
    return f"{VERBS[n % len(VERBS)]} {THINGS[(n * 7) % len(THINGS)]} ({n})"


def tasks(task):
    """Sixty rows as the backend lists them for «assigned to me»."""
    rows, seqs = [], {}

    def add(space, name, **more):
        seqs[space] = seqs.get(space, 0) + 1
        seq = seqs[space] + space * 100
        due = [None, -6, -1, 0, 1, 4, 12, None][(len(rows) * 3) % 8]
        priority = ["urgent", "high", "medium", "low", "none"][len(rows) % 5]
        status = ["pending", "in_progress", "in_progress"][len(rows) % 3]
        row = task(seq, "o1", space, name, priority, due, status, assignee="ana", **more)
        rows.append(row)
        return row

    for space, count in enumerate([18, 14, 9, 7, 2]):
        for n in range(count):
            parent = add(space, title(len(rows) + 1))
            # The first of each space has five subtasks, two of them done (and so
            # not in the open list): «2 of 5».
            if n == 0:
                parent.update(subtasksDone=2, subtasksTotal=5)
                for part in ["Collect what there is", "Ask for the missing part", "Show it to the team"]:
                    add(space, part, parentSeq=parent["seq"], parentTitle=parent["title"])
    # A subtask of someone else's task: its parent is not in the list.
    add(1, "Send the numbers for somebody else's plan", parentSeq=999, parentTitle="Next quarter's plan")
    return rows


def brief(rows, mode):
    if mode == "none":
        return None
    today = datetime.now(timezone(timedelta(hours=-6))).date()

    def line(row, **more):
        return {"orgId": "o1", "taskId": row["id"], "ref": f"demo-{row['seq']}", "title": row["title"], **more}

    empty = mode == "empty"
    awaiting = [] if empty else [
        {"orgId": "o1", "code": "req-2", "title": "Say yes to the message about the maintenance window", "who": "agent of Ana"},
        *[line(rows[n], who="agent of Lucia") for n in (0, 4, 7, 9, 11, 13)],
    ]
    due = [] if empty else [line(rows[n], due=str(today + timedelta(days=d)), overdue=d < 0) for n, d in ((1, -3), (2, 0), (5, -1))]
    blocked = [] if empty else [line(rows[n], who="Bea") for n in (15, 16, 18, 20)]
    sections = {"awaitingMe": awaiting, "due": due, "blocked": blocked, "staleHandoff": None, "basecampMine": None,
                "basecampTeam": None, "ciRed": None, "reviews": None}
    counts = {name: len(lines or []) for name, lines in sections.items()}
    if not empty:
        counts["awaitingMe"] = 11
    return {"id": "brief-1", "day": str(today), "builtAt": f"{today}T13:00:00Z", "counts": counts, "sections": sections}
