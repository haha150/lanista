#!/usr/bin/env python3
"""coverage.py ROUTES_RS RUN: prints how often the run called every route, and with which answers. Fails when a route was never called or never answered with success."""
import glob
import json
import re
import sys

BASE = "/api/v2"
# Routes that are not in the list of routes.rs but registered next to it
EXTRA = [("GET", "/whoami"), ("GET", "/openapi"), ("GET", "=/ui/{path...}"), ("GET", "=/guacamole/{path...}"), ("GET", "=/"), ("GET", "=/lanista/{path...}"),
         ("POST", "=/api/collections/users/auth-with-password"), ("GET", "=/api/collections/{name}/records"), ("GET", "=/api/files/{path...}")]
# Routes that cannot succeed here, with the reason
NEVER = {
    "GET /range/sshconfig": "the server answers 501 on purpose",
    "POST /cluster/setup": "it changes the network of the server; test/lab/cluster.sh is for that",
    "GET /lanista/{path...}": "the documentation is not built into the program",
    "GET /openapi": "the documentation is not built into the program",
    "GET /guacamole/{path...}": "there is no Guacamole VM",
    "POST /git/deploy": "there is no VM of the Git server here; test/git has a real Forgejo",
    "DELETE /git/deploy": "there is no VM of the Git server here; test/git has a real Forgejo",
    "POST /git/sync": "there is no VM of the Git server here; test/git has a real Forgejo",
    "POST /git/open": "there is no VM of the Git server here; test/git has a real Forgejo",
    "GET /alerts": "the answer says how full the disk is, which changes; the unit tests and test/browser use it",
    "POST /alerts/addresses": "there is no web hook here; the unit tests have one",
    "DELETE /alerts/addresses/{id}": "there are no addresses, see above",
    "POST /alerts/test": "there are no addresses, see above",
    "POST /tailnets": "the server downloads Headscale from the internet",
}


def routes(source):
    text = open(source).read()
    found = [r for r in re.findall(r'\(\s*(GET|POST|PUT|PATCH|DELETE),\s*"([^"]*)",\s*\w+', text) if r not in EXTRA]
    if len(found) < 150:
        sys.exit("coverage.py does not understand the routes in " + source)
    return found + EXTRA


def pattern(path):
    path = path[1:] if path.startswith("=") else BASE + path
    out = re.sub(r"\\{\w+\\}", "[^/]+", re.escape(path)).replace(r"\{path\.\.\.\}", ".*")
    return re.compile("^" + re.sub(r"\\{[a-zA-Z]+\.*\\}", "[^/]+", out) + "/?$")


def main(source, run):
    calls = []
    catalog_responses = {}
    for f in sorted(glob.glob(run + "/steps/*.json")):
        for step in json.load(open(f)):
            for s in step.get("parallel", [step]):
                w = s["step"].split()
                if "status" in s:
                    method, path = ("GET", w[1]) if w[0] == "websocket" else (w[1], w[2])
                    calls.append((method, path.split("?")[0], s["status"]))
                    if method == "POST" and path == BASE + "/ansible/subscription-roles":
                        catalog_responses[w[0]] = (s["status"], s.get("body"))
    missing = 0
    table = [(m, p, pattern(p)) for m, p in routes(source)]
    hits = {}
    for method, path, status in calls:
        fits = [(p.count("{"), m, p) for m, p, r in table if m == method and r.match(path)]
        if fits:  # the most exact route, like the router of the server
            _, m, p = min(fits)
            hits.setdefault((m, p), []).append(status)
    for m, p, _ in table:
        got = hits.get((m, p), [])
        name = "%s %s" % (m, p.lstrip("="))
        note = ""
        if not got:
            note, missing = "MISSING", missing + 1
        elif name == "POST /ansible/subscription-roles":
            # InstallSubscriptionRoles always returns this specific error, not a generic 404.
            expected = (404, {"error": "subscription roles do not exist in Lanista: install roles from Ansible Galaxy, a git source, or a local tarball instead"})
            if (all(catalog_responses.get(actor) == expected for actor in ("admin", "alice"))
                    and catalog_responses.get("nobody", (None,))[0] == 401):
                note = "(verified unavailable catalog and authentication)"
            else:
                note, missing = "UNEXPECTED CATALOG RESPONSE", missing + 1
        elif not any(s < 400 for s in got):
            if name in NEVER:
                note = "(%s)" % NEVER[name]
            else:
                note, missing = "NEVER WORKED", missing + 1
        print("%-7s %-46s %3d calls  %s %s" % (m, p.lstrip("="), len(got), " ".join("%s:%d" % (s, got.count(s)) for s in sorted(set(got))), note))
    print("%d routes, %d calls, %d routes not covered" % (len(table), len(calls), missing))
    return 1 if missing else 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))
