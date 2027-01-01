"""The people of the organization and the invitations, for the fake server."""

import threading

from fake_tasks import PEOPLE

LOCK = threading.Lock()
MEMBERS = [
    {"userId": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@example.test", "role": "admin"},
    {"userId": "u3", "username": "bob", "name": "Bob Lane", "email": "bob@example.test", "role": "member"},
    {"userId": "u7", "username": "pending-7f", "email": "new.hire@example.test", "role": "viewer", "setupPending": True},
]
SENT = [
    {"id": "i1", "role": "member", "invitedUser": "pat", "expiresAt": "2030-01-01T00:00:00Z"},
    {"id": "i2", "role": "viewer", "invitedUser": "kim", "expiresAt": "2020-01-01T00:00:00Z"},
]
RECEIVED = [{"id": "i9", "role": "member", "orgName": "North Lab", "invitedBy": "bob", "expiresAt": "2030-01-01T00:00:00Z"}]
# Who may be added without being asked; everyone else has to accept. The search itself is `fake_tasks.PEOPLE`.
OWN = {"u10"}
NAMES = {person["id"]: person["username"] for person in PEOPLE}


PROJECTS = [
    {"id": "r1", "orgId": "o1", "name": "Shop front", "isActive": True, "rateLimitPerHour": 60, "rateLimitPerReporterPerHour": 5},
    {"id": "r2", "orgId": "o1", "name": "Old kiosk", "isActive": False, "rateLimitPerHour": 20, "rateLimitPerReporterPerHour": 2},
]


# The organization where `ana` administers nothing.
HARBOR = [
    {"userId": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@example.test", "role": "member"},
    {"userId": "u3", "username": "bob", "name": "Bob Lane", "email": "bob@example.test", "role": "admin"},
    {"userId": "u5", "username": "bea", "name": "Bea Santos", "email": "bea@example.test", "role": "member"},
    {"userId": "u11", "username": "nora", "name": "Nora Vidal", "email": "nora@example.test", "role": "member"},
    {"userId": "u12", "username": "hugo", "name": "Hugo Prieto", "email": "hugo@example.test", "role": "member"},
]


def get(handler, path):
    if path == "/api/v1/organizations/o2/members":
        handler.ok(HARBOR)
    elif path == "/api/v1/organizations/o1/members":
        handler.ok(MEMBERS)
    elif path == "/api/v1/organizations/o1/invitations":
        handler.ok(SENT)
    elif path == "/api/v1/report-projects/":
        handler.ok(PROJECTS)
    elif path == "/api/v1/invitations/":
        handler.ok(RECEIVED)
    else:
        return False
    return True


def handles(path):
    return path.startswith("/api/v1/invitations/") or (
        path.startswith("/api/v1/organizations/") and any(part in path for part in ("/members", "/invitations", "/accounts"))
    )


def change(handler, method, path, body):
    parts = path.rstrip("/").split("/")
    with LOCK:
        if path.startswith("/api/v1/invitations/"):
            RECEIVED[:] = [one for one in RECEIVED if one["id"] != parts[-2]]
        elif parts[-1] == "accounts":
            MEMBERS.append({"userId": f"u{len(MEMBERS) + 20}", "username": "pending-new", "name": body["name"], "email": body["email"], "role": body["role"], "setupPending": True})
            return handler.ok({"status": "created", "emailSent": False, "link": "https://cac.example.test/welcome/0f3a9c"})
        elif "accounts" in parts:
            return handler.ok({"status": "created", "emailSent": True})
        elif parts[-1] == "members":
            if body["userId"] not in OWN:
                return handler.refuse(403, "invite-required", "Invite them instead")
            MEMBERS.append({"userId": body["userId"], "username": NAMES.get(body["userId"], body["userId"]), "role": body["role"]})
        elif "members" in parts:
            if method == "DELETE":
                MEMBERS[:] = [one for one in MEMBERS if one["userId"] != parts[-1]]
            else:
                for one in MEMBERS:
                    if one["userId"] == parts[-1]:
                        one["role"] = body["role"]
        elif parts[-1] == "invitations":
            who = NAMES.get(body["userId"], body["userId"])
            SENT.append({"id": f"i{len(SENT) + 30}", "role": body["role"], "invitedUser": who, "expiresAt": "2030-01-01T00:00:00Z"})
        elif method == "DELETE":
            SENT[:] = [one for one in SENT if one["id"] != parts[-1]]
        else:
            for one in SENT:
                if one["id"] == parts[-2]:
                    one["expiresAt"] = "2030-01-01T00:00:00Z"
    return handler.ok({})
