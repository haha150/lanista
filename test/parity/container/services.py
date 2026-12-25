#!/usr/bin/env python3
"""Small services next to the server: Headscale (tailnets) on 8480, and a website with TLS on 443 whose certificate names a revocation list."""
import hashlib
import json
import re
import ssl
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

state = {"users": [], "nodes": [{"id": "42", "givenName": "fixture", "online": True,
                                 "ipAddresses": ["100.64.0.42"], "user": {"name": "fixture"}}], "next": 1}
lock = threading.Lock()


class Headscale(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def answer(self, code, data):
        raw = json.dumps(data).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def handle_any(self):
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        body = json.loads(raw) if raw else {}
        with lock:
            if self.path == "/_state":  # for the scenario
                state.update(body)
                return self.answer(200, state)
            if self.command != "GET":
                with open("/parity/log/headscale.jsonl", "a") as f:
                    entry = {"method": self.command, "path": self.path, "body": body, "authorization": self.headers.get("Authorization")}
                    if "policy" in body:
                        entry["body"] = {"policy": json.loads(body["policy"])}
                    entry["body"].pop("expiration", None)
                    f.write(json.dumps(entry) + "\n")
            if self.headers.get("Authorization") != "Bearer parity-headscale":
                return self.answer(401, {"message": "Unauthorized"})
            self.answer(*self.act(self.path.replace("/api/v1/", "", 1).split("/"), body))

    def act(self, path, body):
        call = (self.command, path[0])
        if call == ("GET", "user"):
            return 200, {"users": state["users"]}
        if call == ("POST", "user"):
            u = {"id": str(state["next"]), "name": body["name"]}
            state["next"] += 1
            state["users"].append(u)
            return 200, {"user": u}
        if call == ("DELETE", "user"):
            state["users"] = [u for u in state["users"] if u["id"] != path[1]]
            return 200, {}
        if call == ("GET", "node"):
            return 200, {"nodes": state["nodes"]}
        if call == ("DELETE", "node"):
            if not any(n["id"] == path[1] for n in state["nodes"]):
                return 404, {"message": "node not found"}
            state["nodes"] = [n for n in state["nodes"] if n["id"] != path[1]]
            return 200, {}
        if call == ("PUT", "policy"):
            return 200, {"policy": body["policy"]}
        if call == ("POST", "preauthkey"):
            return 200, {"preAuthKey": {"key": "joinkey-%s" % "-".join(body.get("aclTags") or ["user", body["user"]])}}
        return 404, {"message": "Not Found"}

    do_GET = do_POST = do_PUT = do_DELETE = handle_any


class Website(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def log_message(self, *a):
        pass


class Guacamole(BaseHTTPRequestHandler):
    """Stands for the Guacamole VM (see boot.py)."""

    def request_api(self):
        prefix = "/guacamole/api/"
        if not self.path.startswith(prefix):
            return self.send_error(404)
        path = self.path[len(prefix):]
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.command == "POST" and path == "tokens":
            response = {"authToken": "parity-guac"}
        elif self.headers.get("Guacamole-Token") != "parity-guac":
            return self.send_error(403)
        else:
            response = self.database(path.removeprefix("session/data/postgresql/"), body)
            if response is None:
                return self.send_error(404)
        raw = json.dumps(response).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def database(self, path, body):
        # Each sync starts against an empty directory; this tests creation, not persistence.
        if self.command == "GET":
            if path in ("users", "userGroups", "activeConnections") or re.fullmatch(r"users/[^/]+/permissions", path):
                return {}
            if path == "connectionGroups/ROOT/tree":
                return {"identifier": "ROOT", "childConnectionGroups": []}
            if re.fullmatch(r"userGroups/[^/]+/permissions", path):
                return {"connectionGroupPermissions": {}, "connectionPermissions": {}, "sharingProfilePermissions": {}}
        if self.command == "POST" and path in ("users", "userGroups", "connections", "connectionGroups", "sharingProfiles"):
            record = json.loads(body)
            fields = ("name", "username", "identifier", "parentIdentifier", "primaryConnectionIdentifier")
            identity = [path] + [record.get(k) for k in fields]
            return {"identifier": hashlib.sha256(json.dumps(identity).encode()).hexdigest()[:12]}
        if self.command == "PATCH" and re.fullmatch(r"(users|userGroups)/[^/]+/(permissions|memberUsers)", path):
            return {}

    do_GET = do_POST = do_PATCH = request_api


if __name__ == "__main__":
    threading.Thread(target=ThreadingHTTPServer(("127.0.0.1", 8481), Guacamole).serve_forever, daemon=True).start()
    threading.Thread(target=ThreadingHTTPServer(("127.0.0.1", 8480), Headscale).serve_forever, daemon=True).start()
    website = ThreadingHTTPServer(("127.0.0.1", 443), Website)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain("/parity/allowed.pem", "/parity/allowed.key")
    website.socket = context.wrap_socket(website.socket, server_side=True, do_handshake_on_connect=False)
    website.serve_forever()
