#!/usr/bin/env bash
# The security rules every workflow in .github/workflows keeps, and every
# action in .github/actions as far as they apply to one, offline:
#   1. each is started by the events in TRIGGERS alone: pull_request_target,
#      workflow_run, issue_comment and others like them give a run an outsider
#      starts this repository's secrets and token;
#   2. each says `permissions:` at its top, and it is `contents: read` alone
#      (a job that needs more asks for it itself);
#   3. every action is pinned to a full commit SHA and is one whose caches are
#      known (ACTIONS below), or is this repository's;
#   4. every checkout says `persist-credentials: false`;
#   5. every job has a timeout-minutes;
#   6. no `run:`, no `shell:` (a step's or a default) and no script handed to an
#      action or a workflow has a `${{ }}` in it: a value reaches a script
#      through env;
#   7. the workflows that build, sign or publish (NO_CACHE below), any that
#      has a secret, an environment or a write permission, and those they
#      call, use no GitHub Actions cache at all;
#   8. elsewhere only a push to main may write one, so a pull request can
#      neither poison a cache nor push main's out;
#   9. a fork's pull request is told by head.repo.full_name and the author's
#      type, never by head.repo.fork, which is null (so "not a fork") once the
#      fork is deleted, and lets a bot through;
#  10. nothing is given the whole `secrets` context (`toJSON(secrets)`), and
#      another repository's workflow is given secrets by name, never all of
#      them (`secrets: inherit`) or one only the run knows;
#  11. a job that names a secret other than GITHUB_TOKEN, or has one from its
#      workflow's top, names the environment it is kept in: a repository's
#      secret is any branch's to read, an environment's only those it lets in.
#      (A job that calls a workflow can name none. The jobs of one of this
#      repository's are held to this rule where they are; another
#      repository's are not read here, and rule 10 says what it is given.)
# The rules are then broken one at a time in a small repository of its own,
# and each break must be refused.
#
# Then the installers pill.dev serves (install.sh, install.ps1): release.yml
# takes them from the released commit alone and before the sums are made, and
# mirror.yml's own steps are run against stand-ins, so one that is not the
# tag's commit's, is not the one the signed manifest names, or does not pass
# its checks mirrors nothing, and pill.dev's move after the channel, on stable
# alone.
#
# The workflows are read by a small YAML reader below, which stops at any
# YAML it does not know (anchors, tags, a key twice, any whitespace but plain
# spaces and line feeds), and every key of a workflow, a job and a step must
# be one GitHub documents, in its own case, so nothing it misreads or does not
# know passes. Needs python3, its standard library alone, and jq, which
# mirror.yml's steps run.
#
#   bash pill/scripts/tests/ci-security.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-ci-security-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT

cat >"$tmp/rules.py" <<'PY'
import json, os, re, sys

# Built, signed or published: a cache is another run's files, so none here,
# nor in a workflow that holds a secret (Checks.holds).
NO_CACHE = ("release.yml", "mirror.yml", "deploy-app-pages.yml", "harness-smoke.yml", "vm-image.yml", "sccache-warm.yml")

# What may start a workflow. Before adding one, see who can set it off and
# whether its run then has this repository's secrets: an issue, a comment, a
# discussion, a fork or a star is anyone's.
TRIGGERS = ("pull_request", "push", "workflow_dispatch", "workflow_call", "schedule", "release")

# Every action a workflow may use, and what turns off the cache it keeps unless
# told not to. Before adding one, read its action.yml, and its code, at the
# commit pinned: many cache by default. Read them again at each new commit,
# Dependabot's too: these go by name, so a version that starts to cache by
# default, or renames its switch, passes here unseen.
ACTIONS = {
    "actions/checkout": {},
    "actions/upload-artifact": {},
    "actions/download-artifact": {},
    "actions/attest-build-provenance": {},
    "actions/setup-node": {"package-manager-cache": "false"},
    "oven-sh/setup-bun": {"no-cache": "true"},
    # Nothing but a cache: its save-if is checked on its own.
    "swatinem/rust-cache": {},
    # In no workflow today.
    "actions/setup-go": {"cache": "false"},
    "astral-sh/setup-uv": {"enable-cache": "false"},
    "docker/setup-buildx-action": {"cache-binary": "false"},
    "docker/setup-qemu-action": {"cache-image": "false"},
}
# rust-cache's save-if, to the letter: false but for a push to main. Never a
# form that can be empty, which rust-cache takes for true.
MAIN_PUSH = "${{ github.event_name == 'push' && github.ref == 'refs/heads/main' }}"

# The keys GitHub documents. One it does not (`Run:`, which it may read all
# the same) is refused, or what is under it would go unchecked.
KEYS = {
    "workflow": "name run-name on permissions env defaults concurrency jobs",
    "job": "name permissions needs if runs-on environment concurrency outputs env defaults steps timeout-minutes strategy continue-on-error container services uses with secrets",
    "strategy": "matrix fail-fast max-parallel",
    "defaults": "run",
    "defaults' run": "shell working-directory",
    "step": "id if name uses run working-directory shell with env continue-on-error timeout-minutes",
    "job's environment": "name url deployment",
    "action": "name author description inputs outputs runs branding",
    "runs": "using steps main pre pre-if post post-if image entrypoint pre-entrypoint post-entrypoint args env",
}
# One part of an action's path: never empty, `.` or `..`, which would spell an
# action another way than the rules look for.
PART = r"(?!\.\.?(?:/|@|$))[A-Za-z0-9_.-]+"
# An input an action runs: github-script's `script`, and others' by their names
# (not `description`).
SCRIPT = r".*script(?!ion).*|run|args|entrypoint|(.*[-_])?(cmd|commands?)"


class Unread(Exception):
    pass


class Reader:
    """The YAML the workflows are written in: block maps and lists, one-line
    flow ones, quoted and plain scalars, | and > blocks. Every scalar is read
    as a string. Anything else is an error, never a guess."""

    KEY = re.compile(r"""("[^"\\]*"|'[^']*'|[A-Za-z0-9_./-]+):(?: +(.*))?$""")

    def __init__(self, text):
        self.lines, self.at = text.split("\n"), 0
        # Every other character YAML may end a line at, wherever it is (in a
        # comment too, which would end there), and every space but the plain
        # one: Python would trim it, or take it for the space before a `#`,
        # where YAML has it as a letter of the value.
        for self.at, line in enumerate(self.lines):
            if re.search("[^\\S ]|[\x00-\x1f\x7f-\x9f\ufeff]", line):
                self.fail("a tab, a carriage return, a space that is not a plain one or a control character")
        self.at = 0

    def fail(self, why):
        raise Unread(f"line {self.at + 1}: {why}")

    def peek(self):
        """(indent, text) of the next line that says something."""
        while self.at < len(self.lines):
            line = self.lines[self.at]
            said = line.lstrip(" ")
            if said and not said.startswith("#"):
                return len(line) - len(said), said.rstrip()
            self.at += 1
        return None

    def document(self):
        got = self.peek()
        if not got or got[0] != 0:
            self.fail("not a map at its top")
        doc = self.map(0)
        if self.peek():
            self.fail("not read to its end")
        return doc

    def block(self, indent):
        said = self.peek()[1]
        return self.list(indent) if said == "-" or said.startswith("- ") else self.map(indent)

    def list(self, indent):
        out = []
        while (got := self.peek()) and got[0] == indent and (got[1] == "-" or got[1].startswith("- ")):
            rest = got[1][1:].lstrip(" ")
            if not rest or rest.startswith("#"):
                self.at += 1
                out.append(self.below(indent))
            elif rest.startswith("- "):
                self.fail("a list on a list's own line")
            elif self.KEY.match(rest):
                # The item's first key: read it as a line of its own.
                deeper = indent + len(got[1]) - len(rest)
                self.lines[self.at] = " " * deeper + rest
                out.append(self.map(deeper))
            else:
                out.append(self.value(rest, indent))
        if got and got[0] > indent:
            self.fail("indented further than its list")
        return out

    def map(self, indent):
        out = {}
        while (got := self.peek()) and got[0] == indent:
            m = self.KEY.match(got[1])
            if not m:
                self.fail(f"not a key: {got[1]}")
            key, rest = m.group(1), m.group(2) or ""
            if key[0] in "\"'":
                key = key[1:-1]  # the outer pair alone: any inside is the name's
            if key in out:
                self.fail(f"{key} twice")
            if not rest or rest.startswith("#"):
                self.at += 1
                after = self.peek()
                if after and after[0] == indent and (after[1] == "-" or after[1].startswith("- ")):
                    out[key] = self.list(indent)
                else:
                    out[key] = self.below(indent)
            else:
                out[key] = self.value(rest, indent)
        if got and got[0] > indent:
            self.fail("indented further than its map")
        return out

    def below(self, indent):
        got = self.peek()
        return self.block(got[0]) if got and got[0] > indent else None

    def value(self, said, indent):
        """What a key or a dash is followed by on its line."""
        if said[0] in "|>":
            if not re.match(r"[|>][+-]?(\s+#.*)?$", said):
                self.fail(f"a block header it does not know: {said}")
            self.at += 1
            body = []
            while self.at < len(self.lines):
                line = self.lines[self.at]
                if line.strip() and len(line) - len(line.lstrip(" ")) <= indent:
                    break
                body.append(line)
                self.at += 1
            depths = [len(l) - len(l.lstrip(" ")) for l in body if l.strip()]
            depth = min(depths, default=0)
            if depths and depths[0] != depth:
                self.fail("a block whose first line is not its least indented")
            return "\n".join(l[depth:] for l in body).strip("\n")
        if said[0] in "\"'[{":
            value, rest = self.flow(said)
            if rest.strip() and not re.match(r"\s+#", rest):
                self.fail(f"more after a value: {rest}")
        else:
            value = re.split(r"\s+#", said, maxsplit=1)[0]
            if said[0] in "&*!%@`?" or re.search(r":(\s|$)", value):
                self.fail(f"YAML it does not know: {said}")
        self.at += 1
        return value

    def flow(self, said):
        """A quoted scalar, or a [list] or {map} on one line, and what is after it."""
        if said[0] == '"':
            m = re.match(r'"(?:[^"\\]|\\.)*"', said)
            try:
                return json.loads(m.group(0)), said[m.end():]
            except (AttributeError, ValueError):
                self.fail(f"a string it does not know: {said}")
        if said[0] == "'":
            m = re.match(r"'((?:[^']|'')*)'(?!')", said)
            if not m:
                self.fail(f"a string it does not know: {said}")
            return m.group(1).replace("''", "'"), said[m.end():]
        if said[0] not in "[{":
            m = re.match(r"[^][{},:#&*!%@`?\"']+", said)
            if not m:
                self.fail(f"YAML it does not know: {said}")
            return m.group(0).strip(), said[m.end():]
        close, out = ("]", []) if said[0] == "[" else ("}", {})
        said = said[1:].lstrip(" ")
        while not said.startswith(close):
            if not said:
                self.fail("a flow value over more than one line")
            item, said = self.flow(said)
            said = said.lstrip(" ")
            if close == "]":
                out.append(item)
            else:
                if not isinstance(item, str) or item in out or not said.startswith(": "):
                    self.fail("a flow map it does not know")
                out[item], said = self.flow(said[2:].lstrip(" "))
                said = said.lstrip(" ")
            if said.startswith(","):
                said = said[1:].lstrip(" ")
            elif not said.startswith(close):
                self.fail("a flow value it does not know")
        return out, said[1:]


def read(path):
    with open(path, encoding="utf-8", newline="") as f:
        text = f.read()
    try:
        return Reader(text).document()
    except Unread as e:
        raise Unread(f"{os.path.basename(path)}: cannot be read: {e}") from None


def scalars(node):
    if isinstance(node, dict):
        for k, v in node.items():
            yield k
            yield from scalars(v)
    elif isinstance(node, list):
        for v in node:
            yield from scalars(v)
    elif node is not None:
        yield node


def expressions(text):
    """What is inside each `${{ }}` of `text`: a '}}' in a string ends none, and
    one that is never closed goes on to the end."""
    at = text.find("${{")
    while at >= 0:
        end = re.compile(r"(?:'[^']*'|[^'}]|}(?!}))*").match(text, at + 3).end()
        if not text.startswith("}}", end):
            end = len(text)
        yield text[at + 3:end]
        at = text.find("${{", end)


# A string, passed over whole, or the word `secrets` and what it is asked for.
# A name may have a `-` in it: `scan-secrets` is another.
SECRETS = re.compile(r"'(?:[^']|'')*'|(?<![\w-])(secrets)(?![\w-])(?:\s*\.\s*([\w-]+)|\s*\[\s*'([^']*)'\s*\])?", re.I)


def secrets_named(text):
    """Each time an expression in `text` reads the secrets context: the words
    that do, and the one secret's name in capitals ('' for one only the run
    knows, None for all of them)."""
    for said in expressions(text):
        for m in SECRETS.finditer(said):
            # After a dot it is a name in another context: `inputs.secrets`.
            if not m.group(1) or said[:m.start()].rstrip().endswith("."):
                continue
            name = m.group(2) or m.group(3)
            if not name:
                name = "" if re.match(r"\s*\[(?!\s*\*)", said[m.end(1):]) else None
            yield m.group(0), name and name.upper()


def secret_in(node):
    """The words that name a secret other than GITHUB_TOKEN in `node`, if any do."""
    for text in scalars(node):
        for said, name in secrets_named(text):
            if name != "GITHUB_TOKEN":
                return said
    return None


def main_push_or_empty(value):
    """setup-node's `cache:`, which has no save-if and takes empty for none: a
    chain of && with both conditions in it, then `&& 'npm' || ''`."""
    m = re.fullmatch(r"\$\{\{ (.*) && '[a-z]+' \|\| '' \}\}", value)
    if not m:
        return False
    terms = m.group(1).split(" && ")
    # Each a plain comparison: no parentheses, so no `!( ... )` around them.
    plain = all(re.fullmatch(r"!?[a-z_.]+|[a-z_.]+ [!=]= '[^' ]*'", t) for t in terms)
    return plain and {"github.event_name == 'push'", "github.ref == 'refs/heads/main'"} <= set(terms)


def turned_off(key, value):
    """An input about a cache that leaves none."""
    return value.lower() == "true" if key == "no-cache" else value.lower() in ("", "false")


class Checks:
    def __init__(self, root):
        self.root, self.folder = root, os.path.join(root, ".github/workflows")
        self.found, self.steps_seen = [], 0
        self.actions = set()  # this repository's own, as they are read
        self.flows = {}
        for n in sorted(os.listdir(self.folder)):
            if n.endswith((".yml", ".yaml")):
                try:
                    self.flows[n] = read(os.path.join(self.folder, n))
                except Unread as e:
                    self.found.append(str(e))

    def run(self):
        strict = self.no_cache()
        for name, flow in self.flows.items():
            self.workflow(name, flow, strict.get(name))
        # Every action of this repository's, one no workflow uses yet too.
        for folder, _, files in sorted(os.walk(os.path.join(self.root, ".github/actions"))):
            for n in sorted({"action.yml", "action.yaml"} & set(files)):
                self.action(os.path.relpath(os.path.join(folder, n), self.root), None)
        return self.found

    def known(self, at, what, node):
        """Whether `node` is a map of the keys a `what` may have, saying why not."""
        if not isinstance(node, dict):
            self.found.append(f"{at}: a {what} that is not a map")
            return False
        for key in sorted(set(node) - set(KEYS[what].split())):
            self.found.append(f"{at}: {key}: is no key of a {what}")
        return True

    def holds(self, flow):
        """What a workflow has that a cache must not reach, if anything."""
        if said := secret_in(flow):
            return f"it names a secret: {said}"
        on = flow.get("on")
        if isinstance(on, dict) and isinstance(on.get("workflow_call"), dict) and "secrets" in on["workflow_call"]:
            return "it is called with secrets"
        jobs = flow.get("jobs")
        for name, job in jobs.items() if isinstance(jobs, dict) else []:
            if not isinstance(job, dict):
                continue
            for key in ("secrets", "environment"):
                if key in job:
                    return f"{name} has {key}:"
            asked = job.get("permissions")
            if asked is not None and not (isinstance(asked, dict) and set(map(str, asked.values())) <= {"read", "none"}):
                return f"{name} may write"
        return None

    def no_cache(self):
        """The workflows that may use no cache, and why: NO_CACHE, those that
        hold something, and every workflow they call, however far."""
        todo = [(name, "it is in NO_CACHE") for name in NO_CACHE]
        todo += [(name, why) for name, flow in self.flows.items() if (why := self.holds(flow))]
        seen = {}
        while todo:
            name, why = todo.pop(0)
            if name in seen:
                continue
            seen[name] = why
            if name not in self.flows:
                self.found.append(f"{name}: is not there to check (renamed? then rename it in ci-security.sh)")
                continue
            jobs = self.flows[name].get("jobs")
            for job in jobs.values() if isinstance(jobs, dict) else []:
                called = str(job.get("uses") or "") if isinstance(job, dict) else ""
                if called.startswith("./"):
                    todo.append((called.rsplit("/", 1)[1], f"{name} calls it"))
        return seen

    def workflow(self, name, flow, strict):
        bad = lambda why: self.found.append(f"{name}: {why}")
        self.known(name, "workflow", flow)
        on = flow.get("on")
        for event in [on] if isinstance(on, str) else on or []:
            if not isinstance(event, str) or not re.fullmatch(r"[a-z_]+", event):
                bad(f"is started by {event!r}, which is no event's name")
            elif event not in TRIGGERS:
                bad(f"is started by {event}, which is not in ci-security.sh's TRIGGERS: see there")
        if not on:
            bad("has no `on:`")
        if flow.get("permissions") != {"contents": "read"}:
            bad(f"its top `permissions:` must be `contents: read` alone, not {flow.get('permissions')}")
        self.defaults(name, flow)
        jobs = flow.get("jobs")
        if not jobs or not isinstance(jobs, dict):
            bad("has no jobs")
            jobs = {}
        # A secret in the workflow's own env: is given to every job.
        shared = secret_in({key: value for key, value in flow.items() if key != "jobs"})
        for job_name, job in jobs.items():
            at = f"{name}: {job_name}"
            bad = lambda why, at=at: self.found.append(f"{at}: {why}")
            if not self.known(at, "job", job):
                continue
            self.defaults(at, job)
            if "strategy" in job and self.known(at, "strategy", job["strategy"]):
                matrix = job["strategy"].get("matrix")
                for key in matrix if isinstance(matrix, dict) else []:
                    if key.lower() in ("include", "exclude") and key != key.lower():
                        bad(f"matrix: {key}: write it {key.lower()}")
            if isinstance(job.get("permissions"), str):
                bad(f"permissions: {job['permissions']}: name each one")
            if "uses" in job:
                self.pinned(at, job["uses"])
                self.inputs(at, job)
                if str(job["uses"]).startswith("./") and not re.fullmatch(rf"\./\.github/workflows/{PART}", job["uses"]):
                    bad(f"{job['uses']} is no workflow of .github/workflows")
                if not str(job["uses"]).startswith("./"):
                    if "secrets" in job and not isinstance(job["secrets"], dict):
                        bad(f"secrets: {job['secrets']}: name each one another repository's workflow is given")
                    for text in scalars(job):
                        if any(not one for _, one in secrets_named(text)):
                            bad(f"{text}: name each one another repository's workflow is given")
                continue
            if not re.fullmatch(r"[1-9][0-9]*", str(job.get("timeout-minutes"))):
                bad("has no timeout-minutes")
            self.environment(at, job, secret_in(job) or shared)
            self.steps(at, job.get("steps"), strict)
        self.texts(name, flow)

    def environment(self, at, job, secret):
        """A job's `environment:`, which one that has a secret must name. An
        expression passes as a name: only the run knows what it comes to."""
        named = job.get("environment")
        if isinstance(named, dict):
            self.known(at, "job's environment", named)
            named = named.get("name")
        # The reader has every scalar as a string: YAML's nulls name nothing.
        named = named.strip() if isinstance(named, str) else ""
        if secret and (not named or named == "~" or named.lower() == "null"):
            self.found.append(f"{at}: names a secret ({secret}) and no environment: keep it in one, and name that")

    def defaults(self, at, node):
        """A workflow's or a job's `defaults:`, whose shell every `run:` goes through."""
        if "defaults" not in node or not self.known(at, "defaults", node["defaults"]):
            return
        run = node["defaults"].get("run")
        if self.known(at, "defaults' run", run) and "${{" in str(run.get("shell") or ""):
            self.found.append(f"{at}: a ${{{{ }}}} inside `shell:` (name the shell)")

    def texts(self, name, node):
        """What no scalar of a workflow or an action may say, wherever it is."""
        for text in scalars(node):
            # GitHub reads an expression in any case, and a.b as a['b'].
            if re.search(r"\brepo\b['\"\]\s]*[.\[][\s'\"]*fork\b", text, re.I):
                self.found.append(f"{name}: tells a fork by head.repo.fork: {text}")
            elif "head.repo.full_name" in text.lower() and "pull_request.user.type" not in text.lower():
                self.found.append(f"{name}: tells a fork by head.repo.full_name with no check of user.type: {text}")
            # A layer cache or sccache's own, kept in GitHub's: no save-if there.
            if "type=gha" in text.lower() or "SCCACHE_GHA_ENABLED" in text.upper():
                self.found.append(f"{name}: keeps a cache in GitHub Actions': {text}")
            if any(one is None for _, one in secrets_named(text)):
                self.found.append(f"{name}: hands on every secret at once: {text}")

    def pinned(self, at, uses):
        if re.fullmatch(rf"\.(/{PART})+", str(uses)):
            return
        if not re.fullmatch(rf"{PART}(/{PART})+@[0-9a-f]{{40}}", str(uses)):
            self.found.append(f"{at}: {uses} is not pinned to a full commit SHA")

    def inputs(self, at, node):
        """What a step or a job gives, in its `with:`, to what it uses: each
        input by its name in small letters, as GitHub reads one in any case."""
        bad = lambda why: self.found.append(f"{at}: {why}")
        inputs = node.get("with") or {}
        given = {k.lower(): str(v or "") for k, v in inputs.items()} if isinstance(inputs, dict) else {}
        if len(given) != len(inputs):
            bad("with: is not a map, or says an input twice")
        for key in inputs if isinstance(inputs, dict) else []:
            if not re.fullmatch(r"[A-Za-z0-9_-]+", key):
                bad(f"with: {key!r} is no input's name")
        for key, value in given.items():
            if re.fullmatch(SCRIPT, key) and "${{" in value:
                bad(f"a ${{{{ }}}} inside `with: {key}:` (hand it over in env)")
        return given

    def steps(self, job, steps, strict):
        if not steps or not isinstance(steps, list):
            self.found.append(f"{job}: has no steps")
            return
        for n, step in enumerate(steps, 1):
            self.steps_seen += 1
            at = f"{job}, step {n}"
            if not self.known(at, "step", step):
                continue
            at = f"{at} ({step.get('name') or step.get('uses') or 'unnamed'})"
            bad = lambda why: self.found.append(f"{at}: {why}")
            if "${{" in str(step.get("run") or ""):
                bad("a ${{ }} inside `run:` (hand it over in env)")
            if "${{" in str(step.get("shell") or ""):
                bad("a ${{ }} inside `shell:` (name the shell)")
            uses = step.get("uses")
            if uses is None:
                continue
            self.pinned(at, uses)
            # GitHub reads an owner and a repository in any case.
            action = uses.split("@")[0].lower()
            given = self.inputs(at, step)
            if uses.startswith("./"):
                self.local(at, uses, strict)
                continue
            says = lambda key, want: given.get(key, "").lower() == want
            if action == "actions/checkout" and not says("persist-credentials", "false"):
                bad("a checkout without persist-credentials: false")

            # Caches: those on unless turned off, wherever the workflow is.
            if action not in ACTIONS:
                bad(f"{action} is not in ci-security.sh's ACTIONS: see there")
                continue
            for key, want in ACTIONS[action].items():
                if not says(key, want):
                    bad(f"caches by itself: set {key}: {want}")
            # And those asked for: never in a workflow that may use none
            # (`strict` says why), else written by a push to main alone.
            if action == "swatinem/rust-cache":
                if strict:
                    bad(f"a cache in a workflow that may use none ({strict})")
                elif given.get("save-if") != MAIN_PUSH:
                    bad(f"save-if must be {MAIN_PUSH}")
                continue
            # Any input about a cache, known here or not, so that one an action
            # adds is off too.
            for key, value in given.items():
                if "cache" not in key or turned_off(key, value):
                    continue
                if strict:
                    bad(f"{key}: in a workflow that may use none ({strict})")
                elif action != "actions/setup-node" or key != "cache-dependency-path" and not (key == "cache" and main_push_or_empty(value)):
                    bad(f"{key}: must be off, or setup-node's cache: for a push to refs/heads/main alone")

    def local(self, at, uses, strict):
        """An action of this repository's that a step uses, wherever it is."""
        for n in ("action.yml", "action.yaml"):
            if os.path.exists(os.path.join(self.root, uses, n)):
                self.action(os.path.normpath(os.path.join(uses, n)), strict)
                return
        self.found.append(f"{at}: no action in {uses}")

    def action(self, path, strict):
        """One of them, read once for the workflows that may cache and once for
        those that may not: its steps keep the rules too."""
        if (path, bool(strict)) in self.actions:
            return
        self.actions.add((path, bool(strict)))
        try:
            action = read(os.path.join(self.root, path))
        except Unread as e:
            self.found.append(f"{path}: {e}")
            return
        self.texts(path, action)
        if not self.known(path, "action", action) or not self.known(path, "runs", action.get("runs")):
            return
        runs = action["runs"]
        if runs.get("using") == "composite" or "steps" in runs:
            self.steps(path, runs.get("steps"), strict)
        image = str(runs.get("image") or "")
        if image.lower().startswith("docker:") and not re.search(r"@sha256:[0-9a-f]{64}$", image):
            self.found.append(f"{path}: {image} is not pinned to a digest")


if __name__ == "__main__":
    checks = Checks(sys.argv[1])
    found = checks.run()
    for f in found:
        print(f"FAIL {f}", file=sys.stderr)
    if not found:
        print(f"ok   {len(checks.flows)} workflows, {len({p for p, _ in checks.actions})} actions of this repository's, {checks.steps_seen} steps keep every rule")
    sys.exit(1 if found else 0)
PY

cat >"$tmp/broken.py" <<'PY'
# Each rule, broken alone in a small repository, is refused, and by its own
# words; the repository unbroken passes.
import os, sys, tempfile
import rules

SHA = "0123456789abcdef0123456789abcdef01234567"
MAIN = "github.event_name == 'push' && github.ref == 'refs/heads/main'"
HEAD = """name: x
on:
  pull_request:
  push:
    branches: [main]

permissions:
  contents: read

"""
CI = HEAD + f"""jobs:
  one:
    if: ${{{{ github.event_name != 'pull_request' || (github.event.pull_request.head.repo.full_name == github.repository && github.event.pull_request.user.type != 'Bot') }}}}
    runs-on: ubuntu-24.04
    timeout-minutes: 5
    strategy:
      matrix:
        include:
          - {{ arch: x86_64, runner: "a: b" }}
    steps:
      - uses: actions/checkout@{SHA} # v7
        with:
          persist-credentials: false
      # A comment may say ${{{{ this }}}}, pull_request_target and head.repo.fork.
      - uses: Swatinem/rust-cache@{SHA}
        with:
          workspaces: |
            pill -> target
          save-if: ${{{{ {MAIN} }}}}
      - uses: actions/setup-node@{SHA}
        with:
          package-manager-cache: false
          cache-dependency-path: package-lock.json
          cache: ${{{{ !github.event.repository.private && {MAIN} && 'npm' || '' }}}}
      - uses: oven-sh/setup-bun@{SHA}
        with:
          no-cache: true
      - uses: ./.github/actions/own
      - name: Say it
        env:
          WHO: ${{{{ github.actor }}}}
        run: |
          set -euo pipefail

          echo "$WHO" # said
"""
PLAIN = HEAD + f"""jobs:
  one:
    runs-on: ubuntu-24.04
    timeout-minutes: 5
    steps:
      - uses: actions/setup-node@{SHA}
        with:
          package-manager-cache: false
      - run: echo plain
"""
RELEASE = PLAIN + """  called:
    uses: ./.github/workflows/called.yml
"""
OWN = """name: own
runs:
  using: composite
  steps:
    - run: echo own
      shell: bash
"""
FILES = {".github/workflows/ci.yml": CI, ".github/workflows/called.yml": PLAIN, ".github/actions/own/action.yml": OWN}
FILES |= {f".github/workflows/{n}": PLAIN for n in rules.NO_CACHE}
FILES[".github/workflows/release.yml"] = RELEASE


def found(files):
    with tempfile.TemporaryDirectory(dir=sys.argv[1]) as root:
        for path, text in files.items():
            os.makedirs(os.path.dirname(os.path.join(root, path)), exist_ok=True)
            with open(os.path.join(root, path), "w", encoding="utf-8", newline="") as f:
                f.write(text)
        return rules.Checks(root).run()


failed = passed = 0


def refused(name, said, old, new, path="ci.yml"):
    global failed, passed
    path = path if "/" in path else f".github/workflows/{path}"
    text = FILES.get(path, "")
    assert text.count(old) >= 1 or not old, f"{name}: '{old}' is not in {path}"
    got = found({**FILES, path: text.replace(old, new, 1) if old else text + new})
    if any(said in g for g in got):
        passed += 1
        print(f"ok   refused: {name}")
    else:
        failed += 1
        print(f"FAIL not refused: {name} (wanted '{said}', got {got})", file=sys.stderr)


got = found(FILES)
assert not got, f"the unbroken repository is refused: {got}"
step = lambda uses, *given: f"      - uses: {uses}\n" + ("        with:\n" + "".join(f"          {g}\n" for g in given) if given else "")

# 1. Triggers, in each of the three ways to write them.
on = "on:\n  pull_request:\n  push:\n    branches: [main]\n"
refused("pull_request_target", "is started by pull_request_target", "  pull_request:\n", "  pull_request_target:\n")
refused("workflow_run", "is started by workflow_run", "  pull_request:\n", "  workflow_run:\n    workflows: [ci]\n")
refused("issue_comment", "is started by issue_comment", "  pull_request:\n", "  issue_comment:\n    types: [created]\n")
for event in ("issues", "discussion", "discussion_comment", "fork", "watch", "gollum", "pull_request_review", "pull_request_review_comment", "repository_dispatch", "status"):
    refused(event, f"is started by {event}, which is not in", "  pull_request:\n", f"  {event}:\n")
refused("one trigger more in a list", "is started by watch, which is not in", on, "on: [push, pull_request, watch]\n")
got = found({**FILES, ".github/workflows/ci.yml": CI.replace(on, "on: [" + ", ".join(rules.TRIGGERS) + "]\n")})
assert not got, f"every event of TRIGGERS at once is refused: {got}"
refused("a list of triggers with issue_comment", "is started by issue_comment", on, "on: [push, issue_comment]\n")
refused("a list of triggers", "is started by pull_request_target", on, "on: [push, pull_request_target]\n")
refused("a single trigger", "is started by workflow_run", on, "on: workflow_run\n")
for block in ("|", "|-", ">-", ">+"):
    refused(f"a trigger in a {block} block, blank lines after", "is started by pull_request_target", on, f"on: {block}\n  pull_request_target\n\n\n")
    refused(f"permissions in a {block} block, blank lines after", "its top `permissions:`", "permissions:\n  contents: read\n", f"permissions: {block}\n  write-all\n\n\n")
refused("a trigger in capitals", "no event's name", "  pull_request:\n", "  Pull_Request_Target:\n")
refused("a trigger with a space", "no event's name", on, 'on: ["pull_request_target "]\n')
refused("a quoted trigger", "is started by pull_request_target", "  pull_request:\n", '  "pull_request_target":\n')
# 2. The top permissions.
top = "permissions:\n  contents: read\n"
refused("no top permissions", "its top `permissions:`", top, "")
for given in ("permissions: write-all\n", "permissions: read-all\n", "permissions: {}\n", "permissions:\n  contents: write\n", top + "  id-token: write\n"):
    refused(" ".join(given.split()), "its top `permissions:`", top, given)
refused("a job's write-all", "name each one", "    timeout-minutes: 5\n", "    timeout-minutes: 5\n    permissions: write-all\n")
# Keys in another case, or unknown: nothing under them would be checked.
for name, old, new in (
    ("On", "on:\n  pull_request:", "On:\n  pull_request_target:"),
    ("Permissions beside permissions", top, top + "Permissions: write-all\n"),
    ("Jobs", "jobs:\n", "Jobs:\n"),
    ("Strategy", "    strategy:\n", "    Strategy:\n"),
    ("Matrix", "      matrix:\n", "      Matrix:\n"),
    ("Steps", "    steps:\n", "    Steps:\n"),
    ("Uses", "      - uses: oven-sh", "      - Uses: oven-sh"),
    ("Run", "        run: |\n", "        Run: |\n"),
    ("With", "        with:\n", "        With:\n"),
):
    refused(f"a key's case: {name}", "is no key of a", old, new)
refused("a key's case: Include", "write it include", "        include:\n", "        Include:\n")
refused("a key's case: Steps, in an action of this repository's", "is no key of a", "  steps:\n", "  Steps:\n", ".github/actions/own/action.yml")
refused("an input twice, in two cases", "says an input twice", "          no-cache: true\n", "          no-cache: true\n          No-Cache: false\n")
# 3. Pins.
for ref in ("@v4", "@main", "", f"@{SHA[:39]}", f"@{SHA.upper()}", f"@{SHA}0"):
    refused(f"an action at '{ref}'", "is not pinned", f"setup-node@{SHA}", f"setup-node{ref}")
refused("a container's tag", "is not pinned", "", step("docker://alpine:3"))
for name in ("actions/setup-node/.", "actions/setup-node/..", "actions/./setup-node", "actions//setup-node", "actions/setup-node/", "../setup-node", "setup-node"):
    refused(f"an action spelled {name}", "is not pinned", "actions/setup-node", name)
for name in ("./.github/actions/../actions/own", "./.github//actions/own", "./"):
    refused(f"an action of this repository's spelled {name}", "is not pinned", "./.github/actions/own", name)
refused("a workflow of this repository's spelled with ..", "is not pinned", "./.github/workflows/called.yml", "./.github/workflows/../workflows/called.yml", "release.yml")
refused("another repository's workflow at a tag", "is not pinned", "./.github/workflows/called.yml", "o/r/.github/workflows/x.yml@v1", "release.yml")
# 4. Checkouts.
keep = "        with:\n          persist-credentials: false\n"
refused("a checkout that says nothing", "persist-credentials: false", keep, "")
refused("a checkout that keeps them", "persist-credentials: false", "persist-credentials: false", "persist-credentials: true")
refused("a checkout spelled another way", "is not pinned", f"actions/checkout@{SHA} # v7\n{keep}", f"actions/checkout/.@{SHA}\n")
refused("a checkout in capitals", "persist-credentials: false", f"actions/checkout@{SHA} # v7\n{keep}", f"Actions/Checkout@{SHA}\n")
# 5. Timeouts.
refused("no timeout", "has no timeout-minutes", "    timeout-minutes: 5\n", "")
refused("a timeout on a step alone", "has no timeout-minutes", "    timeout-minutes: 5\n    steps:\n", "    steps:\n", "mirror.yml")
# 6. Expressions in scripts.
for new in ('echo "${{ github.actor }}"', "# ${{ github.actor }}", "echo ${{\n            github.actor }}"):
    refused(f"in a script: {' '.join(new.split())}", "inside `run:`", 'echo "$WHO" # said', new)
refused("in a one-line script", "inside `run:`", "run: echo plain", 'run: "echo ${{ github.actor }}"', "called.yml")
refused("in a folded script", "inside `run:`", "run: echo plain", "run: >-\n          echo\n          ${{ github.actor }}", "called.yml")
refused("hidden by an escape", "inside `run:`", "run: echo plain", 'run: "echo \\u0024{{ github.actor }}"', "called.yml")
refused("in an action of this repository's", "inside `run:`", "echo own", "echo ${{ inputs.x }}", ".github/actions/own/action.yml")
script = lambda key, value: step(f"actions/github-script@{SHA}", f"{key}: {value}")
for key, value in (
    ("script", 'console.log("${{ github.event.issue.title }}")'),
    ("Script", '"${{ github.actor }}"'),
    ("script", "|\n            const a = 1\n            console.log('${{ github.actor }}')"),
    ("inlineScript", "echo ${{ github.actor }}"),
    ("pre-command", "echo ${{ github.actor }}"),
    ("args", "${{ github.actor }}"),
):
    refused(f"in an action's {key}: {' '.join(value.split())}", f"inside `with: {key.lower()}:`", "", script(key, value))
own = "      - uses: ./.github/actions/own\n"
for key in ("script", "Run", "pre-command"):
    refused(f"in the {key} an action of this repository's is given", f"inside `with: {key.lower()}:`", own, own + f"        with:\n          {key}: echo ${{{{ github.head_ref }}}}\n")
refused("an input of an action of this repository's, twice in two cases", "says an input twice", own, own + "        with:\n          x: 1\n          X: 2\n")
got = found({**FILES, ".github/workflows/ci.yml": CI.replace(own, own + "        with:\n          script: echo plain\n          ref: ${{ github.sha }}\n")})
assert not got, f"an action of this repository's given a plain script, and an expression elsewhere, is refused: {got}"
refused("in a script an action of this repository's hands on", "inside `with: script:`", "", script("script", "${{ inputs.x }}").replace("      ", "    ", 1).replace("\n  ", "\n"), ".github/actions/own/action.yml")
calls = "    uses: ./.github/workflows/called.yml\n"
theirs = f"o/r/.github/workflows/x.yml@{SHA}"
for whose, use in (("this", calls), ("another", f"    uses: {theirs}\n")):
    for key in ("script", "Run", "pre-command"):
        refused(f"in the {key} a workflow of {whose} repository's is given", f"inside `with: {key.lower()}:`", calls, use + f"    with:\n      {key}: ${{{{ github.head_ref }}}}\n", "release.yml")
    refused(f"an input of a workflow of {whose} repository's, twice in two cases", "says an input twice", calls, use + "    with:\n      x: 1\n      X: 2\n", "release.yml")
    got = found({**FILES, ".github/workflows/release.yml": RELEASE.replace(calls, use + "    with:\n      script: echo plain\n      ref: ${{ github.sha }}\n")})
    assert not got, f"a workflow of {whose} repository's given a plain script, and an expression elsewhere, is refused: {got}"
shell = "defaults:\n  run:\n    shell: ${{ github.event.inputs.shell }}\n"
refused("in a workflow's default shell", "inside `shell:`", "jobs:\n", shell + "jobs:\n")
refused("in a job's default shell", "inside `shell:`", "    timeout-minutes: 5\n", "    timeout-minutes: 5\n" + "".join(f"    {l}\n" for l in shell.splitlines()))
refused("in a default shell on one line", "inside `shell:`", "jobs:\n", 'defaults: { run: { shell: "bash -c ${{ github.actor }} {0}" } }\njobs:\n')
refused("in a step's shell", "inside `shell:`", "        run: |\n", "        shell: ${{ github.actor }}\n        run: |\n")
refused("in a step's shell of an action of this repository's", "inside `shell:`", "shell: bash", "shell: ${{ inputs.shell }}", ".github/actions/own/action.yml")
refused("a key's case: defaults' Run", "is no key of a defaults", "jobs:\n", shell.replace("run:", "Run:") + "jobs:\n")
refused("a key's case: defaults' Shell", "is no key of a defaults' run", "jobs:\n", shell.replace("shell:", "Shell:") + "jobs:\n")
for name, old, new in (
    ("a default shell by its name", "jobs:\n", "defaults:\n  run:\n    shell: bash\n    working-directory: ${{ github.workspace }}\njobs:\n"),
    ("an input named description or run-id with an expression", "      - uses: ./.github/actions/own\n",
        step(f"actions/download-artifact@{SHA}", "description: ${{ github.sha }}", "run-id: ${{ github.run_id }}")),
):
    got = found({**FILES, ".github/workflows/ci.yml": CI.replace(old, new, 1)})
    assert old in CI and not got, f"{name} is refused: {got}"
# 7. No cache at all, nor in what they call.
for path in (*rules.NO_CACHE, "called.yml"):
    given = f"save-if: ${{{{ {MAIN} }}}}"
    new = step(f"Swatinem/rust-cache@{SHA}", given)
    refused(f"{path}: rust-cache", "may use none", "      - run: echo plain\n", new, path)
for name, said, new in (
    *((name, "is not in ci-security.sh's ACTIONS", step(f"{name}@{SHA}")) for name in (
        "actions/cache", "actions/cache/save", "actions/cache/restore", "jdx/mise-action", "actions-rust-lang/setup-rust-toolchain",
        "golangci/golangci-lint-action", "buildjet/cache", "actions/checkout/sub")),
    ("setup-node's own", "set package-manager-cache", step(f"actions/setup-node@{SHA}")),
    ("an input it does not know", "may use none", step(f"actions/upload-artifact@{SHA}", "bundler-cache: true")),
    ("another", "may use none", step(f"actions/upload-artifact@{SHA}", "cache-to: registry")),
    ("no-cache said false", "may use none", step(f"actions/upload-artifact@{SHA}", "no-cache: false")),
    ("setup-node's cache", "may use none", step(f"actions/setup-node@{SHA}", "cache: npm")),
    ("setup-node's cache on main", "may use none", step(f"actions/setup-node@{SHA}", f"cache: ${{{{ {MAIN} && 'npm' || '' }}}}")),
    ("setup-bun", "set no-cache", step(f"oven-sh/setup-bun@{SHA}")),
    ("setup-qemu-action", "set cache-image", step(f"docker/setup-qemu-action@{SHA}")),
    ("setup-buildx-action", "set cache-binary", step(f"docker/setup-buildx-action@{SHA}")),
    ("setup-buildx-action with its cache", "set cache-binary", step(f"docker/setup-buildx-action@{SHA}", "cache-binary: true")),
    ("setup-uv", "set enable-cache", step(f"astral-sh/setup-uv@{SHA}")),
    ("setup-go", "set cache", step(f"actions/setup-go@{SHA}")),
    ("setup-go with an empty cache:", "set cache", step(f"actions/setup-go@{SHA}", 'cache: ""')),
    ("a layer cache", "keeps a cache", step(f"docker/build-push-action@{SHA}", "cache-to: type=gha,mode=max")),
    ("sccache's", "keeps a cache", '      - run: sccache\n        env:\n          SCCACHE_GHA_ENABLED: "true"\n'),
):
    refused(f"release.yml: {name}", said, "      - run: echo plain\n", new, "release.yml")
gone = {k: v for k, v in FILES.items() if not k.endswith("/mirror.yml")}
assert any("mirror.yml: is not there" in g for g in found(gone)), "a missing workflow of the list passes"
# A workflow that holds something, whatever its name, may not cache (ci.yml's
# rust-cache is refused once it does); GITHUB_TOKEN by its own name is none.
who = "          WHO: ${{ github.actor }}\n"
runs = "    runs-on: ubuntu-24.04\n"
for name, old, new in (
    ("a secret", who, "          WHO: ${{ secrets.DEPLOY_KEY }}\n"),
    ("a secret in capitals", who, "          WHO: ${{ SECRETS.DEPLOY_KEY }}\n"),
    ("a secret by index", who, "          WHO: ${{ secrets['DEPLOY_KEY'] }}\n"),
    ("a secret by an expression", who, "          WHO: ${{ secrets[matrix.key] }}\n"),
    ("every secret", who, "          WHO: ${{ toJSON(secrets) }}\n"),
    ("a secret after GITHUB_TOKEN", who, "          WHO: ${{ secrets.GITHUB_TOKEN || secrets.PAT }}\n"),
    ("a secret after a '}}'", who, "          WHO: ${{ github.actor != '}}' && secrets.PAT }}\n"),
    ("a secret named like GITHUB_TOKEN", who, "          WHO: ${{ secrets.GITHUB_TOKEN_2 }}\n"),
    ("an environment", runs, runs + "    environment: releases\n"),
    ("a write permission", runs, runs + "    permissions:\n      contents: read\n      id-token: write\n"),
    ("secrets passed on", "jobs:\n", "jobs:\n  other:\n    uses: ./.github/workflows/called.yml\n    secrets: inherit\n"),
    ("secrets taken from its caller", "  pull_request:\n", "  pull_request:\n  workflow_call:\n    secrets:\n      KEY:\n        required: true\n"),
):
    refused(f"a cache beside {name}", "a cache in a workflow that may use none", old, new)
for name, old, new in (
    ("secrets.GITHUB_TOKEN", who, "          WHO: ${{ secrets.GITHUB_TOKEN }}\n"),
    ("a job that may only read", runs, runs + "    permissions:\n      contents: read\n      packages: none\n"),
):
    got = found({**FILES, ".github/workflows/ci.yml": CI.replace(old, new, 1)})
    assert old in CI and not got, f"a cache beside {name} is refused: {got}"
# 8. Elsewhere, a push to main alone.
save = f"          save-if: ${{{{ {MAIN} }}}}\n"
refused("rust-cache with no save-if", "save-if must be", save, "")
for new in ("true", "${{ github.ref == 'refs/heads/main' }}", "${{ github.event_name == 'push' }}", f"${{{{ {MAIN} || true }}}}", f"${{{{ {MAIN.replace('&&', '||')} }}}}", f"${{{{ {MAIN} }}}}x", f"${{{{ !({MAIN}) }}}}", f"${{{{ !(github.actor == 'x' && {MAIN} && github.actor == 'x') }}}}",
            f"${{{{ {MAIN} && 'true' || '' }}}}", f"${{{{ inputs.save && {MAIN} }}}}", f"${{{{ {MAIN} && inputs.save }}}}", '""', f'" ${{{{ {MAIN} }}}}"'):
    refused(f"save-if: {new}", "save-if must be", save, f"          save-if: {new}\n")
cache = f"cache: ${{{{ !github.event.repository.private && {MAIN} && 'npm' || '' }}}}"
for new in ("npm", "${{ !github.event.repository.private && 'npm' || '' }}", f"${{{{ {MAIN} && '' || 'npm' }}}}", f"${{{{ {MAIN} }}}}", f"${{{{ !(github.actor == 'x' && {MAIN} && github.actor == 'x') && 'npm' || '' }}}}"):
    refused(f"setup-node cache: {new}", "cache: must be off", cache, f"cache: {new}")
refused("setup-bun with its cache", "set no-cache", "no-cache: true", "no-cache: false")
refused("setup-node's form of cache: on another action", "cache: must be off", "", step(f"actions/upload-artifact@{SHA}", cache))
refused("actions/cache in ci.yml", "is not in ci-security.sh's ACTIONS", "", step(f"actions/cache@{SHA}"))
refused("an action ci.yml does not know", "is not in ci-security.sh's ACTIONS", "", step(f"jdx/mise-action@{SHA}"))
refused("setup-node with its own cache", "set package-manager-cache", "package-manager-cache: false", "package-manager-cache: true")
refused("an input ci.yml does not know", "bundler-cache: must be off", "", step(f"actions/upload-artifact@{SHA}", "bundler-cache: true"))
# An input's name, quoted so that YAML has another than it looks: in a block
# map, and in a flow one.
for key in ("persist-credentials", "save-if", "package-manager-cache", "no-cache"):
    line = next(l for l in CI.split("\n") if l.strip().startswith(key + ":"))
    said = line.split(": ", 1)[1]
    for odd in (f"\"'{key}'\"", f"'\"{key}\"'", f'"{key} "'):
        refused(f"with: {odd}", "is no input's name", line + "\n", f"          {odd}: {said}\n")
given = "        with:\n          persist-credentials: false\n"
for odd in ("\"'persist-credentials'\"", "'\"persist-credentials\"'"):
    refused(f"with: {{ {odd} }}", "is no input's name", given, f"        with: {{ {odd}: false }}\n")
# U+212A, the Kelvin sign, is a k once lowered.
kelvin = '"pac\u212aage-manager-cache"'
refused("with: a Kelvin sign for a k", "is no input's name", "          package-manager-cache: false\n", f"          {kelvin}: false\n")
refused("with: a Kelvin sign in a flow map", "is no input's name", "        with:\n          package-manager-cache: false\n", f"        with: {{ {kelvin}: false }}\n", "called.yml")
refused("with: a Kelvin sign, escaped", "is no input's name", "        with:\n          package-manager-cache: false\n", '        with: { "pac\\u212aage-manager-cache": false }\n', "called.yml")
refused("permissions: a quoted name in quotes", "its top `permissions:`", top, "permissions:\n  \"'contents'\": read\n")
# 9. Forks.
refused("head.repo.fork", "tells a fork by head.repo.fork", "github.event.pull_request.head.repo.full_name == github.repository", "!github.event.pull_request.head.repo.fork")
refused("head.repo['fork']", "tells a fork by head.repo.fork", "github.event.pull_request.head.repo.full_name == github.repository", "!github.event.pull_request.head.repo['fork']")
refused("head.repo.fork in capitals", "tells a fork by head.repo.fork", "github.event.pull_request.head.repo.full_name == github.repository", "!github.event.pull_request.head['Repo'].Fork")
refused("a bot let through", "no check of user.type", " && github.event.pull_request.user.type != 'Bot'", "")
# 10. Secrets handed to another repository's workflow, and all of them to anything.
for said in ("inherit", '"inherit"', "Inherit", ""):
    refused(f"secrets: {said} to another repository's workflow", "name each one another repository's workflow is given",
        "    uses: ./.github/workflows/called.yml\n", f"    uses: {theirs}\n    secrets: {said}\n", "release.yml")
for said in ("toJSON(secrets)", "toJson( Secrets )", "TOJSON(SECRETS)", "format('{0}', toJSON(secrets))", "join(secrets.*, ',')", "secrets[matrix.key]", "secrets", "secrets.KEY || toJSON(secrets)"):
    refused(f"${{{{ {said} }}}} to another repository's workflow", "name each one another repository's workflow is given",
        "    uses: ./.github/workflows/called.yml\n", f"    uses: {theirs}\n    secrets:\n      ALL: ${{{{ {said} }}}}\n", "release.yml")
refused("toJSON(secrets) in a map on one line", "name each one another repository's workflow is given",
    "    uses: ./.github/workflows/called.yml\n", f"    uses: {theirs}\n    secrets: {{ ALL: \"${{{{toJSON(secrets)}}}}\" }}\n", "release.yml")
refused("toJSON(secrets) over two lines", "name each one another repository's workflow is given",
    "    uses: ./.github/workflows/called.yml\n", f"    uses: {theirs}\n    secrets:\n      ALL: >-\n        ${{{{ toJSON(\n        secrets) }}}}\n", "release.yml")
for said in ("${{ toJSON(secrets) }}", "${{ secrets[matrix.key] }}", "${{ github.sha }} and ${{ secrets }}", "${{ '}}' }}${{ secrets }}", "${{ secrets"):
    refused(f"{said} in what another repository's workflow is given in with:", "name each one another repository's workflow is given", calls, f"    uses: {theirs}\n    with:\n      x: \"{said}\"\n", "release.yml")
# The word alone reads none: outside an expression, in a string, or as another's name.
words = ("${{ github.sha }} scan for secrets", "secrets ${{ github.sha }}", "${{ inputs.secrets }}", "${{ inputs . secrets }}", "${{ inputs['secrets'] }}", "${{ inputs.scan-secrets }}",
         "${{ inputs.secrets-scan }}", "${{ github.ref == 'it''s secrets' }}", "${{ '}} secrets' }} secrets", "${{ format('{{0}} secrets', github.sha) }}")
for said in words:
    got = found({**FILES, ".github/workflows/release.yml": RELEASE.replace(calls, f"    uses: {theirs}\n    with:\n      title: \"{said}\"\n")})
    assert not got, f"another repository's workflow given {said} is refused: {got}"
for name, new in (
    ("a secret by index to another repository's", f"    uses: {theirs}\n    secrets:\n      KEY: ${{{{ secrets['KEY'] }}}}\n      TOKEN: ${{{{ secrets.GITHUB_TOKEN }}}}\n"),
    ("secrets: inherit to a workflow of this repository's", "    uses: ./.github/workflows/called.yml\n    secrets: inherit\n"),
    ("a named secret to another repository's", f"    uses: {theirs}\n    secrets:\n      KEY: ${{{{ secrets.KEY }}}}\n"),
):
    got = found({**FILES, ".github/workflows/release.yml": RELEASE.replace("    uses: ./.github/workflows/called.yml\n", new)})
    assert new in RELEASE.replace("    uses: ./.github/workflows/called.yml\n", new) and not got, f"{name} is refused: {got}"
# 11. A job's secret is an environment's. called.yml, which keeps no cache, so
# that nothing but this rule is broken.
said = "and no environment: keep it in one"
echo = "      - run: echo plain\n"
limit = "    timeout-minutes: 5\n"
key = "        env:\n          KEY: ${{ secrets.DEPLOY_KEY }}\n"


def job_with(environment, given=key, top=""):
    return PLAIN.replace("jobs:\n", top + "jobs:\n").replace(limit, limit + environment).replace(echo, echo + given)


def called(text):
    return found({**FILES, ".github/workflows/called.yml": text})


def lone(name, want, text):
    """Refused by `want`, and by nothing else."""
    global failed, passed
    got = called(text)
    if len(got) == 1 and want in got[0]:
        passed += 1
        print(f"ok   refused: {name}")
    else:
        failed += 1
        print(f"FAIL not refused, or not by that alone: {name} (wanted '{want}', got {got})", file=sys.stderr)


for expression in ("secrets.DEPLOY_KEY", "SECRETS.deploy_key", "secrets['DEPLOY_KEY']", "secrets[matrix.key]", "inputs.secrets || secrets.PAT", "'secrets' || secrets.PAT", "secrets.GITHUB_TOKEN || secrets.PAT", "secrets.GITHUB_TOKEN_2"):
    given = f"        env:\n          KEY: ${{{{ {expression} }}}}\n"
    lone(f"{expression} with no environment", said, job_with("", given))
    got = called(job_with("    environment: releases\n", given))
    assert not got, f"{expression} in an environment is refused: {got}"
for word in words:
    got = called(job_with("", f'        env:\n          SAID: "{word}"\n'))
    assert not got, f"{word} with no environment is refused: {got}"
# All of them at once, though the job names an environment (rule 10).
releases = "    environment: releases\n"
every = "hands on every secret at once"
for expression in ("toJSON(secrets)", "toJson( Secrets )", "secrets", "secrets.*", "join(secrets.*, ',')", "secrets[*]", "secrets [ * ]", "secrets.KEY || toJSON(secrets)", "secrets[toJSON(secrets)]", "inputs.secrets || toJSON(secrets)"):
    lone(f"{expression} in a step's env", every, job_with(releases, f"        env:\n          ALL: ${{{{ {expression} }}}}\n"))
all_of_them = "${{ toJSON(secrets) }}"
for where, text in (
    ("a step's with", job_with(releases, step(f"actions/upload-artifact@{SHA}", f"name: {all_of_them}"))),
    ("a step's with, for an action of this repository's", job_with(releases, step("./.github/actions/own", f"x: {all_of_them}"))),
    ("a job's env", job_with(releases + f"    env:\n      ALL: {all_of_them}\n", "")),
    ("the workflow's env", job_with(releases, "", f"env:\n  ALL: {all_of_them}\n")),
):
    lone(f"every secret in {where}", every, text)
for given in ("secrets", "with"):
    refused(f"every secret in {given}: to a workflow of this repository's", every, calls, calls + f"    {given}:\n      ALL: {all_of_them}\n", "release.yml")
for environment in ("environment:", 'environment: ""', "environment: ''", 'environment: "  "', 'environment: "\\u00a0"', "environment: |\n\n", "environment: []", "environment: [releases]", "environment: {}",
                    'environment: { name: "" }', 'environment: { name: " " }', "environment:\n      name:", "environment: { name: [releases] }", "environment:\n      url: https://example.com",
                    "environment: null", "environment: ~", "environment: Null", "environment: NULL", "environment: null # none",
                    "environment: { name: null }", "environment: { name: ~ }", "environment:\n      name: null", "environment:\n      name: ~"):
    lone(f"a secret with {' '.join(environment.split())}", said, job_with(f"    {environment}\n"))
for environment in ("Environment: releases", "ENVIRONMENT: releases"):
    refused(f"a secret with {environment}", said, limit, limit + f"    {environment}\n    env:\n      KEY: ${{{{ secrets.DEPLOY_KEY }}}}\n", "called.yml")
    refused(f"a key's case: {environment}", "is no key of a job", limit, limit + f"    {environment}\n", "called.yml")
refused("a secret with environment: { Name: releases }", said, limit, limit + "    environment: { Name: releases }\n    env:\n      KEY: ${{ secrets.DEPLOY_KEY }}\n", "called.yml")
lone("a key's case: Name, in an environment", "Name: is no key of a job's environment", job_with("    environment: { name: releases, Name: other }\n"))
lone("a key's case: Name, in an environment with no secret", "Name: is no key of a job's environment", job_with("    environment: { Name: releases }\n", ""))
# Wherever in the job it is, or above it.
for where, text in (
    ("a job's env", job_with("    env:\n      KEY: ${{ secrets.DEPLOY_KEY }}\n", "")),
    ("an action's with", job_with("", step(f"actions/upload-artifact@{SHA}", "name: ${{ secrets.DEPLOY_KEY }}"))),
    ("a container's credentials", job_with("    container:\n      image: x\n      credentials:\n        password: ${{ secrets.DEPLOY_KEY }}\n", "")),
    ("the workflow's env", job_with("", "", "env:\n  KEY: ${{ secrets.DEPLOY_KEY }}\n")),
):
    lone(f"a secret in {where} with no environment", said, text)
two = "  two:\n" + PLAIN.split("  one:\n", 1)[1]
lone("a secret in one job, the environment in another", "called.yml: two: names a secret", job_with("    environment: releases\n", "") + two.replace(echo, echo + key))
for name, text in (
    ("secrets.GITHUB_TOKEN with no environment", job_with("", key.replace("DEPLOY_KEY", "GITHUB_TOKEN"))),
    ("secrets['github_token'] with no environment", job_with("", key.replace(".DEPLOY_KEY", "['github_token']"))),
    ("a secret in environment: { name: releases }", job_with("    environment: { name: releases }\n")),
    ("a secret in environment: { name: releases, deployment: false }", job_with("    environment: { name: releases, deployment: false }\n")),
    ("a secret in an environment whose name starts as a null does", job_with("    environment: nullable\n")),
    ("a secret in an environment with an address", job_with("    environment:\n      name: releases\n      url: https://example.com\n")),
    ("a secret in an environment by an expression", job_with("    environment: ${{ matrix.key == 'macos' && 'releases' || '' }}\n")),
    ("the workflow's secret in an environment", job_with("    environment: releases\n", "", "env:\n  KEY: ${{ secrets.DEPLOY_KEY }}\n")),
    ("an environment with no secret", job_with("    environment: releases\n", "")),
    ("no secret and no environment", PLAIN),
):
    got = called(text)
    assert not got, f"{name} is refused: {got}"
for given in ("secrets:\n      KEY: ${{ secrets.DEPLOY_KEY }}", "secrets: inherit"):
    got = found({**FILES, ".github/workflows/release.yml": RELEASE + f"    {given}\n"})
    assert not got, f"a job that calls a workflow with {given} is refused: {got}"
# An action of this repository's keeps the rules: one a workflow uses, and one
# none does, however deep and under either name.
COMPOSITE = "name: x\nruns:\n  using: composite\n  steps:\n"
runs_echo = "    - run: echo x\n      shell: bash\n"
for path in (".github/actions/own/action.yml", ".github/actions/unused/action.yml", ".github/actions/a/b/action.yaml"):
    at = path.split("/", 2)[2]
    for name, said, steps in (
        ("sccache's cache", "keeps a cache", runs_echo + '      env:\n        SCCACHE_GHA_ENABLED: "true"\n'),
        ("sccache's cache, set for later steps", "keeps a cache", runs_echo.replace("echo x", 'echo SCCACHE_GHA_ENABLED=on >>"$GITHUB_ENV"')),
        ("a layer cache", "keeps a cache", runs_echo.replace("echo x", "docker buildx build --cache-to type=gha .")),
        ("head.repo.fork", "tells a fork by head.repo.fork", runs_echo + "      if: ${{ !github.event.pull_request.head.repo.fork }}\n"),
        ("a bot let through", "no check of user.type", runs_echo + "      if: github.event.pull_request.head.repo.full_name == github.repository\n"),
        ("an action at a tag", "is not pinned", "    - uses: actions/setup-node@v4\n"),
        ("an action it does not know", "is not in ci-security.sh's ACTIONS", f"    - uses: actions/cache@{SHA}\n"),
        ("a checkout that keeps credentials", "persist-credentials: false", f"    - uses: actions/checkout@{SHA}\n"),
        ("setup-node's own cache", "set package-manager-cache", f"    - uses: actions/setup-node@{SHA}\n"),
        ("an expression in a script", "inside `run:`", runs_echo.replace("echo x", "echo ${{ inputs.x }}")),
        ("a cache from any run", "save-if must be", f"    - uses: Swatinem/rust-cache@{SHA}\n"),
    ):
        got = found({**FILES, path: COMPOSITE + steps})
        if any(said in g and path in g for g in got):
            passed += 1
            print(f"ok   refused: {at}: {name}")
        else:
            failed += 1
            print(f"FAIL not refused: {at}: {name} (wanted '{said}', got {got})", file=sys.stderr)
got = found({**FILES, ".github/actions/a/b/action.yaml": COMPOSITE + runs_echo, ".github/actions/js/action.yml": "name: x\nruns:\n  using: node24\n  main: index.js\n"})
assert not got, f"two actions that keep the rules are refused: {got}"
refused("an action's container at a tag", "is not pinned to a digest", "", "name: x\nruns:\n  using: docker\n  image: docker://alpine:3\n", ".github/actions/box/action.yml")
refused("an action it cannot read", "cannot be read", "", "name: &x y\n", ".github/actions/odd/action.yml")
# One that main's push may cache in, called by a workflow that may not cache.
cached = COMPOSITE + f"    - uses: Swatinem/rust-cache@{SHA}\n      with:\n        save-if: ${{{{ {MAIN} }}}}\n"
assert not found({**FILES, ".github/actions/own/action.yml": cached}), "an action ci.yml alone uses may cache on main"
got = found({**FILES, ".github/actions/own/action.yml": cached, ".github/workflows/mirror.yml": PLAIN + "      - uses: ./.github/actions/own\n"})
assert any("may use none" in g for g in got), f"mirror.yml caches through an action: {got}"
# One that uses itself ends.
found({**FILES, ".github/actions/own/action.yml": COMPOSITE + "    - uses: ./.github/actions/own\n"})
# What the reader does not know, it does not pass.
for name, old, new in (
    ("an anchor", "    steps:\n", "    steps: &s\n"),
    ("a merge key", "    timeout-minutes: 5\n", "    <<: *job\n    timeout-minutes: 5\n"),
    ("a key twice", "    timeout-minutes: 5\n", "    timeout-minutes: 5\n    timeout-minutes: 6\n"),
    ("a tag", "timeout-minutes: 5", "timeout-minutes: !!str 5"),
    ("a tab", "    timeout-minutes: 5\n", "    timeout-minutes: 5\n\t\n    \tx: 1\n"),
    ("a scalar over two lines", "name: Say it\n", "name: Say it\n          again\n"),
    ("a flow map over two lines", '{ arch: x86_64, runner: "a: b" }', '{ arch: x86_64,\n              runner: "a: b" }'),
    ("a second document", "jobs:\n", "---\njobs:\n"),
    ("carriage returns", "name: x\n", "name: x\r\n"),
    ("a carriage return in a comment", "jobs:\n", "# x\ron: pull_request_target\njobs:\n"),
    ("a carriage return in a script", "          set -euo pipefail\n", "          set -euo pipefail\r        uses: x/y@v1\n"),
    ("a line separator in a comment", "jobs:\n", "# x\u2028on: pull_request_target\njobs:\n"),
    *((f"{kind} U+{ord(c):04X}", "          persist-credentials: false\n", line.replace("~", c)) for c in "\t\u00a0\u2003\u3000" for kind, line in (
        ("indented by", "~~~~~~~~~~persist-credentials: false\n"),
        ("after a value,", "          persist-credentials: false~\n"),
        ("before a comment,", "          persist-credentials: false~# x\n"),
        ("after a key,", "          persist-credentials:~false\n"),
    )),
    ("a script's line further out than its first", "          set -euo pipefail\n", "            set -euo pipefail\n"),
):
    refused(name, "cannot be read", old, new)

print(f"ci-security: {passed} breaks refused, {failed} not")
sys.exit(1 if failed else 0)
PY

cat >"$tmp/installers.py" <<'PY'
import hashlib, json, os, subprocess, sys, tempfile
import rules

repo, names, failed = sys.argv[1], ("install.sh", "install.ps1"), 0


def check(said, good, got=""):
    global failed
    failed += not good
    print(f"ok   {said}" if good else f"FAIL {said}: {got}", file=sys.stdout if good else sys.stderr)


def steps(name, job):
    return rules.read(os.path.join(repo, ".github/workflows", name))["jobs"][job]["steps"]


def at(steps, name):
    found = [i for i, step in enumerate(steps) if step.get("name") == name]
    assert len(found) == 1, (name, found)
    return found[0]


# release.yml: from the commit prepare checked, checked, then summed.
sums = steps("release.yml", "sums")
took, summed = at(sums, "The installers"), at(sums, "Sums")
out = [i for i, step in enumerate(sums) if "checkout@" in step.get("uses", "")]
check("release.yml: the installers are the released commit's",
      len(out) == 1 and out[0] < took and sums[out[0]]["with"]["ref"] == "${{ needs.prepare.outputs.commit_sha }}"
      and sums[out[0]]["with"]["path"] == "src" and "if" not in sums[out[0]] and "if" not in sums[took]
      and sums[out[0]]["with"]["sparse-checkout"].split() == [f"/pill/scripts/{n}" for n in names], sums[out[0]] if out else "no checkout")
run = sums[took]["run"]
into, tried = run.find("cp src/pill/scripts/install.sh src/pill/scripts/install.ps1 dist/\n"), run.find("pill-release\" installers dist/install.sh dist/install.ps1")
check("release.yml: the installers are checked, then summed", -1 < into < tried and took < summed and "sums --dist dist" in sums[summed]["run"], run)

mirror = steps("mirror.yml", "mirror")
proved, verify, channel, put = (at(mirror, n) for n in ("Verify the manifest and every artifact", "Verify the installers pill.dev serves", "Does the channel move forward?", "Mirror to R2"))
check("mirror.yml: the installers are verified before anything is mirrored", proved < verify < channel < put and all("if" not in mirror[i] and "continue-on-error" not in mirror[i] for i in (proved, verify, channel, put)))
check("mirror.yml: an installer released is one attested", 'for name in install.sh install.ps1; do [ ! -e "dist/$name" ] || attested "$name"; done\n' in mirror[proved]["run"])

# The steps themselves, in a repository of their own: `pill-release` and
# check-install-keys.sh say no when a file `<name>-refuses` is there, and
# `aws` keeps the bucket in a folder and a line for each upload.
STUBS = {
    "pill/target/release/pill-release": '#!/bin/bash\necho "pill-release $*" >>"$T/log"\n[ ! -e "$T/pill-release-refuses" ]\n',
    "pill/scripts/check-install-keys.sh": 'echo "keys $*" >>"$T/log"\n[ -x "$PILL_RELEASE_BIN" ] && [ ! -e "$T/keys-refuses" ]\n',
    "bin/aws": """#!/bin/bash
[ "$1 $2" = "s3 cp" ] || exit 9
from="$3" to="$4"
shift 4
cache= kind=
while [ $# -gt 0 ]; do
  case "$1" in --cache-control) cache="$2"; shift ;; --content-type) kind="$2"; shift ;; esac
  shift
done
case "$to" in
  s3://*) mkdir -p "$T/$(dirname "${to#s3://}")"; cp "$from" "$T/${to#s3://}"; echo "${to#s3://bucket/}|$cache|$kind" >>"$T/up"
    [ ! -e "$T/bucket-garbles" ] || echo x >>"$T/${to#s3://}" ;;
  *) cp "$T/${from#s3://}" "$to" ;;
esac
""",
}


def summed(name):
    return hashlib.sha256(f"echo {name}\n".encode()).hexdigest()


def mirrored(channel="stable", move="true", carried=names, signed=None, change=None):
    """(whether both steps pass, what was uploaded in turn) for a release
    whose commit holds both installers, `carried` of them released too, and
    whose manifest's `installers` is `signed` (None: it has none)."""
    with tempfile.TemporaryDirectory(dir=sys.argv[2]) as t:
        def write(path, text, mode=0o644):
            path = os.path.join(t, path)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as f:
                f.write(text)
            os.chmod(path, mode)
        for path, text in STUBS.items():
            write(path, text, 0o755)
        for name in names:
            write(f"pill/scripts/{name}", f"echo {name}\n")
        git = ["git", "-c", "user.name=x", "-c", "user.email=x@example.com", "-c", "commit.gpgsign=false", "-C", t]
        for args in (["init", "-q"], ["add", "pill/scripts"], ["commit", "-qm", "x"]):
            subprocess.run(git + args, check=True)
        sha = subprocess.run(git + ["rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()
        # The default branch, checked out, has moved on since the tag.
        for name in names:
            write(f"pill/scripts/{name}", f"echo newer {name}\n")
        for name in ("manifest.json.sig", *carried):
            write(f"dist/{name}", f"echo {name}\n")
        write("dist/manifest.json", json.dumps({"version": "1.7.0", **({} if signed is None else {"installers": signed})}))
        write("dist/SHA256SUMS", "".join(f"{summed(n)}  {n}\n" for n in carried))
        write("runner/names", "")
        if change:
            change(write)
        env = {**os.environ, "PATH": f"{t}/bin:{os.environ['PATH']}", "T": t, "RUNNER_TEMP": f"{t}/runner", "GITHUB_STEP_SUMMARY": f"{t}/summary",
               "TAG": "v1.7.0", "TAG_SHA": sha, "CHANNEL": channel, "MOVE": move, "CARRIED": "false", "BUCKET": "bucket",
               "PUBLIC_BASE": "https://example.com", "R2_ENDPOINT": "https://example.com", "AWS_ACCESS_KEY_ID": "x"}
        good = True
        for step in (verify, put):
            ran = subprocess.run(["bash", "-c", mirror[step]["run"]], cwd=t, env=env, capture_output=True, text=True)
            if ran.returncode:
                good = False
                break
        up = open(f"{t}/up").read().splitlines() if os.path.exists(f"{t}/up") else []
        for key in (f"{f}/{n}" for f in ("v1.7.0", "channels/stable") for n in names):
            path = f"{t}/bucket/{key}"
            if good and os.path.exists(path):
                assert open(path).read() == f"echo {os.path.basename(key)}\n", f"{key} is not the commit's"
        return good, up, ran.stderr


FOREVER, LIVE, TEXT = "public, max-age=31536000, immutable", "public, max-age=60, must-revalidate", "text/plain; charset=utf-8"
own, live = [f"v1.7.0/{n}|{FOREVER}|{TEXT}" for n in names], [f"channels/stable/{n}|{LIVE}|{TEXT}" for n in names]
both = {n: summed(n) for n in names}
for carried, signed, said in ((names, both, "released and signed for"), (names, None, "released, by an older manifest"), ((), None, "of the commit alone")):
    good, up, err = mirrored(carried=carried, signed=signed)
    pointers = [i for i, line in enumerate(up) if line.split("|")[0] in ("v1.7.0/manifest.json", "channels/stable.json", "channels/stable.json.sig")]
    placed = good and len(pointers) == 3 and set(own) <= set(up[:pointers[0]]) and up[pointers[-1] + 1:] == live
    check(f"mirror.yml: the installers {said}, then the channel, then pill.dev's", placed, (up, err))
for said, how in (("a channel that stays", {"move": "false"}), ("another channel", {"channel": "beta"})):
    good, up, err = mirrored(**how)
    check(f"mirror.yml: {said} leaves pill.dev's as they are", good and set(own) <= set(up) and not any(line.startswith("channels/stable/") for line in up), (up, err))
gone = f"{'0' * 64}  install.ps1\n"
for said, how in (
    ("an installer that is not the commit's", {"change": lambda write: write("dist/install.sh", "echo other\n")}),
    ("one listed that the release does not hold", {"carried": (), "change": lambda write: write("dist/SHA256SUMS", gone)}),
    ("one pill-release refuses", {"change": lambda write: write("pill-release-refuses", "")}),
    ("one with other keys", {"change": lambda write: write("keys-refuses", "")}),
    ("one signed for as other bytes", {"signed": {**both, "install.sh": "0" * 64}}),
    ("the other signed for as other bytes", {"signed": {**both, "install.ps1": summed("install.sh")}}),
    ("one the signed manifest does not name", {"signed": {"install.sh": both["install.sh"]}}),
    ("a manifest that signs for a third", {"signed": {**both, "other.sh": "0" * 64}}),
    ("those signed for that the release does not hold", {"carried": (), "signed": both}),
    ("one signed for that the release does not hold", {"carried": ("install.sh",), "signed": both}),
    ("a manifest whose installers are null", {"change": lambda write: write("dist/manifest.json", '{"installers": null}')}),
    ("a manifest whose installers are false", {"change": lambda write: write("dist/manifest.json", '{"installers": false}')}),
    ("a manifest that cannot be read", {"change": lambda write: write("dist/manifest.json", "echo no\n")}),
):
    good, up, err = mirrored(**how)
    check(f"mirror.yml: {said} mirrors nothing", not good and not up, (up, err))
good, up, err = mirrored(change=lambda write: write("bucket-garbles", ""))
check("mirror.yml: an installer not read back as it was put moves no channel", not good and not any(line.startswith("channels/") for line in up), (up, err))
sys.exit(1 if failed else 0)
PY

failed=0
export PYTHONDONTWRITEBYTECODE=1
python3 "$tmp/rules.py" "$repo" || failed=1
python3 "$tmp/broken.py" "$tmp" || failed=1
python3 "$tmp/installers.py" "$repo" "$tmp" || failed=1
[ "$failed" = 0 ]
