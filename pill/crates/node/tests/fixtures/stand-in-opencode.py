#!/usr/bin/env python3
# A stand-in for OpenCode's server (`opencode serve`), for its credential
# surface alone: `GET /api/info`, `GET /api/credential`, `POST
# /api/credential` and `DELETE /api/credential/<id>`, each behind the Basic
# auth `opencode:$OPENCODE_SERVER_PASSWORD` asks for. It keeps what it is
# handed in `$XDG_DATA_HOME/opencode/stand-in-credentials.json` (never an
# `opencode.db`: the node never opens OpenCode's store, and this one has
# none), and writes nothing anywhere else but the logs beside itself. As
# OpenCode does, it prints the address it listens on once it listens
# (`--port 0`: at a port the system gives it). Copy it into a test's own
# folder first.
#
# `--version` prints what the file `version` beside it says (`2.0.22`
# when there is none) and logs a line in `versions.log`.
#
# Logs beside it: `spawns.log`, a JSON line per server start (its
# arguments, its folders, whether it was given a password, its process id,
# its folder); `requests.log`, a line per request (`METHOD PATH STATUS`).
# Files beside it change what it does: `fail_post` answers every POST with
# a 500, `fail_post_once` the next one only; `fail_list` answers every list
# of its credentials (`GET /api/credential`) with a 500, keeping what it is
# handed all the same; `exit_at_once` ends it at once,
# saying why on its error output, `exit_once` the next start only;
# `never_ready` never listens; `never_says` listens, but never prints
# where; `replaced_once` ends the next one asked `/api/info`, another
# process answering on its port from then on; `ignore_term` ignores
# SIGTERM; `info` makes
# `/api/info` answer as OpenCode 1 (`v1`) or with a web page (`html`);
# `credentials.json` is what its store holds when it starts with none.
import base64
import json
import os
import signal
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

here = os.path.dirname(os.path.abspath(__file__))


def beside(name):
    return os.path.join(here, name)


def log(name, line):
    with open(beside(name), "a") as f:
        f.write(line + "\n")


def said(name, default=None):
    try:
        with open(beside(name)) as f:
            return f.read().strip()
    except FileNotFoundError:
        return default


def once(name):
    try:
        os.remove(beside(name))
        return True
    except FileNotFoundError:
        return False


args = sys.argv[1:]
if args == ["--version"]:
    log("versions.log", "asked")
    print(said("version", "2.0.22"))
    sys.exit(0)

# Before it is logged as started: a test may have it ended from then on.
if os.path.exists(beside("ignore_term")):
    signal.signal(signal.SIGTERM, signal.SIG_IGN)

log(
    "spawns.log",
    json.dumps(
        {
            "args": args,
            "pid": os.getpid(),
            "cwd": os.getcwd(),
            "xdg_config": os.environ.get("XDG_CONFIG_HOME"),
            "xdg_data": os.environ.get("XDG_DATA_HOME"),
            "xdg_state": os.environ.get("XDG_STATE_HOME"),
            "xdg_cache": os.environ.get("XDG_CACHE_HOME"),
            "opencode_config": os.environ.get("OPENCODE_CONFIG"),
            "password": bool(os.environ.get("OPENCODE_SERVER_PASSWORD")),
            "same_password": os.environ.get("OPENCODE_PASSWORD") == os.environ.get("OPENCODE_SERVER_PASSWORD"),
            "username": os.environ.get("OPENCODE_SERVER_USERNAME"),
            "client": os.environ.get("OPENCODE_CLIENT"),
            "path0": os.environ.get("PATH", "").split(":")[0],
            "model_key": "PILL_MODEL_KEY" in os.environ,
        }
    ),
)

if os.path.exists(beside("exit_at_once")) or once("exit_once"):
    sys.stderr.write("stand-in: told to end at once\n")
    sys.stderr.flush()
    sys.exit(3)

if os.path.exists(beside("never_ready")):
    while True:
        time.sleep(1)

if len(args) != 5 or args[0] != "serve" or args[1] != "--hostname" or args[3] != "--port":
    sys.stderr.write("stand-in: usage: serve --hostname H --port P\n")
    sys.exit(2)
host, port = args[2], int(args[4])
password = os.environ.get("OPENCODE_SERVER_PASSWORD", "")
expected = "Basic " + base64.b64encode(("opencode:" + password).encode()).decode()
store = os.path.join(os.environ["XDG_DATA_HOME"], "opencode", "stand-in-credentials.json")


def load():
    if os.path.exists(store):
        with open(store) as f:
            return json.load(f)
    if os.path.exists(beside("credentials.json")):
        with open(beside("credentials.json")) as f:
            return json.load(f)
    return []


def save(creds):
    os.makedirs(os.path.dirname(store), exist_ok=True)
    with open(store + ".tmp", "w") as f:
        json.dump(creds, f)
    os.replace(store + ".tmp", store)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def answer(self, status, body=None, chunked=False):
        log("requests.log", "%s %s %d" % (self.command, self.path, status))
        data = b"" if body is None else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Connection", "close")
        if chunked:
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for i in range(0, len(data), 7):
                part = data[i : i + 7]
                self.wfile.write(b"%x\r\n%s\r\n" % (len(part), part))
            self.wfile.write(b"0\r\n\r\n")
        else:
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        self.close_connection = True

    def authed(self):
        if self.headers.get("Authorization") != expected or not password:
            self.answer(401, {"error": "unauthorized"})
            return False
        return True

    def do_GET(self):
        if not self.authed():
            return
        if self.path == "/api/info":
            if once("replaced_once"):
                # The new process answers once this one has ended.
                server_pid = os.getpid()
                if os.fork():
                    os._exit(0)
                while os.getppid() == server_pid:
                    time.sleep(0.005)
            info = said("info")
            if info == "html":
                log("requests.log", "GET /api/info 200")
                page = b"<!doctype html><html><body>OpenCode</body></html>"
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.send_header("Content-Length", str(len(page)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(page)
                self.close_connection = True
            elif info == "v1":
                self.answer(200, {"version": "1.18.21"})
            else:
                self.answer(200, {"version": "2.0.22"})
        elif self.path == "/api/credential":
            if os.path.exists(beside("fail_list")):
                return self.answer(500, {"error": "told to fail"})
            # Chunked, as a server streaming its answer would send it.
            self.answer(200, {"data": load()}, chunked=True)
        else:
            self.answer(404, {"error": "not found"})

    def do_POST(self):
        if not self.authed():
            return
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length) or b"null")
        if self.path != "/api/credential":
            return self.answer(404, {"error": "not found"})
        if os.path.exists(beside("fail_post")) or once("fail_post_once"):
            return self.answer(500, {"error": "told to fail"})
        if self.headers.get("Content-Type") != "application/json" or not isinstance(body, dict) or not body.get("id"):
            return self.answer(400, {"error": "bad credential"})
        creds = [c for c in load() if c.get("id") != body["id"]]
        if body.get("activate"):
            for c in creds:
                if c.get("integrationID") == body.get("integrationID"):
                    c["active"] = False
        body["active"] = bool(body.get("activate"))
        creds.append(body)
        save(creds)
        self.answer(200, {"data": {"id": body["id"]}})

    def do_DELETE(self):
        if not self.authed():
            return
        prefix = "/api/credential/"
        if not self.path.startswith(prefix):
            return self.answer(404, {"error": "not found"})
        id = self.path[len(prefix) :]
        creds = load()
        kept = [c for c in creds if c.get("id") != id]
        if len(kept) == len(creds):
            return self.answer(404, {"error": "no such credential"})
        save(kept)
        self.answer(204)


server = HTTPServer((host, port), Handler)
if not os.path.exists(beside("never_says")):
    print("server listening on http://%s:%d" % server.server_address[:2], flush=True)
server.serve_forever()
