#!/usr/bin/env python3
# A stand-in for Muse Code's MSP host (`muse serve`), for its account surface
# alone: `initialize`, `account/read`, `usage/read`, `account/loginStart`
# (a device-code sign-in approved once the file `approve` appears beside its
# login, or beside itself,
# login), and `account/logout`. It keeps its login where Muse keeps it,
# `$XDG_CONFIG_HOME/muse/auth.json`, and writes nothing anywhere else but the
# logs beside itself: each run's `XDG_CONFIG_HOME` in `spawns.log` and each
# sign-in started in `logins.log`. Copy it into a test's own folder first.
# Files beside it change what it does: `verification_url` is the sign-in page
# it gives; `hang` makes it never answer `account/read`; an `approve` that
# says `deny` denies the sign-in. As Muse 1.4.28 does, it ends at once,
# answering nothing (`Muse stdout closed`), where its `settings.json` is
# there with no top-level `schema_version`. Muse 1.5.5 with a key stored asks
# the gateway that file names (`endpoint_transport`) for its models as it
# starts, sending the key: each run logs in `gateway.log` the one its file
# named then, or `none`.
import json
import os
import sys
import time

# For the node's look at Muse's models (`model/list`, Muse Code 1.4.28's six
# Meta models, sent after a notification), it also logs beside itself its
# arguments in `args.log`, whether it was given a `META_API_KEY` in
# `api_key.log`, its process id in `pid.log` and each request's method in
# `methods.log`. More files beside it: `models.json` is the `model/list`
# result it gives; `hang_models` makes it never answer `model/list`;
# `huge_line` makes it answer with a line past any bound; `bad_byte` sends a
# line that is no UTF-8 first; `no_account` answers `account/read` as a host
# with no account surface (method not found).

# Asked its version, it says one newer than any real Muse and logs nothing:
# the node runs the newest Muse it finds, and a machine may have a real one.
if sys.argv[1:] == ["--version"]:
    print("Muse Code 9999.0.0 (stand-in)")
    sys.exit(0)

here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "spawns.log"), "a") as log:
    log.write(os.environ.get("XDG_CONFIG_HOME", "") + "\n")
with open(os.path.join(here, "args.log"), "a") as log:
    log.write(" ".join(sys.argv[1:]) + "\n")
with open(os.path.join(here, "api_key.log"), "a") as log:
    log.write(("given" if "META_API_KEY" in os.environ else "none") + "\n")
with open(os.path.join(here, "pid.log"), "a") as log:
    log.write(str(os.getpid()) + "\n")
conf = os.path.join(os.environ["XDG_CONFIG_HOME"], "muse")
auth = os.path.join(conf, "auth.json")
settings = os.path.join(conf, "settings.json")
read = None
if os.path.exists(settings):
    try:
        with open(settings) as kept:
            read = json.load(kept)
    except ValueError:
        read = None
    if not isinstance(read, dict) or "schema_version" not in read:
        sys.stderr.write("settings.json: missing schema_version\n")
        sys.exit(1)
with open(os.path.join(here, "gateway.log"), "a") as log:
    log.write(json.dumps((read or {}).get("endpoint_transport", "none")) + "\n")


def send(frame):
    frame["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(frame) + "\n")
    sys.stdout.flush()


ALL = ["minimal", "low", "medium", "high", "xhigh", "max"]


def model(id, default=False, variants=ALL):
    return {"modelId": id, "providerId": "meta", "displayLabel": id, "isDefault": default, "variants": variants,
            "defaultReasoningEffort": "high", "contextLimit": 1007997, "outputLimit": 128000}


def models():
    given = os.path.join(here, "models.json")
    if os.path.exists(given):
        with open(given) as kept:
            return json.load(kept)
    return {"models": [model("muse-wonder-1.0", True), model("muse-wonder-full-1.0"), model("muse-ember-1.1"),
                       model("muse-ember-1.0"), model("muse-spark-1.3"), model("muse-spark-1.2", variants=ALL[:5])]}


def account():
    if os.path.exists(auth):
        with open(auth) as kept:
            label = json.load(kept)["label"]
        return {"state": "accountLogin", "label": label, "avatarUrl": "https://muse.invalid/a.png", "credentialRequired": True}
    return {"state": "loggedOut", "credentialRequired": True}


for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    if "id" not in msg or "method" not in msg:
        continue
    method, id = msg["method"], msg["id"]
    with open(os.path.join(here, "methods.log"), "a") as log:
        log.write(method + "\n")
    if method == "initialize":
        send({"id": id, "result": {"schema": {"version": 1}, "serverInfo": {"version": "1.4.28"}, "grantedCapabilities": []}})
    elif method == "account/read" and os.path.exists(os.path.join(here, "no_account")):
        send({"id": id, "error": {"code": -32601, "message": "method not found: " + method}})
    elif method == "account/read":
        if os.path.exists(os.path.join(here, "hang")):
            time.sleep(3600)
        send({"id": id, "result": account()})
    elif method == "usage/read":
        send({"id": id, "result": {"usage": {"observedAtMs": 1, "tier": "pro",
            "window": {"usedPercent": 42.5, "resetsAtMs": 1000, "windowDurationMins": 300},
            "weekly": {"usedPercent": 104.5, "resetsAtMs": 2000}}}})
    elif method == "model/list":
        if os.path.exists(os.path.join(here, "hang_models")):
            time.sleep(3600)
        if os.path.exists(os.path.join(here, "huge_line")):
            sys.stdout.write("x" * (11 * 1024 * 1024))
            sys.stdout.flush()
            time.sleep(3600)
        if os.path.exists(os.path.join(here, "bad_byte")):
            sys.stdout.flush()
            sys.stdout.buffer.write(b'{"jsonrpc":"2.0","method":"note","params":{"text":"\xff"}}\n')
            sys.stdout.buffer.flush()
        send({"method": "serve/statusChanged", "params": {"status": "ready"}})
        send({"id": id, "result": models()})
    elif method == "account/logout":
        if os.path.exists(auth):
            os.remove(auth)
        send({"id": id, "result": account()})
    elif method == "account/loginStart":
        with open(os.path.join(here, "logins.log"), "a") as log:
            log.write("start\n")
        page = os.path.join(here, "verification_url")
        url = open(page).read().strip() if os.path.exists(page) else "https://muse.invalid/device"
        send({"id": id, "result": {"verificationUrl": url, "userCode": "ABCD-1234"}})
        # Beside its login, or beside itself (a run in a config root made
        # for it alone, whose path the test cannot know before).
        approve = None
        while approve is None:
            approve = next((p for p in (os.path.join(conf, "approve"), os.path.join(here, "approve")) if os.path.exists(p)), None)
            if approve is None:
                time.sleep(0.05)
        with open(approve) as said:
            denied = said.read().strip() == "deny"
        os.remove(approve)
        if denied:
            send({"method": "account/loginCompleted", "params": {"outcome": "denied", "message": "The sign-in was denied."}})
            continue
        os.makedirs(conf, exist_ok=True)
        with open(auth, "w") as kept:
            json.dump({"label": "a@example.com"}, kept)
        send({"method": "account/loginCompleted", "params": {"outcome": "granted"}})
    else:
        send({"id": id, "error": {"code": -32601, "message": "method not found: " + method}})
