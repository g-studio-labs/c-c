#!/usr/bin/env python3
"""Exit 0 only if the scale set has no job running or assigned, in the cluster and in GitHub.

Exit 3: busy (lists what). Exit 1: could not tell, which callers treat as busy.
El secreto de la App se lee del clúster: nada pasa por Ansible ni por el log.
"""

import argparse
import base64
import json
import os
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request

BUSY = 3


class Unknown(Exception):
    pass


def kubectl(*args):
    done = subprocess.run(["kubectl", *args, "-o", "json"], capture_output=True, text=True)
    if done.returncode != 0:
        raise Unknown(f"kubectl {' '.join(args[:4])}: {done.stderr.strip()}")
    return json.loads(done.stdout)


def b64url(raw):
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode()


def app_jwt(app_id, pem):
    now = int(time.time())
    head = b64url(json.dumps({"alg": "RS256", "typ": "JWT"}).encode())
    body = b64url(json.dumps({"iat": now - 60, "exp": now + 540, "iss": app_id}).encode())
    signed = f"{head}.{body}".encode()
    # La llave va por una tubería: no toca el disco ni la línea de comandos.
    read, write = os.pipe()

    def feed():
        with os.fdopen(write, "wb") as out:
            out.write(pem)

    threading.Thread(target=feed, daemon=True).start()
    try:
        done = subprocess.run(["openssl", "dgst", "-sha256", "-sign", f"/dev/fd/{read}"],
                              input=signed, capture_output=True, pass_fds=(read,))
    finally:
        os.close(read)
    if done.returncode != 0:
        raise Unknown("openssl could not sign with the App key")
    return f"{head}.{body}.{b64url(done.stdout)}"


def call(url, authorization, body=None, method=None):
    request = urllib.request.Request(url, method=method, data=None if body is None else json.dumps(body).encode())
    request.add_header("Authorization", authorization)
    request.add_header("Accept", "application/vnd.github+json")
    request.add_header("Content-Type", "application/json")
    request.add_header("User-Agent", "cac-runner-isolated-remove")
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        raise Unknown(f"GitHub answered {error.code} to {url.split('?')[0]}") from None
    except (urllib.error.URLError, ValueError) as error:
        raise Unknown(f"GitHub at {url.split('?')[0]}: {error}") from None


def statistics(api, config_url, secret, scale_set_id):
    """The calls of github.com/actions/scaleset: App token, registration token, Actions service."""
    data = {k: base64.b64decode(v) for k, v in secret["data"].items()}
    jwt = app_jwt(data["github_app_id"].decode(), data["github_app_private_key"])
    installation = data["github_app_installation_id"].decode()
    token = call(f"{api}/app/installations/{installation}/access_tokens", f"Bearer {jwt}", method="POST")["token"]
    path = config_url.split("://", 1)[1].split("/", 1)[1].strip("/")
    scope = f"repos/{path}" if "/" in path else f"orgs/{path}"
    registration = call(f"{api}/{scope}/actions/runners/registration-token", f"Bearer {token}", method="POST")["token"]
    connection = call(f"{api}/actions/runner-registration", f"RemoteAuth {registration}",
                      body={"url": config_url, "runner_event": "register"})
    found = call(f"{connection['url'].rstrip('/')}/_apis/runtime/runnerscalesets/{scale_set_id}?api-version=6.0-preview",
                 f"Bearer {connection['token']}")
    stats = found.get("statistics")
    if not isinstance(stats, dict) or not all(k in stats for k in ("totalAssignedJobs", "totalRunningJobs")):
        raise Unknown("GitHub did not say how many jobs the scale set has")
    return stats


def cluster_jobs(namespace, name):
    jobs = []
    for runner in kubectl("-n", namespace, "get", "ephemeralrunners.actions.github.com")["items"]:
        meta, status = runner["metadata"], runner.get("status") or {}
        if meta.get("labels", {}).get("actions.github.com/scale-set-name", name) != name:
            continue
        if status.get("phase") in ("Succeeded", "Failed"):
            continue
        if status.get("jobId") or status.get("jobRequestId"):
            jobs.append("%s %s «%s» run %s (runner %s)" % (
                status.get("jobRepositoryName", "?"), status.get("jobWorkflowRef", "?"),
                status.get("jobDisplayName", "?"), status.get("workflowRunId", "?"), meta["name"]))
    return jobs


def check(args):
    found = kubectl("-n", args.namespace, "get", "autoscalingrunnersets.actions.github.com")["items"]
    sets = [s for s in found if s["metadata"]["name"] == args.name]
    if not sets:
        raise Unknown(f"no AutoscalingRunnerSet {args.name} in {args.namespace}")
    spec, annotations = sets[0]["spec"], sets[0]["metadata"].get("annotations") or {}
    scale_set_id = annotations.get("runner-scale-set-id")
    if not scale_set_id:
        raise Unknown("the scale set has no runner-scale-set-id: check it by hand in GitHub")
    jobs = cluster_jobs(args.namespace, args.name)
    secret = kubectl("-n", args.namespace, "get", "secret", spec["githubConfigSecret"])
    stats = statistics(args.api_url.rstrip("/"), spec["githubConfigUrl"], secret, scale_set_id)
    assigned, running = stats["totalAssignedJobs"], stats["totalRunningJobs"]
    if jobs or assigned or running:
        lines = [f"{args.name} has jobs: GitHub counts {assigned} assigned, {running} running."] + jobs
        if assigned > len(jobs):
            lines.append(f"{assigned - len(jobs)} assigned and not yet on a runner (GitHub gives only the count).")
        print("\n".join(lines))
        return BUSY
    print(f"{args.name}: no jobs (GitHub: 0 assigned, 0 running).")
    return 0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("namespace")
    parser.add_argument("name")
    parser.add_argument("--api-url", default="https://api.github.com")
    parser.add_argument("--checks", type=int, default=1, help="readings in a row that must all be idle")
    parser.add_argument("--interval", type=float, default=20)
    args = parser.parse_args()
    try:
        for reading in range(args.checks):
            if reading:
                time.sleep(args.interval)
            code = check(args)
            if code:
                return code
        return 0
    except (Unknown, KeyError, IndexError) as error:
        print(f"cannot confirm that {args.name} has no jobs: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
