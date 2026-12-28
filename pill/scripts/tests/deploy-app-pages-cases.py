#!/usr/bin/env python3
"""deploy-app-pages.sh's cases (standard library only)."""
import http.server
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.dirname(HERE)
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
APP = os.path.join(REPO, "pill", "client", "app")
SCRIPT = os.path.join(SCRIPTS, "deploy-app-pages.py")
NEWEST = os.path.join(SCRIPTS, "ci", "app-pages-newest.sh")
WORKFLOW = os.path.join(REPO, ".github", "workflows", "deploy-app-pages.yml")
COMMIT = "0123456789abcdef0123456789abcdef01234567"

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("deploy_app_pages", SCRIPT)
pages = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pages)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def run(*args, **env):
    return subprocess.run([sys.executable, "-I", SCRIPT, *args], capture_output=True, text=True, env={"PATH": "/usr/bin:/bin", "HOME": "/nonexistent", **env})


class Builds(unittest.TestCase):
    """A folder for each case, with a build of either site in it."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="pill-pages-test-")
        self.addCleanup(shutil.rmtree, self.tmp)

    def secrets(self, name="dist-secrets"):
        root = os.path.join(self.tmp, name)
        shutil.copytree(os.path.join(APP, "secrets", "public"), root)
        write(f"{root}/index.html", '<!doctype html><meta name="referrer" content="no-referrer" />\n<script type="module" crossorigin src="/assets/index-f0.js"></script><link rel="stylesheet" href="/assets/index-f0.css">\n')
        write(f"{root}/assets/index-f0.js", 'const of=["secret_intake","cc-number","otpauth"];\n')
        write(f"{root}/assets/index-f0.css", "body{color:red}\n")
        write(f"{root}/pill-build.json", json.dumps({"commit": COMMIT, "dirty": False, "app_version": ""}))
        return root

    def app(self, name="dist"):
        root = os.path.join(self.tmp, name)
        shutil.copytree(os.path.join(APP, "public"), root)
        write(f"{root}/index.html", '<!doctype html>\n<script type="module" crossorigin src="/assets/index-a0.js"></script>\n')
        write(f"{root}/assets/index-a0.js", "export const app = 1;\n")
        write(f"{root}/pill-build.json", json.dumps({"commit": COMMIT, "dirty": False, "app_version": ""}))
        return root


class Check(Builds):
    def test_each_project_takes_its_own_build_and_never_the_others(self):
        for project, own, other in (("pill-app", self.app(), self.secrets()), ("pill-secrets", self.secrets("s2"), self.app("a2"))):
            got = run("--project", project, "--dist", own, "--check")
            self.assertEqual((got.returncode, got.stderr), (0, ""), project)
            self.assertIn("is ready for Pages", got.stdout)
            self.assertNotEqual(run("--project", project, "--dist", other, "--check").returncode, 0, project)

    def test_an_asset_is_never_looked_for_outside_dist(self):
        for name in ("/assets/../../beside.js", "/assets/..\\beside.js", "/assets/./beside.js", "/assets//beside.js"):
            for project, root in (("pill-app", self.app(f"a{abs(hash(name))}")), ("pill-secrets", self.secrets(f"s{abs(hash(name))}"))):
                write(f"{self.tmp}/beside.js", "1")
                write(f"{root}/index.html", read(f"{root}/index.html") + f'<script src="{name}"></script>')
                got = run("--project", project, "--dist", root, "--check")
                self.assertIn("is no plain path under /assets/", got.stderr, name)
                self.assertIn("is no build to compare", run("--project", project, "--dist", root, "--live", "--live-for", "0", "--origin", "http://127.0.0.1:9").stderr)

    def test_the_app_holds_two_files_under_well_known_and_no_other(self):
        for file in ("more.json", "deep/more.json"):
            root = self.app(file.replace("/", "-"))
            write(f"{root}/.well-known/{file}", "[]")
            self.assertIn(f".well-known/{file}: not one of the two files", run("--dist", root, "--check").stderr)

    def test_a_dry_run_prints_each_manifest_with_no_token(self):
        for project, root, asset in (("pill-app", self.app(), "/assets/index-a0.js"), ("pill-secrets", self.secrets(), "/assets/index-f0.js")):
            got = run("--project", project, "--dist", root, "--dry-run")
            self.assertEqual(got.returncode, 0, got.stderr)
            manifest = json.loads(got.stdout)
            self.assertEqual((manifest["/index.html"]["type"], manifest[asset]["type"]), ("text/html", "application/javascript"))
            self.assertFalse({"/_headers", "/pill-build.json"} & set(manifest))

    def test_each_project_has_a_folder_of_its_own(self):
        for project, folder in (("pill-app", "dist"), ("pill-secrets", "dist-secrets")):
            # Built here or not: what is said names it.
            got = run("--project", project, "--check")
            self.assertIn(os.path.join(APP, folder) + (" is ready" if got.returncode == 0 else ""), got.stdout + got.stderr)

    def test_built_from_is_that_commit_clean_and_nothing_less(self):
        root = self.secrets()
        ask = lambda commit=COMMIT: run("--project", "pill-secrets", "--dist", root, "--check", "--built-from", commit)
        self.assertEqual(ask().returncode, 0)
        self.assertIn("not a full commit", ask(COMMIT[:12]).stderr)
        self.assertIn("not a full commit", ask("").stderr)
        self.assertIn("built from", ask("f" * 40).stderr)
        for dirty in (True, None, "false"):
            write(f"{root}/pill-build.json", json.dumps({"commit": COMMIT, "dirty": dirty}))
            self.assertIn("no changes on top", ask().stderr, dirty)
        os.remove(f"{root}/pill-build.json")
        self.assertIn("no readable pill-build.json", ask().stderr)

    def test_a_secret_form_that_is_not_strict_is_refused(self):
        headers = read(os.path.join(APP, "secrets", "public", "_headers"))
        page = read(f"{self.secrets('page')}/index.html")
        script = read(f"{self.tmp}/page/assets/index-f0.js")
        csp = "Content-Security-Policy: default-src 'none'"
        cases = [
            # (the file, what it is, why it is refused)
            ("_headers", headers.replace(csp, "Content-Security-Policy: default-src 'self'"), "the CSP is"),
            ("_headers", headers.replace("script-src 'self'", "script-src 'self' 'unsafe-inline'"), "the CSP is"),
            ("_headers", headers.replace("form-action 'none'", "form-action 'self'"), "the CSP is"),
            ("_headers", headers.replace("; frame-ancestors 'none'", ""), "the CSP is"),
            ("_headers", headers.replace("X-Frame-Options: DENY", "X-Frame-Options: SAMEORIGIN"), "x-frame-options is 'SAMEORIGIN', not 'DENY'"),
            ("_headers", headers.replace("  X-Robots-Tag: noindex\n", ""), "x-robots-tag is None"),
            ("_headers", headers.replace("Cache-Control: no-store, no-cache, must-revalidate", "Cache-Control: public, max-age=60"), "may be stored"),
            ("_headers", headers.replace("  ! Cache-Control\n", ""), "not cached as immutable"),
            ("_headers", headers.replace("camera=()", "camera=(self)"), "Permissions-Policy is"),
            ("_headers", headers.replace(", usb=()", ""), "Permissions-Policy is"),
            ("_headers", headers + "\nhttps://secrets.pill.link/*\n  ! Content-Security-Policy\n", "_headers /: the CSP is ''"),
            ("_headers", headers + "\nhttps://:project.pages.dev/*\n  ! X-Frame-Options\n", "_headers https://pill-secrets.pages.dev/: x-frame-options is None"),
            ("_headers", None, "_headers is missing"),
            ("404.html", "<!doctype html>", "404.html: Pages would serve it"),
            ("_worker.js", "", "Pages Functions"),
            (".env", "", "a dotfile"),
            (".well-known/assetlinks.json", "[]", "a dotfile"),
            ("whats-new-stable.json", "{}", "is no file of the secret form's"),
            ("sandbox/frame.html", "", "is no file of the secret form's"),
            ("index.html", page + "<script>1</script>", "an inline <script>"),
            ("index.html", page.replace("<!doctype html>", '<!doctype html><body onload="x()">'), "an inline handler"),
            ("index.html", page.replace('content="no-referrer"', 'content="origin"'), "lacks <meta name=\"referrer\""),
            ("index.html", page.replace("index-f0.js", "index-gone.js"), "names /assets/index-gone.js"),
            ("index.html", None, "index.html is missing"),
            ("assets/index-f0.js", script.replace("otpauth", ""), "lack 'otpauth'"),
            ("assets/index-f0.js", script + "x" * pages.SECRETS_SCRIPT_MOST, "more than the form"),
            *((f"assets/chunk-{i}.js", f"/* {word} */", f"hold {word!r}") for i, word in enumerate(pages.SECRETS_NEVER)),
        ]
        for i, (file, text, why) in enumerate(cases):
            with self.subTest(file=file, why=why):
                root = self.secrets(f"case-{i}")
                if text is None:
                    os.remove(f"{root}/{file}")
                else:
                    self.assertNotEqual(text, read(f"{root}/{file}") if os.path.exists(f"{root}/{file}") else None, "the case changes nothing")
                    write(f"{root}/{file}", text)
                got = run("--project", "pill-secrets", "--dist", root, "--check")
                self.assertNotEqual(got.returncode, 0)
                self.assertIn(why, got.stderr)
        root = self.secrets("linked")
        os.symlink("/etc/passwd", f"{root}/assets/x.css")
        self.assertIn("is a symlink", run("--project", "pill-secrets", "--dist", root, "--check").stderr)

    def test_the_words_the_form_may_not_hold_are_the_apps_own_tests(self):
        said = read(os.path.join(APP, "test", "secret-bundle.test.mjs"))
        for word in pages.SECRETS_NEVER + pages.SECRETS_HOLDS:
            self.assertIn(json.dumps(word), said, f"secret-bundle.test.mjs does not ask about {word!r}")

    def test_the_secret_form_is_published_to_its_own_project(self):
        got = run("--project", "pill-secrets", "--dist", self.secrets(), "--account", "acc", GITHUB_ACTIONS="true", CLOUDFLARE_API_TOKEN="tok-secret-123", HTTPS_PROXY="http://127.0.0.1:9", https_proxy="http://127.0.0.1:9")
        self.assertNotEqual(got.returncode, 0)
        self.assertIn("/accounts/acc/pages/projects/pill-secrets/upload-token", got.stderr)
        self.assertNotIn("tok-secret-123", got.stderr)
        self.assertIn("not published to production", run("--project", "pill-secrets", "--dist", f"{self.tmp}/dist-secrets", "--account", "acc").stderr)


class Release(Builds):
    """A release's build (`--source`): of a commit the default branch has moved past."""

    def cut(self, project, name, headers=None, without=()):
        """A build of `project` and the public/ folder it was built from, with
        that folder's _headers rewritten and some of its files not there yet."""
        root = self.secrets(name) if project == "pill-secrets" else self.app(name)
        public = os.path.join(self.tmp, f"{name}-source")
        shutil.copytree(os.path.join(APP, "secrets", "public") if project == "pill-secrets" else os.path.join(APP, "public"), public)
        for at in (root, public):
            for gone in without:
                shutil.rmtree(f"{at}/{gone}")
            if headers:
                text = headers(read(f"{at}/_headers"))
                self.assertNotEqual(text, read(f"{at}/_headers"), "the case changes nothing")
                write(f"{at}/_headers", text)
        return root, public

    def refused(self, project, root, public, why):
        wrong = pages.check(root, project, public)
        self.assertTrue(any(why in line for line in wrong), (why, wrong))

    def test_a_release_from_before_a_rule_was_made_still_goes_out(self):
        # As v1.0.2 was: no .well-known/, no camera for the sign-in page, no word on the pages that may ask for nothing.
        before = lambda text: text.replace("camera=(self)", "camera=()").replace("  ! Permissions-Policy\n  Permissions-Policy: camera=(), geolocation=(), microphone=()\n", "")
        root, public = self.cut("pill-app", "v102", before, without=[".well-known"])
        self.assertTrue(pages.check(root, "pill-app"), "today's rules refuse it")
        self.assertEqual(pages.check(root, "pill-app", public), [])
        got = run("--project", "pill-app", "--dist", root, "--source", public, "--check", "--built-from", COMMIT)
        self.assertEqual((got.returncode, got.stderr), (0, ""))
        # And is published: past every check, to Cloudflare, which is out of reach here.
        env = {"GITHUB_ACTIONS": "true", "CLOUDFLARE_API_TOKEN": "t", "HTTPS_PROXY": "http://127.0.0.1:9", "https_proxy": "http://127.0.0.1:9"}
        self.assertIn("/pill-app/upload-token", run("--project", "pill-app", "--dist", root, "--source", public, "--account", "acc", **env).stderr)

    def test_the_exact_rules_growing_never_reach_a_release(self):
        # Every exact rule made stricter than today's sources, one at a time and then all at once.
        tighter = {
            "REQUIRED": {**pages.REQUIRED, "x-frame-options": "DENY", "cross-origin-opener-policy": "same-origin"},
            "CSP_NEEDS": {**pages.CSP_NEEDS, "img-src": "https://new.example"},
            "CSP_EXACT": {**pages.CSP_EXACT, "frame-ancestors": {"'none'"}, "form-action": {"'none'"}},
            "SCRIPT_SRC": ("'self'",),
            "APP_PERMISSIONS": {**pages.APP_PERMISSIONS, "usb": "()"},
            "SANDBOX_CSP": pages.SANDBOX_CSP + "; worker-src 'none'",
            "BOUNCE_HEADERS": {**pages.BOUNCE_HEADERS, "x-new": "1"},
            "ANDROID_CERTS": pages.ANDROID_CERTS | {"00"},
            "ANDROID_FILE": ".well-known/renamed.json",
            "SECRETS_CSP": pages.SECRETS_CSP.replace("connect-src https:", "connect-src"),
            "SECRETS_HEADERS": {**pages.SECRETS_HEADERS, "x-new": "1"},
            "SECRETS_PERMISSIONS": {**pages.SECRETS_PERMISSIONS, "midi": "()"},
            "SECRETS_FILES": re.compile(r"index\.html"),
            "SECRETS_HOLDS": (*pages.SECRETS_HOLDS, "a-new-field"),
            "SECRETS_NEVER": (*pages.SECRETS_NEVER, "secret_intake"),
            "SECRETS_SCRIPT_MOST": 1,
        }
        cuts = {project: self.cut(project, project) for project in ("pill-app", "pill-secrets")}
        for names in (*([name] for name in tighter), list(tighter)):
            with self.subTest(names), mock.patch.multiple(pages, **{name: tighter[name] for name in names}):
                self.assertTrue(any(pages.check(root, project) for project, (root, _) in cuts.items()), "a rule that refuses neither is not tightened")
                for project, (root, public) in cuts.items():
                    self.assertEqual(pages.check(root, project, public), [], project)

    def test_the_floor_holds_whatever_the_release_says_of_itself(self):
        # Its source says the same: only the floor is there to refuse it.
        change = lambda a, b: lambda text: text.replace(a, b)
        both = [
            (change("max-age=31536000; includeSubDomains", "max-age=60"), "strict-transport-security"),
            (change("  X-Content-Type-Options: nosniff\n", ""), "x-content-type-options"),
            (change("Referrer-Policy: no-referrer", "Referrer-Policy: unsafe-url"), "referrer-policy"),
            (change("script-src 'self'", "script-src 'self' 'unsafe-inline'"), "script-src"),
            (change("script-src 'self'", "script-src 'self' https://evil.example"), "script-src"),
            (change("script-src 'self'", "script-src-elem 'unsafe-inline'; script-src 'self'"), "script-src-elem"),
            (change("base-uri 'none'", "base-uri 'self'"), "base-uri"),
            (change("object-src 'none'; ", ""), "object-src"),
            (change("no-store, no-cache, must-revalidate", "public, max-age=60"), "may be stored"),
            (lambda text: text + "\nhttps://:project.pages.dev/*\n  ! Content-Security-Policy\n", "pages.dev/: the CSP's default-src"),
            (lambda text: text + "\n/*\n  X-Robots-Tag: noindex\n", "is named again"),
        ]
        cases = {
            "pill-app": both + [
                (change("X-Frame-Options: SAMEORIGIN", "X-Frame-Options: ALLOWALL"), "x-frame-options"),
                (change("frame-ancestors 'self'", "frame-ancestors 'self' https:"), "frame-ancestors"),
                (change("geolocation=()", "geolocation=(self)"), "geolocation"),
                (change("camera=(self)", "camera=*"), "camera"),
                (change("sandbox allow-scripts allow-forms", "sandbox allow-scripts allow-forms allow-same-origin"), "/sandbox/frame: the CSP's sandbox"),
                *((change(f"{directive} ", f"{directive} https: "), f"/sandbox/frame: the CSP's {directive}") for directive in ("img-src", "font-src", "media-src", "style-src", "frame-src")),
                (change("script-src 'unsafe-inline'", "script-src 'unsafe-inline' https://evil.example"), "/sandbox/frame: the CSP's script-src"),
                (change("script-src 'sha256-", "script-src 'unsafe-inline' 'sha256-"), "/oauth/callback: the CSP's script-src"),
            ],
            "pill-secrets": both + [
                (change("X-Frame-Options: DENY", "X-Frame-Options: SAMEORIGIN"), "x-frame-options"),
                (change("  X-Robots-Tag: noindex\n", ""), "x-robots-tag"),
                (change("default-src 'none'", "default-src 'self'"), "default-src"),
                (change("form-action 'none'", "form-action https:"), "form-action"),
                (change("camera=()", "camera=(self)"), "camera"),
            ],
        }
        for project, changes in cases.items():
            for i, (headers, why) in enumerate(changes):
                with self.subTest(project=project, why=why):
                    root, public = self.cut(project, f"{project}-{i}", headers)
                    self.refused(project, root, public, why)
                    self.assertTrue(pages.check(root, project), "nor does this checkout's own rule take it")

    def test_a_build_that_is_not_its_sources_is_refused(self):
        def put(file, text):
            return lambda root: write(f"{root}/{file}", text)

        cases = [
            ("pill-app", put("_headers", read(os.path.join(APP, "public", "_headers")) + "# more\n"), "_headers is not as the release's source has it"),
            ("pill-app", put("boot-guard.js", "1"), "boot-guard.js is not as"),
            ("pill-app", lambda root: os.remove(f"{root}/.well-known/assetlinks.json"), "assetlinks.json is in the release's source and not in dist/"),
            ("pill-app", put(".well-known/more.json", "[]"), ".well-known/more.json is not in the release's source"),
            ("pill-app", put("_redirects", "/* https://evil.example/:splat 302\n"), "_redirects is not in the release's source"),
            ("pill-app", put("_worker.js", ""), "Pages Functions"),
            ("pill-app", put("oauth/other.html", ""), "oauth/other.html is not in the release's source"),
            ("pill-app", put("other.html", ""), "other.html is not in the release's source"),
            ("pill-app", put("404.html", ""), "404.html: Pages would serve it"),
            ("pill-app", put("index.html", '<script src="/assets/index-a0.js"></script><script>1</script>'), "an inline <script>"),
            ("pill-secrets", put("_headers", read(os.path.join(APP, "public", "_headers"))), "_headers is not as the release's source has it"),
            ("pill-secrets", put("whats-new-stable.json", "{}"), "whats-new-stable.json is not in the release's source"),
            ("pill-secrets", put("_redirects", ""), "_redirects is not in the release's source"),
            ("pill-secrets", put("404.html", ""), "404.html: Pages would serve it"),
            *(("pill-secrets", put("assets/chunk.js", f"/* {word} */"), f"hold {word!r}") for word in pages.FLOOR_SECRETS_NEVER),
        ]
        for i, (project, change, why) in enumerate(cases):
            with self.subTest(project=project, why=why):
                root, public = self.cut(project, f"case-{i}")
                self.assertEqual(pages.check(root, project, public), [])
                change(root)
                self.refused(project, root, public, why)
        # Another commit's folder, the other site's, a link in it, or none at all.
        root, public = self.cut("pill-app", "app-own")
        _, form = self.cut("pill-secrets", "form-own")
        self.refused("pill-app", root, form, "not as the release's source has it")
        self.refused("pill-app", root, os.path.join(self.tmp, "nowhere"), "has no _headers")
        os.symlink("/etc/passwd", f"{public}/linked")
        self.refused("pill-app", root, public, "is a symlink in the release's source")

    def test_every_commit_of_main_is_above_the_floor(self):
        for project in pages.SITES:
            root, public = self.cut(project, project)
            self.assertEqual((pages.check(root, project), pages.check(root, project, public)), ([], []))


class Pages:
    """A site as Pages serves `root` for `project`: _headers' own, index.html for
    a path it does not have, and what `change` does to an answer."""

    def __init__(self, project, root, change=None):
        self.root, self.asked = root, []
        host = pages.SITES[project]["host"]
        site = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                path, _, query = self.path.partition("?")
                site.asked.append((path, query, self.headers["User-Agent"]))
                rules, _ = pages.parse_headers(read(f"{site.root}/_headers"))
                file = path.lstrip("/") or "index.html"
                if not os.path.isfile(f"{site.root}/{file}"):
                    file = "index.html"
                with open(f"{site.root}/{file}", "rb") as f:
                    status, headers, body = 200, pages.served_headers(rules, host, path), f.read()
                if change:
                    status, headers, body = change(len(site.asked), path, status, headers, body)
                self.send_response(status)
                for name, value in headers.items():
                    self.send_header(name, value)
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.origin = f"http://127.0.0.1:{self.server.server_port}"

    def __enter__(self):
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()


class Live(Builds):
    def ask(self, project, root, site, most="0"):
        return run("--project", project, "--dist", root, "--live", "--live-for", most, "--origin", site.origin)

    def test_a_site_that_serves_the_build(self):
        for project, root in (("pill-app", self.app()), ("pill-secrets", self.secrets())):
            with Pages(project, root) as site:
                got = self.ask(project, root, site)
                self.assertEqual((got.returncode, got.stderr), (0, ""))
                self.assertIn("serves this build", got.stdout)
                self.assertTrue(all(agent == pages.USER_AGENT for _, _, agent in site.asked), "Cloudflare refuses urllib's own name")

    def test_no_asset_is_asked_for_by_its_plain_address_or_before_the_page_is_this_builds(self):
        # A file Pages lacks is answered with index.html as `immutable`: kept at the edge, it would stand in for the asset.
        old, new = self.app("old"), self.app("new")
        os.rename(f"{new}/assets/index-a0.js", f"{new}/assets/index-b1.js")
        write(f"{new}/index.html", read(f"{new}/index.html").replace("index-a0", "index-b1"))
        with Pages("pill-app", old) as site:
            got = self.ask("pill-app", new, site)
            self.assertNotEqual(got.returncode, 0)
            self.assertIn("names /assets/index-a0.js, not this build's /assets/index-b1.js", got.stderr)
            self.assertEqual({path for path, _, _ in site.asked}, {"/"})
            site.root = new
            self.assertEqual(self.ask("pill-app", new, site).returncode, 0)
        queries = [query for _, query, _ in site.asked]
        self.assertTrue(all(q.startswith("deploy-check=") for q in queries), queries)
        self.assertGreater(len(set(queries)), 1, "a new one each time")

    def test_it_asks_again_until_the_edge_has_it(self):
        root = self.secrets()
        slow = lambda n, path, status, headers, body: (503, {}, b"") if n < 3 else (status, headers, body)
        with Pages("pill-secrets", root, slow) as site:
            pages.verify_live(root, "pill-secrets", site.origin, 30, wait=0.05)
            self.assertGreaterEqual(len(site.asked), 3)
        never = lambda n, path, status, headers, body: (503, {}, b"")
        with Pages("pill-secrets", root, never) as site:
            with self.assertRaisesRegex(pages.DeployError, "HTTP 503, not 200"):
                pages.verify_live(root, "pill-secrets", site.origin, 0.3, wait=0.05)
            self.assertGreater(len(site.asked), 2)

    def test_what_a_site_may_not_do(self):
        def without(name):
            return lambda n, path, status, headers, body: (status, {k: v for k, v in headers.items() if k != name}, body)

        def assets(change):
            return lambda n, path, status, headers, body: change(status, headers, body) if path.startswith("/assets/") else (status, headers, body)

        cases = [
            ("a redirect", lambda n, path, s, h, b: (302, {**h, "location": "https://example.com/"}, b""), "HTTP 302, not 200"),
            ("an error", lambda n, path, s, h, b: (403, h, b), "HTTP 403, not 200"),
            *((name, without(name), f"/: {name} is None") for name in ("content-security-policy", "x-frame-options", "x-robots-tag", "cache-control", "strict-transport-security")),
            ("a page kept", lambda n, path, s, h, b: (s, {**h, "cache-control": "public, max-age=60"}, b), "may be stored"),
            ("the page for an asset", assets(lambda s, h, b: (s, h, b"<!doctype html>")), "not this build's bytes"),
            ("no asset", assets(lambda s, h, b: (404, h, b)), "HTTP 404, not 200"),
        ]
        root = self.secrets()
        for name, change, why in cases:
            with self.subTest(name), Pages("pill-secrets", root, change) as site:
                got = self.ask("pill-secrets", root, site)
                self.assertNotEqual(got.returncode, 0)
                self.assertIn(why, got.stderr)
                self.assertNotIn("Traceback", got.stderr)

    def test_a_site_out_of_reach_or_no_build_is_said_in_words(self):
        root = self.secrets()
        with Pages("pill-secrets", root) as site:
            pass
        got = self.ask("pill-secrets", root, site)
        self.assertTrue(got.returncode and "does not serve this build" in got.stderr and "Traceback" not in got.stderr, got.stderr)
        os.remove(f"{root}/_headers")
        self.assertIn("is no build to compare", self.ask("pill-secrets", root, site).stderr)


class Newest(unittest.TestCase):
    """app-pages-newest.sh, with a `gh` that answers from files."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="pill-newest-test-")
        self.addCleanup(shutil.rmtree, self.tmp)
        write(f"{self.tmp}/bin/gh", f'''#!/bin/sh
[ ! -e '{self.tmp}/down' ] || exit 1
case "$1 $2" in
  "release view") cat '{self.tmp}/state' ;;
  "release list") cat '{self.tmp}/tags' ;;
  "release download") for to; do :; done; cp '{self.tmp}/manifest.json' "$to/" ;;
  *) exit 9 ;;
esac
''')
        os.chmod(f"{self.tmp}/bin/gh", 0o755)
        self.says()

    def says(self, state="false false", tags="v1.2.3\nv1.2.2\nmobile-v9.0.0\n", version="1.2.3", channel="stable"):
        write(f"{self.tmp}/state", state + "\n")
        write(f"{self.tmp}/tags", tags)
        write(f"{self.tmp}/manifest.json", json.dumps({"version": version, "channel": channel}))

    def ask(self, tag="v1.2.3", event="release", rollback=""):
        got = subprocess.run(["bash", NEWEST], capture_output=True, text=True, env={"PATH": f"{self.tmp}/bin:{os.environ['PATH']}", "TAG": tag, "GITHUB_REPOSITORY": "o/r", "GITHUB_EVENT_NAME": event, "ROLLBACK": rollback, "TMPDIR": self.tmp})
        return got.returncode, got.stdout

    def test_the_newest_stable_release_alone(self):
        self.assertEqual(self.ask()[0], 0)
        self.says(tags="v1.2.3\nv1.2.10\n")
        code, said = self.ask()
        self.assertTrue(code == 1 and "v1.2.10 is the newest" in said, said)
        for state, why in (("true false", "draft"), ("false true", "prerelease")):
            self.says(state=state)
            code, said = self.ask()
            self.assertTrue(code == 1 and why in said, said)
        self.says(channel="redpill")
        self.assertEqual(self.ask()[0], 1)
        self.says(version="1.2.4")
        self.assertEqual(self.ask()[0], 1)
        self.says()
        for tag in ("v1.2.3-redpill.1", "mobile-v1.2.3", "main"):
            self.assertEqual(self.ask(tag)[0], 1, tag)

    def test_a_rollback_only_by_hand_and_asked_for(self):
        self.says(tags="v1.2.3\nv1.3.0\n")
        self.assertEqual(self.ask(event="workflow_dispatch", rollback="true")[0], 0)
        for event, rollback in (("workflow_dispatch", "false"), ("workflow_dispatch", ""), ("release", "true")):
            self.assertEqual(self.ask(event=event, rollback=rollback)[0], 1, (event, rollback))

    def test_no_answer_is_not_a_yes(self):
        self.says(tags="")
        self.assertEqual(self.ask()[0], 1)
        self.says(state="")
        self.assertEqual(self.ask()[0], 1)
        self.says()
        write(f"{self.tmp}/down", "")
        self.assertEqual(self.ask()[0], 1)
        self.assertEqual([f for f in os.listdir(self.tmp) if f.startswith("tmp.")], [], "nothing is left behind")


class Workflow(unittest.TestCase):
    def setUp(self):
        self.text = "".join(line for line in read(WORKFLOW).splitlines(True) if not line.lstrip().startswith("#"))
        top, jobs = self.text.split("\njobs:\n", 1)
        self.top = top
        parts = re.split(r"^  ([a-z-]+):\n", jobs, flags=re.M)
        self.jobs = dict(zip(parts[1::2], parts[2::2]))

    def steps(self, job):
        return re.split(r"^      - ", self.jobs[job], flags=re.M)[1:]

    def test_no_older_run_holds_up_a_newer_release(self):
        self.assertEqual(list(self.jobs), ["build", "verify", "publish"])
        # A group on the whole workflow is held by a run that waits, and lets an older line's patch cancel the newer's.
        self.assertNotIn("concurrency:", self.top)
        self.assertEqual([name for name, job in self.jobs.items() if "concurrency:" in job], ["publish"])
        self.assertIn("    concurrency:\n      group: deploy-app-pages\n      cancel-in-progress: true\n", self.jobs["publish"])
        # So only the newest gets there: asked last before it, and again first in it.
        self.assertIn("    needs: build\n", self.jobs["verify"])
        self.assertIn("    needs: [build, verify]\n", self.jobs["publish"])
        gate = "        run: bash trusted/pill/scripts/ci/app-pages-newest.sh"
        self.assertIn(gate, self.steps("verify")[-1])
        at = [i for i, step in enumerate(self.steps("publish")) if gate in step]
        self.assertEqual(at, [3], "after the checkouts and the tools")
        for job in ("verify", "publish"):
            self.assertNotRegex(self.jobs[job].split("    steps:\n")[0], r"\bif:")
            self.assertNotIn("continue-on-error", self.jobs[job])

    def test_the_apps_hidden_files_are_handed_on_and_the_forms_never(self):
        # The action leaves out .well-known/ unless told, and the app is then not its source's.
        uploads = {re.search(r"^          name: (.*)$", step, re.M).group(1): step for step in self.steps("build") if step.startswith("uses: actions/upload-artifact@")}
        self.assertEqual(set(uploads), {"app-pages-dist", "secrets-pages-dist"})
        self.assertIn("          include-hidden-files: true\n", uploads["app-pages-dist"])
        self.assertNotIn("include-hidden-files", uploads["secrets-pages-dist"])
        hidden = lambda public: [name for _, dirs, files in os.walk(os.path.join(APP, public)) for name in dirs + files if name.startswith(".")]
        self.assertEqual((hidden("public"), hidden("secrets/public")), ([".well-known"], []))

    def test_the_token_is_the_two_publish_steps_alone(self):
        self.assertEqual([name for name, job in self.jobs.items() if "    environment:" in job], ["publish"])
        holds = [step.splitlines()[0] for name in self.jobs for step in self.steps(name) if "secrets.CLOUDFLARE" in step]
        self.assertEqual(holds, ["name: Publish the app", "name: Publish the secret form"])

    def test_nothing_of_the_tags_is_run_once_it_may_be_near_a_token(self):
        for job in ("verify", "publish"):
            text = self.jobs[job]
            self.assertNotRegex(text, r"\bnpm\b|\bnode\b")
            # The tag's files: two folders of static ones, taken once the tag is proved.
            tag = [step for step in self.steps(job) if re.search(r"^          path: tag$", step, re.M)]
            self.assertEqual(len(tag), 1)
            folders = re.search(r"          sparse-checkout: \|\n((?:            .*\n)+)", tag[0]).group(1).split()
            self.assertEqual(folders, ["/pill/client/app/public/", "/pill/client/app/secrets/public/"])
            self.assertIn("          sparse-checkout-cone-mode: false\n", tag[0])
            self.assertIn("          ref: ${{ " + ("steps.signed" if job == "verify" else "needs.verify") + ".outputs.tag_sha }}\n", tag[0])
            # Named only as what the default branch's script compares with.
            for line in text.splitlines():
                for at in re.finditer(r"(?<![\w/-])(?:\./)?tag/", line):
                    self.assertTrue(line[:at.start()].endswith("--source "), line)
            for script in re.findall(r"(?:python3 -I|bash) (\S+)", text):
                self.assertTrue(script.startswith(("trusted/pill/scripts/", "pill/scripts/ci/setup-rust.sh")), script)
        verify = self.steps("verify")
        at = lambda what: next(i for i, step in enumerate(verify) if what in step)
        self.assertLess(at("the release's YubiKey-signed manifest names its commit"), at("          path: tag\n"))

    def test_both_builds_are_checked_then_each_is_published_and_asked(self):
        steps = self.steps("publish")
        script = "deploy-app-pages.py --project "
        did = [(m.group(1), m.group(2)) for step in steps for m in re.finditer(re.escape(script) + r"(\S+) .*?(--check|--branch main|--live)", step)]
        self.assertEqual(did, [(project, what) for what in ("--check",) for project in ("pill-app", "pill-secrets")] + [
            ("pill-app", "--branch main"), ("pill-app", "--live"), ("pill-secrets", "--branch main"), ("pill-secrets", "--live")])
        sources = {"pill-app": ("dist", "tag/pill/client/app/public"), "pill-secrets": ("dist-secrets", "tag/pill/client/app/secrets/public")}
        for job in ("verify", "publish"):
            for line in self.jobs[job].splitlines():
                if script not in line or "--live" in line:
                    continue
                project = re.search(r"--project (\S+)", line).group(1)
                self.assertIn("--dist {} --source {} ".format(*sources[project]), line, "held to the tag's own rules")
                self.assertTrue("--branch main" in line or '--check --built-from "$TAG_SHA"' in line, line)


if __name__ == "__main__":
    unittest.main()
