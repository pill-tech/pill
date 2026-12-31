#!/usr/bin/env python3
"""Publish the built web app (pill/client/app/dist) to Cloudflare Pages, project
`pill-app`, served at https://app.pill.link (pill.link's pairing redirect lands
there); or, with `--project pill-secrets`, the secret intake form
(pill/client/app/dist-secrets) at https://secrets.pill.link.

Standard library only (no wrangler, no npm), run with `python3 -I`. The same
Direct Upload flow as `wrangler pages deploy`: upload token, check-missing,
upload, upsert-hashes, then a deployment carrying `_headers`.

Before anything is sent, dist/ is checked (`--check` does that alone, with no
network): index.html and every /assets/ file it names are there, `_headers`
carries the security and cache headers, read as Pages reads `_headers` and
checked on the headers it would send for each kind of path (the app's page, a
route, the manifest, a hashed asset, the sandbox host page at both its
addresses), at app.pill.link, at the project's pages.dev address and at a
deployment's or preview's `<hash>.<project>.pages.dev` (a host rule,
`https://…/*`, applies where it matches); a path named twice (Pages keeps only
its last rule), one Pages refuses or would read as another, and a header name
workerd refuses (`!  Name`), are refused; the app's CSP with frame-ancestors, object-src and base-uri exactly
as needed, no directive named twice, script-src exactly 'self'
'wasm-unsafe-eval' and no script-src-elem or script-src-attr beside it; the
camera and the microphone for the app's own pages alone, and neither for the
sandbox host page, the sign-in return page or the secret intake form; the
sandbox host page (sandbox/frame.html) there under exactly its own policy; the
page a sign-in's browser comes back to (oauth/callback.html) there under a
policy that pins its one script and its style by the hashes of what it holds;
the two files that give that page's link to the phone apps (.well-known/), and
no other dotfile, naming Pill's own apps and that one address alone, sent as JSON;
index.html with no inline script or handler; no 404.html (Pages then serves
index.html for every unknown path, as a single-page app needs); and nothing
over Pages' per-file limit.

The secret intake form is held to its own, stricter rules instead (SECRETS_*):
exactly its policy (`default-src 'none'`), X-Frame-Options DENY, noindex and
no-store on every page, no camera, microphone, location, payment or USB; no
file but its page, icon, fonts and hashed assets; and in its scripts nothing of
the app and nothing that keeps anything on the device, as
pill/client/app/test/secret-bundle.test.mjs holds the build to.

That is what a build of this very checkout is held to. A release's build is of
an earlier commit, and what is asked here may have grown since: with
`--source`, the site's own `public/` folder at the release's commit, dist/ is
held to that instead, file by file, byte for byte (read, never run), and to
the floor under every release (FLOOR_*), which does not move with the rest:
never stored, never framed by another site, no script but its own files', no
Functions, redirects or 404.html its source does not have, and in the secret
form nothing of the app and nothing kept on the device.

`--live` asks the site itself, once it is published, whether it serves this
dist/: 200, every header _headers gives its page and none it takes off, the
entry assets index.html names and their very bytes. It asks again for a while,
as Pages takes some seconds to reach every edge.

Auth: CLOUDFLARE_API_TOKEN when set (CI; a token with Pages Edit on the
account), else the OAuth token of `cf --profile <profile>` (a maintainer's
machine). The account is CLOUDFLARE_ACCOUNT_ID or --account.

usage:
  deploy-app-pages.py [--project pill-app|pill-secrets] [--dist DIR] --check [--built-from COMMIT] [--source DIR]
  deploy-app-pages.py [--project pill-app|pill-secrets] [--dist DIR] --dry-run
  deploy-app-pages.py [--project pill-app|pill-secrets] [--dist DIR] --live [--live-for SECONDS]
  deploy-app-pages.py [--project pill-app|pill-secrets] [--dist DIR] [--source DIR] [--account ID] [--branch main] [--profile main] [--force]

A release runs the workflow as it was at its tag, with this script as it is on
the default branch: an option that workflow gives is never taken away here.

`--check` and `--dry-run` need no auth and send nothing; `--dry-run` also
prints the manifest it would upload, as JSON. `--live` needs no auth and only
reads. `--built-from` also refuses a dist/ that does not say it is a clean
build of that full commit.

`--branch main` is a production deployment, so the project's production branch
must be `main` (create it with `production_branch: main`); a deploy Pages files
under another environment is refused. Any other branch is a preview at
<branch>.pill-app.pages.dev. The deployment is followed until Pages says it is
live, or why it is not.

The build says what it was built from: `dist/pill-build.json` (written by the
app's vite.config.ts, and vite.secrets.config.ts) holds the commit and whether pill/client or pill/docs
differed from it. The deployment is recorded under that commit. Outside GitHub
Actions, production is refused unless that commit is the HEAD checked out
here, it was clean, and HEAD is on main; `--force` overrides.

Built where there is no `.git` (a Boat sandbox is sent the tree without it),
the build takes both from the machine that sent it, never guessed. Worked
out in its checkout there and passed to the sandbox's build:

  PILL_BUILD_COMMIT=$(git rev-parse HEAD)
  PILL_BUILD_DIRTY=$(s=$(git status --porcelain --untracked-files=all -- ':/pill/client' ':/pill/docs') && { [ -z "$s" ] && echo false || echo true; })

The paths are from the repository's root, as the build's own check reads them,
from wherever it runs. A git that fails leaves PILL_BUILD_DIRTY empty, never
false, and the build then says nothing of its changes. A checkout's own git
always wins over them.
"""
import argparse
import base64
import hashlib
import http.client
import json
import mimetypes
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
import uuid

API = "https://api.cloudflare.com/client/v4"
HERE = os.path.dirname(os.path.abspath(__file__))
APP_DIR = os.path.normpath(os.path.join(HERE, "..", "client", "app"))
# Files Pages reads as its configuration, never served as assets.
SPECIAL = {"_headers", "_redirects", "_routes.json", "_worker.js"}
# What the build was built from (vite.config.ts); read here, never published.
STAMP = "pill-build.json"
SKIP_NAMES = {".DS_Store", "Thumbs.db", ".git", "node_modules", ".wrangler"}
TYPES = {
    ".webmanifest": "application/manifest+json",
    ".woff2": "font/woff2",
    ".ico": "image/x-icon",
    ".svg": "image/svg+xml",
    ".txt": "text/plain",
    ".html": "text/html",
    ".css": "text/css",
    ".js": "application/javascript",
    ".mjs": "application/javascript",
    ".json": "application/json",
    ".map": "application/json",
    ".wasm": "application/wasm",
}
# Pages' limits: 25 MiB a file, 20,000 files a deployment.
FILE_MOST = 25 * 1024 * 1024
FILES_MOST = 20000
BUCKET_BYTES = 40 * 1024 * 1024
BUCKET_FILES = 2000
# What _headers must say on every path, and the CSP directives the app needs to boot (see its comments).
REQUIRED = {
    "strict-transport-security": "max-age=31536000; includeSubDomains",
    "x-content-type-options": "nosniff",
    "referrer-policy": "no-referrer",
    "x-frame-options": "SAMEORIGIN",
}
CSP_NEEDS = {
    "default-src": "'self'",
    "connect-src": "wss:",
    "worker-src": "'self'",
    # PDFs open in a blob: frame of the app's own.
    "frame-src": "blob:",
}
# Directives held to exactly these sources: one more (`frame-ancestors 'self'
# https:`) would let other sites frame the app, load plugins or rebase its
# links. A blob: document inherits frame-ancestors, so it is 'self' (not
# 'none') or WebKit shows a PDF's frame blank.
CSP_EXACT = {
    "object-src": {"'none'"},
    "base-uri": {"'none'"},
    "frame-ancestors": {"'self'"},
}
# The app's script-src, exactly: its own scripts and the Markdown parser's
# WebAssembly. Nothing inline (no 'unsafe-inline', nonce or hash), from no
# other place, so a script injected into its page never runs. An html-view's
# and the diagram frame's inline scripts run in the sandbox host page instead,
# under a policy of its own (SANDBOX_*).
SCRIPT_SRC = ("'self'", "'wasm-unsafe-eval'")
# Directives that take script-src's place for <script> elements and for
# inline handlers (onerror=): either would let inline script run again.
SCRIPT_OVERRIDES = {
    "script-src-elem": "<script> elements",
    "script-src-attr": "inline handlers",
}
# What each page may ask a person for, exactly. The app: the microphone
# (dictation) and the camera (the sign-in page scans a pairing code), its own
# pages alone. The sandbox host page, the sign-in return page and the secret
# intake form: nothing. A frame inherits no more than its page has, but each may
# be opened on its own, where the /* rule's `self` would be itself.
APP_PERMISSIONS = {"camera": "(self)", "geolocation": "()", "microphone": "(self)"}
NO_PERMISSIONS = {"camera": "()", "geolocation": "()", "microphone": "()"}
# The sandbox host page (shell/sandboxFrame.ts) an html-view, the diagram
# frame and a Sidebar View load, and both addresses Pages answers it at: /sandbox/frame.html
# redirects to /sandbox/frame (its pretty URLs), whose rule the page is then
# served under. Each rule takes the /* policy off (`! `) and says this one
# exactly, as front.rs's SANDBOX_FRAME_CSP does. data: and blob: pictures and
# media never reach the network, so a view may show them.
SANDBOX_FILE = "sandbox/frame.html"
SANDBOX_PATHS = ("/sandbox/frame.html", "/sandbox/frame")
# Its twin the Deliverables Library draws a file in (library/offstage.ts), under
# the same policy and, by one header more, in a process of its own, as front.rs's
# SANDBOX_DRAW_ISOLATION. A release from before it has neither page nor rule.
DRAW_FILE = "sandbox/draw.html"
DRAW_PATHS = ("/sandbox/draw.html", "/sandbox/draw")
DRAW_ISOLATION = "isolate-and-credentialless"
SANDBOX_CSP = (
    "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; "
    "img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; "
    "base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'"
)
# The page an OAuth server sends a browser back to (settings/integrations/
# oauthBounce.ts), at both addresses Pages answers it at. Its address carries a
# one-time code, so its policy lets nothing run but the script it holds, pinned
# by the hash worked out from the file itself, and nothing load.
BOUNCE_FILE = "oauth/callback.html"
BOUNCE_PATHS = ("/oauth/callback.html", "/oauth/callback")
BOUNCE_CSP = "default-src 'none'; script-src 'sha256-{script}'; style-src 'sha256-{style}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
BOUNCE_HEADERS = {
    "cache-control": "no-store, no-cache, must-revalidate",
    "pragma": "no-cache",
    "connection-allowlist": "()",
}
# The files by which iOS and Android hand the sign-in return page's link to
# Pill's own app (mobile/ios App.entitlements, mobile/android's manifest), as
# pill.link's do for pairing. Exactly this: one app more, or one path more,
# would hand sign-in codes, or the whole app's links, elsewhere.
WELL_KNOWN = ".well-known"
APPLE_FILE = WELL_KNOWN + "/apple-app-site-association"
ANDROID_FILE = WELL_KNOWN + "/assetlinks.json"
LINK_PATHS = ("/" + APPLE_FILE, "/" + ANDROID_FILE)
APPLE_APP = "3GZZD2DPDP.dev.pill.app"
ANDROID_APP = "dev.pill.app"
# The signing certificates pill.link names for it (Play's and the direct builds').
ANDROID_CERTS = {
    "99:C3:3B:6A:4E:22:79:B9:46:E4:36:10:CA:B8:95:73:25:EA:5A:EA:7B:9A:73:67:47:BD:12:AE:4A:25:4E:A8",
    "93:22:6D:40:A9:A5:21:18:91:4E:73:02:95:D9:D0:43:03:4D:59:00:39:A4:E0:74:7F:A2:5D:24:4F:BF:0F:6F",
    "EE:90:F9:5A:7E:6C:66:AC:06:C5:E5:E3:01:9E:B5:9F:31:5A:89:2B:8D:39:56:17:87:72:BA:07:43:B3:80:4B",
}
# A `<script>` with no `src` (`data-src=` is not one): inline, which the app's
# policy refuses to run. And an inline handler (`onload=`) on any element.
INLINE_SCRIPT = re.compile(r"<script\b(?![^>]*(?<![\w-])src\s*=)[^>]*>", re.IGNORECASE)
INLINE_HANDLER = re.compile(r"<[a-z][^>]*\son[a-z]+\s*=", re.IGNORECASE)
# _headers as Pages reads it (workers-sdk: workers-shared parseHeaders and
# validateUrl, constructHeaders in Pages mode, the asset worker's
# generateRuleRegExp, then workerd's Headers). The file is split on "\n" alone,
# every line trimmed as JavaScript's trim() does (JS_SPACE, not str.strip()'s
# wider set), blanks and comments skipped, and only then is a line over
# HEADERS_LINE_MOST UTF-16 code units dropped. A line starting `/` or
# `scheme://` is a path: Pages takes `/…` or `https://host/…` (no port, at most
# one `*`, no `*` beside `:splat`) and skips the header lines under any other
# until the next path. Only `! ` (with the space) takes a header off, the rest of
# the line its name as written. Pages stops at a path line once
# HEADERS_RULES_MOST rules come before the one it is still reading (`>= 100`,
# not counting that one: its own off-by-one keeps 101), and a rule saying
# nothing is dropped.
HEADERS_LINE_MOST = 2000
HEADERS_RULES_MOST = 100
UNSET = "! "
# ECMAScript's WhiteSpace and LineTerminator, what String.prototype.trim() takes
# off and JavaScript's `\s` matches. Python's str.strip() and `\s` also take
# U+001C-U+001F and U+0085, which Pages keeps: a line `\x85/*` is no path there.
JS_SPACE = "\t\n\v\f\r \u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff"
PATH_LINE = re.compile(r"^([^" + re.escape(JS_SPACE) + r"]+://|/)")
# A header name workerd's Headers takes (an RFC 9110 token). Pages hands every
# name to it unchecked, and one it refuses (`!  Name`, `! X Foo`, `X(Foo): v`)
# throws on each request the rule matches. A value with NUL, CR or LF throws too,
# and one with a character over U+00FF is no ByteString (Node's Headers, which
# run.mjs --pages serves through, throws on it): refused, so the two agree.
HEADER_NAME = re.compile(r"^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$", re.ASCII)
HEADER_VALUE_BAD = re.compile(r"[\0\r\n\u0100-\U0010ffff]")
HOST_RULE = re.compile(r"^https://+(?P<host>[^/]+)/?(?P<path>.*)")
HOST_PORT = re.compile(r".*:\d+$")
# A path Pages reads through a URL parser and may then hold under another name
# than the one written: a query or fragment (dropped), a `.` or `..` segment,
# `//`, `\`, `%`, a space or any character it escapes. Refused, so the rule
# checked is the rule served.
URL_REWRITTEN = re.compile(r"[^A-Za-z0-9\-._~!$&'()*+,;=:@/]|//|(?:^|/)\.\.?(?:/|$)")
# generateRuleRegExp: every regex character escaped, `*` a `splat` group, a
# `:name` in the host one label and in the path one segment (`\w` is ASCII).
REGEX_SPECIAL = re.compile(r"[-/\\^$*+?.()|[\]{}]")
HOST_PLACEHOLDER = re.compile(r":([A-Za-z]\w*)(?=\\)", re.ASCII)
PLACEHOLDER = re.compile(r":([A-Za-z]\w*)", re.ASCII)
ESCAPED_HTTPS = "https:\\/\\/"
# The addresses the deployment is served at: app.pill.link, the project's own
# pages.dev one (`--project`), and a deployment's or preview branch's
# `<hash>.<project>.pages.dev` / `<branch>.<project>.pages.dev` (one label
# before the project's, as f00dcafe stands for). A host rule (`https://…/*`)
# applies at the address it matches, so every path below is checked at each.
APP_HOST = "app.pill.link"
# The paths whose headers are checked as Pages would send them: the app's page
# (at /, as /index.html, and as a route's page), the manifest, a hashed asset,
# and the sandbox host page at both its addresses.
APP_PAGES = ("/", "/index.html", "/threads/1")
ASSET_PATH = "/assets/test.js"
# The boot loader's guard (public/boot-guard.js): not hashed, and it must match the main.tsx the page names (the call
# that turns it off, its key and its markup), so it is never stored, as the hub serves it (front.rs).
BOOT_GUARD = "/boot-guard.js"
# The secret intake form (secret-form/SecretForm.tsx), the app's page at an address of its own: a path under each of its two
# rules, and the rule.
SECRET_PATHS = {"/secret": "/secret", "/secret/one": "/secret/*"}
# The pages that may ask a person for nothing, each with the rule that says so.
ASK_NOTHING = {**{page: page for page in SANDBOX_PATHS + DRAW_PATHS + BOUNCE_PATHS}, **SECRET_PATHS}
NEVER_STORED = ("/", "/index.html", "/site.webmanifest", BOOT_GUARD) + SANDBOX_PATHS + DRAW_PATHS + BOUNCE_PATHS
CHECKED = APP_PAGES + ("/site.webmanifest", ASSET_PATH, BOOT_GUARD) + SANDBOX_PATHS + DRAW_PATHS + BOUNCE_PATHS + LINK_PATHS

# The secret intake form's own project (pill/client/app/vite.secrets.config.ts,
# secrets/public/_headers), whose link's key is in the address: held to exactly
# this, on every page and at every address, so a change to its _headers is a
# change here too.
SECRETS_PROJECT = "pill-secrets"
SECRETS_HOST = "secrets.pill.link"
SECRETS_CSP = (
    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; "
    "connect-src https: wss: http://localhost:* http://127.0.0.1:* ws://localhost:* ws://127.0.0.1:*; worker-src 'none'; "
    "manifest-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
)
SECRETS_HEADERS = {
    "strict-transport-security": "max-age=31536000; includeSubDomains",
    "x-content-type-options": "nosniff",
    "referrer-policy": "no-referrer",
    "x-frame-options": "DENY",
    "cross-origin-opener-policy": "same-origin",
    "x-robots-tag": "noindex",
}
# What Pages adds to every answer unless a rule takes it off: any site's script
# could read the page. Asked of this checkout alone, not of a release
# (FLOOR_SECRETS): one still to come may be cut from a commit whose _headers does
# not take it off yet, as v1.0.2's does not.
PAGES_CORS = {"access-control-allow-origin": "*"}
SECRETS_PERMISSIONS = {"camera": "()", "geolocation": "()", "microphone": "()", "payment": "()", "usb": "()"}
# Its page: at /, as /index.html, and at a hub's id, which Pages answers with it.
SECRETS_PAGES = ("/", "/index.html", "/" + "a" * 32)
# All it is made of, but for what Pages or this script reads.
SECRETS_FILES = re.compile(r"index\.html|favicon\.svg|fonts/[^/]+|assets/[^/]+")
# secret-bundle.test.mjs's own words: what would keep something on the device,
# what is the app's alone, and what the form is not without.
SECRETS_NEVER = (
    "localStorage", "sessionStorage", "indexedDB", "serviceWorker", "new Worker(", "IdbDisk",
    "Pill-E", "pill.hub", "Search settings", "class Engine", "MultiLine",
)
SECRETS_HOLDS = ("secret_intake", "cc-number", "otpauth")
# In bytes, and that test's own limits too: it reads these two lines, and says what the form's scripts weigh. The
# first is for the page's own scripts, the second for those and one language's words: a page fetches no other's.
SECRETS_SCRIPT_MOST = 215_000
SECRETS_I18N_SCRIPT_MOST = 225_000
# One language's words, as vite.secrets.config.ts names their chunk: `secretForm-<locale>-<hash>.js`. The locale is
# matched as a language tag is written, since a hash may hold a `-` too.
SECRETS_LOCALE_CHUNK = re.compile(r"assets/secretForm-([a-z]{2,3}(?:-[A-Z][a-z]{3})?(?:-(?:[A-Z]{2}|\d{3}))?)-[^/]+\.m?js", re.ASCII)

# The floor under every release's build (`--source`), whatever its commit: what
# no release may ever be without. Apart from the rules above on purpose. Those
# follow this checkout's sources and grow with them; a release is cut from a
# commit the default branch has since moved past, so one that was right when it
# was tagged must not be refused by a rule made after it. Raise one of these
# only when no release still to come, or to go back to, is below it.
FLOOR_HSTS = 31_536_000
FLOOR_HEADERS = {"x-content-type-options": ("nosniff",), "referrer-policy": ("no-referrer",)}
FLOOR_APP = {
    "headers": {**FLOOR_HEADERS, "x-frame-options": ("SAMEORIGIN", "DENY")},
    # Each directive there, with no source but these.
    "csp": {
        "default-src": {"'self'", "'none'"},
        "script-src": {"'self'", "'wasm-unsafe-eval'", "'none'"},
        "object-src": {"'none'"},
        "base-uri": {"'none'"},
        "frame-ancestors": {"'self'", "'none'"},
    },
    "permissions": {"camera": ("(self)", "()"), "geolocation": ("()",), "microphone": ("(self)", "()")},
}
FLOOR_SECRETS = {
    "headers": {**FLOOR_HEADERS, "x-frame-options": ("DENY",), "x-robots-tag": ("noindex",)},
    "csp": {
        "default-src": {"'none'"},
        "script-src": {"'self'", "'none'"},
        **{directive: {"'none'"} for directive in ("worker-src", "object-src", "base-uri", "form-action", "frame-ancestors")},
    },
    "permissions": {"camera": ("()",), "geolocation": ("()",), "microphone": ("()",)},
}
# The app's two pages with a policy of their own, where a release has them. The
# sandbox host page never keeps the app's origin, and loads nothing from the
# network, whichever directive would let it: its policy names no directive but
# these (hold_csp's `only`), so one it gains is added here too. The sign-in
# return page runs nothing but the script it holds (its hash is added). None
# among a directive's sources: it may be left out, another here then standing in
# for it.
FLOOR_SANDBOX = {
    "sandbox": {"allow-scripts", "allow-forms"},
    "frame-ancestors": {"'self'", "'none'"},
    **{directive: {"'unsafe-inline'", "'none'"} for directive in ("script-src", "style-src")},
    **{directive: {"data:", "blob:", "'none'"} for directive in ("img-src", "font-src", "media-src")},
    **{directive: {"'none'"} for directive in ("default-src", "connect-src", "frame-src", "object-src", "base-uri", "form-action")},
    **{directive: {"'none'", None} for directive in ("style-src-elem", "worker-src", "child-src", "manifest-src")},
}
FLOOR_BOUNCE = {directive: {"'none'"} for directive in ("default-src", "base-uri", "form-action", "frame-ancestors")}
FLOOR_SECRETS_NEVER = (
    "localStorage", "sessionStorage", "indexedDB", "serviceWorker", "new Worker(", "IdbDisk",
    "Pill-E", "pill.hub", "Search settings", "class Engine", "MultiLine",
)

# The two sites: where each is served, the folder it is built into, and how. A
# project of any other name is the app's, for a trial of it.
APP_SITE = {"host": APP_HOST, "dist": "dist", "build": "npm --prefix pill/client/app run build"}
SITES = {
    "pill-app": APP_SITE,
    SECRETS_PROJECT: {"host": SECRETS_HOST, "dist": "dist-secrets", "build": "npm --prefix pill/client/app run build:secrets"},
}
# Cloudflare refuses urllib's own name (403).
USER_AGENT = "pill-deploy-app-pages"


class DeployError(Exception):
    """Why the deploy stopped, in one line; never carries the token."""


def fail(why):
    sys.exit(f"deploy-app-pages: {why}")


def rule_path(line):
    """A path line as Pages keeps it (validateUrl, then its wildcard check), or
    why it is refused: (path, None) or (None, why)."""
    host = HOST_RULE.match(line)
    if host:
        if HOST_PORT.match(host["host"]):
            return None, "names a port (Pages refuses it)"
        path = "/" + host["path"]
    elif line.startswith("/"):
        path = line
    else:
        return None, "is neither `/…` nor `https://host/…` (Pages refuses it)"
    if URL_REWRITTEN.search(path):
        return None, "is a path Pages would read as another (a query, fragment, `.` or `..` segment, `//`, `%`, or a character it escapes): write it as it is served"
    kept = f"https://{host['host']}{path}" if host else path
    if kept.count("*") > 1:
        return None, "holds more than one `*` (Pages refuses it)"
    if "*" in kept and re.search(r":splat(?!\w)", kept, re.ASCII):
        return None, "holds both `*` and `:splat` (Pages refuses it)"
    return kept, None


def rule_regex(pattern):
    """The regex Pages matches a rule with (generateRuleRegExp), or None when
    its own fails to compile (a placeholder named twice): Pages then never
    matches the rule."""
    rx = "(?P<splat>.*)".join(REGEX_SPECIAL.sub(lambda m: "\\" + m.group(0), part) for part in pattern.split("*"))
    # A placeholder in the host (after https://, before the first /) stands for
    # one label; each is replaced everywhere it is written, as Pages does. Where
    # it sits is read from the pattern as escaped, never from `rx` as rewritten
    # (whose first host group already holds a `/`), as Pages' lookbehind does.
    if rx.startswith(ESCAPED_HTTPS):
        orig = rx
        for m in list(HOST_PLACEHOLDER.finditer(orig)):
            if m.start() >= len(ESCAPED_HTTPS) and "/" not in orig[len(ESCAPED_HTTPS):m.start()]:
                rx = rx.replace(m.group(0), f"(?P<{m.group(1)}>[^/.]+)")
    for m in list(PLACEHOLDER.finditer(rx)):
        rx = rx.replace(m.group(0), f"(?P<{m.group(1)}>[^/]+)")
    try:
        return re.compile("^" + rx + r"\Z")
    except re.error:
        return None


def parse_headers(text):
    """_headers as Pages parses and keeps it: its rules in the order Pages
    matches them, each {"path", "line", "set": [(lowercased name, value)],
    "unset": [lowercased name], "rx"}, and what Pages drops or a reader would
    misread, each said as why.

    A path named twice keeps only its last rule, at the first one's place
    (constructHeaders: `rules[path] = rule`, nothing merged), so the earlier
    rule's headers are never sent: modelled, and refused as well."""
    parsed, dropped, rule, skipping = [], [], None, False
    lines = text.split("\n")
    for n, raw in enumerate(lines, 1):
        line = raw.strip(JS_SPACE)
        if not line or line.startswith("#"):
            continue
        # JavaScript's length: UTF-16 code units, so an emoji counts two.
        if len(line.encode("utf-16-le")) // 2 > HEADERS_LINE_MOST:
            dropped.append(f"line {n} is over {HEADERS_LINE_MOST} characters (UTF-16 code units; Pages drops it)")
            continue
        if PATH_LINE.match(line):
            skipping = False
            # Counted as Pages counts: the rules before the one still being read.
            if len([r for r in parsed if r is not rule and (r["set"] or r["unset"])]) >= HEADERS_RULES_MOST:
                dropped.append(f"line {n}: over {HEADERS_RULES_MOST} rules (Pages drops this line and every one after it)")
                break
            path, why = rule_path(line)
            if why:
                dropped.append(f"line {n}: {line!r} {why}; the headers under it are skipped")
                rule, skipping = None, True
                continue
            rule = {"path": path, "line": n, "set": [], "unset": []}
            parsed.append(rule)
            continue
        if skipping:
            continue
        if ":" not in line:
            if rule is not None and line.startswith(UNSET):
                # The name as written after `! `: Pages trims nothing more and
                # checks nothing, and workerd throws on one that is no token.
                name = line[len(UNSET):]
                if HEADER_NAME.fullmatch(name):
                    rule["unset"].append(name.lower())
                else:
                    dropped.append(f"line {n}: {line!r} takes off {name!r}, which is no header name (Pages fails every request the rule matches; write `! Name`, one space)")
            elif rule is None:
                dropped.append(f"line {n}: {line!r} comes before any path (Pages drops it)")
            else:
                dropped.append(f"line {n}: {line!r} is neither `Name: value` nor `! Name` (Pages drops it; a detach needs the space)")
            continue
        name, value = (part.strip(JS_SPACE) for part in line.split(":", 1))
        if rule is None:
            dropped.append(f"line {n}: {line!r} comes before any path (Pages drops it)")
        elif not name or " " in name or not value:
            dropped.append(f"line {n}: {line!r} is not a header Pages takes (Pages drops it)")
        elif not HEADER_NAME.fullmatch(name) or HEADER_VALUE_BAD.search(value):
            dropped.append(f"line {n}: {line!r} is no header workerd takes (Pages fails every request the rule matches)")
        else:
            rule["set"].append((name.lower(), value))
    kept = {}
    for r in parsed:
        if not r["set"] and not r["unset"]:
            dropped.append(f"line {r['line']}: {r['path']} says no header (Pages drops it)")
            continue
        was = kept.get(r["path"])
        if was is not None:
            dropped.append(f"line {r['line']}: {r['path']} is named again (first at line {was['first']}): Pages keeps only its last rule, so line {was['line']}'s headers are never sent; say them in one rule")
            r["first"] = was["first"]
        else:
            r["first"] = r["line"]
        r["rx"] = rule_regex(r["path"])
        if r["rx"] is None:
            dropped.append(f"line {r['line']}: {r['path']} is a pattern Pages can't compile (a placeholder named twice), so it never matches")
        kept[r["path"]] = r
    return list(kept.values()), dropped


def path_matches(rule, host, path):
    """Whether a rule matches `path` at `host`, as Pages matches it: a host
    rule against `https://<host><path>`, any other against the path alone."""
    if rule["rx"] is None:
        return False
    return rule["rx"].match(f"https://{host}{path}" if rule["path"].startswith("https://") else path) is not None


def served_headers(rules, host, path, default=()):
    """The headers Pages sends for `path` at `host` from _headers: every rule
    that matches, in the order kept, takes off its `! ` names, then adds its
    own (a header said again is joined to what is there with a comma). With
    `default`, over the headers Pages would send of itself: the first rule to
    say one replaces it (workers-sdk's attachHeaders), and only then is it joined."""
    out, said = dict(default), set()
    for r in rules:
        if not path_matches(r, host, path):
            continue
        for name in r["unset"]:
            out.pop(name, None)
        for name, value in r["set"]:
            out[name] = f"{out[name]}, {value}" if name in out and name in said else value
            said.add(name)
    return out


def taken_off(rules, host, path):
    """The headers Pages must not send for `path` at `host`: each a rule that
    matches takes off (`! Name`) and none sets again."""
    off = {name for r in rules if path_matches(r, host, path) for name in r["unset"]}
    return sorted(off - served_headers(rules, host, path).keys())


def parse_csp(csp, where, wrong):
    """A policy as {directive: [sources]}, each fault said in `wrong`."""
    policy = {}
    # A comma starts a second policy, whose directives the checks would never see.
    if "," in csp:
        wrong.append(f"_headers {where}: the CSP holds a comma (browsers read a second policy)")
    for part in csp.split(";"):
        words = part.split()
        if not words:
            continue
        directive = words[0].lower()
        # A browser keeps a directive's first statement and ignores the rest.
        if directive in policy:
            wrong.append(f"_headers {where}: the CSP names {directive} more than once (browsers keep only the first)")
            continue
        policy[directive] = words[1:]
    return policy


def parse_permissions(value):
    """A Permissions-Policy as {feature: allowlist}. Two of one feature, or one that is not `name=list`, is None: a
    browser would hold the page to the last, or drop the whole header."""
    got = {}
    for part in value.split(","):
        name, eq, allowed = part.strip().partition("=")
        if not eq or not name or name in got:
            return None
        got[name] = allowed.strip()
    return got


def norm_csp(csp):
    """A policy as its directives, each its words, for comparing two as a browser reads them."""
    return [[w.lower() if i == 0 else w for i, w in enumerate(part.split())] for part in csp.split(";") if part.split()]


def bounce_csp(root, wrong):
    """The policy the sign-in return page needs: its one <script> and its one
    <style> by the hashes of what dist/ holds. None, said in `wrong`, when the
    page is missing or is not one script and one style."""
    path = os.path.join(root, BOUNCE_FILE)
    try:
        # newline="": hashed as the browser hashes it, no line end rewritten.
        with open(path, encoding="utf-8", newline="") as f:
            page = f.read()
    except FileNotFoundError:
        wrong.append(f"{BOUNCE_FILE} is missing (pill/client/app/public/oauth/callback.html): a sign-in would come back to the app's own page, its code in the address")
        return None
    except (OSError, UnicodeDecodeError) as e:
        wrong.append(f"{BOUNCE_FILE} can't be read as UTF-8 text ({type(e).__name__})")
        return None
    hashes = {}
    for tag in ("script", "style"):
        held = re.findall(rf"<{tag}>(.*?)</{tag}>", page, re.DOTALL)
        if len(held) != 1 or len(re.findall(rf"<{tag}\b", page, re.IGNORECASE)) != 1:
            wrong.append(f"{BOUNCE_FILE} does not hold exactly one plain <{tag}>")
            return None
        hashes[tag] = base64.b64encode(hashlib.sha256(held[0].encode()).digest()).decode()
    if INLINE_HANDLER.search(page):
        wrong.append(f"{BOUNCE_FILE} holds an inline handler (on…=), which its policy never runs")
    return BOUNCE_CSP.format(**hashes)


def link_files(root, wrong):
    """What is wrong with the two files that give the sign-in return page's
    link to the phone apps, each said in `wrong`, and any other beside them."""
    for rel in files_in(root):
        if rel.startswith(WELL_KNOWN + "/") and rel not in (APPLE_FILE, ANDROID_FILE):
            wrong.append(f"{rel}: not one of the two files published under {WELL_KNOWN}/")
    held = {}
    for rel in (APPLE_FILE, ANDROID_FILE):
        try:
            with open(os.path.join(root, rel), encoding="utf-8") as f:
                held[rel] = json.load(f)
        except FileNotFoundError:
            wrong.append(f"{rel} is missing (pill/client/app/public/{rel}): a sign-in would come back to the browser, never to the app that waits for it")
        except (OSError, ValueError) as e:
            wrong.append(f"{rel} can't be read as JSON ({type(e).__name__})")
    apple = held.get(APPLE_FILE)
    if apple is not None:
        try:
            details = apple["applinks"]["details"]
            claims = [(d["appIDs"], [{k: v for k, v in c.items() if k != "comment"} for c in d["components"]], set(d)) for d in details]
            exact = claims == [([APPLE_APP], [{"/": BOUNCE_PATHS[1]}], {"appIDs", "components"})] and apple["webcredentials"] == {"apps": [APPLE_APP]} and set(apple) == {"applinks", "webcredentials"}
        except (AttributeError, KeyError, TypeError):
            exact = False
        if not exact:
            wrong.append(f"{APPLE_FILE} does not give {BOUNCE_PATHS[1]}, and it alone, to {APPLE_APP}, and it alone (applinks and webcredentials)")
    android = held.get(ANDROID_FILE)
    if android is not None:
        try:
            exact = len(android) == 1 and android[0]["relation"] == ["delegate_permission/common.handle_all_urls"]
            target = android[0]["target"]
            exact = exact and (target["namespace"], target["package_name"]) == ("android_app", ANDROID_APP)
            certs = target["sha256_cert_fingerprints"]
            exact = exact and len(certs) == len(ANDROID_CERTS) and set(certs) == ANDROID_CERTS
        except (AttributeError, IndexError, KeyError, TypeError):
            exact = False
        if not exact:
            wrong.append(f"{ANDROID_FILE} does not name {ANDROID_APP} alone, by exactly the certificates it is signed with")


def read_index(root, build, wrong):
    """dist/index.html as text, and the /assets/ files it names, each checked to
    be there; (None, []) when there is no page to read."""
    index = os.path.join(root, "index.html")
    if not os.path.isfile(index):
        wrong.append(f"{index} is missing: build the app first ({build})")
        return None, []
    try:
        with open(index, encoding="utf-8") as f:
            html = f.read()
    except (OSError, UnicodeDecodeError) as e:
        wrong.append(f"{index} can't be read as UTF-8 text ({type(e).__name__})")
        return None, []
    named = entry_assets(html)
    if not any(n.endswith(".js") for n in named):
        wrong.append("index.html names no /assets/*.js: not a Vite build")
    for n in named:
        # Read from under dist/, and never from beside it.
        if "\\" in n or not {"", ".", ".."}.isdisjoint(n.split("/")[1:]):
            wrong.append(f"index.html names {n}, which is no plain path under /assets/")
        elif not os.path.isfile(os.path.join(root, n.lstrip("/"))):
            wrong.append(f"index.html names {n}, which is not in dist/")
    return html, named


def entry_assets(html):
    """The /assets/ files a page names, each once, in order of name."""
    return sorted(set(re.findall(r'(?:src|href)="(/assets/[^"?#]+)"', html)))


def check_tree(root, well_known, wrong):
    """What dist/ may not hold whichever site it is: a link, a dotfile (but
    `.well-known/`, where `well_known`: what is in it is link_files' to say, or
    as_source's of a release), Functions, or a 404.html."""
    for dirpath, dirnames, filenames in os.walk(root):
        for name in dirnames + filenames:
            full = os.path.join(dirpath, name)
            rel = os.path.relpath(full, root)
            if os.path.islink(full):
                wrong.append(f"{rel} is a symlink: refused, so nothing outside dist/ is published")
            elif name.startswith(".") and name not in SKIP_NAMES and not (well_known and rel == WELL_KNOWN):
                wrong.append(f"{rel}: a dotfile, refused")
            elif rel in ("_worker.js", "_routes.json"):
                wrong.append(f"{rel}: Pages Functions are not deployed by this script")
        if "404.html" in filenames:
            wrong.append(f"{os.path.relpath(os.path.join(dirpath, '404.html'), root)}: Pages would serve it for unknown paths instead of index.html")


def read_rules(root, source, wrong):
    """dist/_headers as Pages keeps it, what Pages would drop said in `wrong`;
    None when there is no such file."""
    headers = os.path.join(root, "_headers")
    if not os.path.isfile(headers):
        wrong.append(f"_headers is missing ({source})")
        return None
    try:
        # newline="": split on "\n" alone, as Pages does (a lone "\r" ends no line).
        with open(headers, encoding="utf-8", newline="") as f:
            rules, dropped = parse_headers(f.read())
    except (OSError, UnicodeDecodeError) as e:
        rules, dropped = [], []
        wrong.append(f"_headers can't be read as UTF-8 text ({type(e).__name__})")
    wrong.extend(f"_headers {why}" for why in dropped)
    return rules


def check_page(html, wrong):
    """Nothing inline in the page: neither site's policy runs it."""
    if INLINE_SCRIPT.search(html):
        wrong.append("index.html holds an inline <script>, which the app's policy (script-src 'self') never runs")
    if INLINE_HANDLER.search(html):
        wrong.append("index.html holds an inline handler (on…=), which the app's policy never runs")


def check_sizes(root, wrong):
    """Pages' own limits."""
    count = 0
    for dirpath, _, filenames in os.walk(root):
        for name in filenames:
            count += 1
            full = os.path.join(dirpath, name)
            # A link is refused above; a broken one has no size to read.
            if os.path.islink(full):
                continue
            if os.path.getsize(full) > FILE_MOST:
                wrong.append(f"{os.path.relpath(full, root)} is over Pages' 25 MiB a file")
    if count > FILES_MOST:
        wrong.append(f"{count} files: over Pages' {FILES_MOST} a deployment")


def files_in(root):
    """Every file under `root` that is no link, by its path from there, in order."""
    found = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in SKIP_NAMES]
        found += [os.path.relpath(os.path.join(dirpath, name), root).replace(os.sep, "/") for name in filenames
                  if name not in SKIP_NAMES and not os.path.islink(os.path.join(dirpath, name))]
    return sorted(found)


def scripts_of(root):
    """Every script under `root` as one text, and the size of each in bytes, by its path."""
    texts, sizes = [], {}
    for rel in files_in(root):
        if rel.endswith((".js", ".mjs")):
            with open(os.path.join(root, rel), "rb") as f:
                raw = f.read()
            sizes[rel] = len(raw)
            texts.append(raw.decode("utf-8", "replace"))
    return "\n".join(texts), sizes


def secrets_weight(sizes, named):
    """What the secret form's scripts weigh, in bytes: the page's own, and each
    language's words by its locale. A chunk of words the page itself names
    (`named`) is fetched whatever is spoken, so it is the page's own."""
    own, words = 0, {}
    for rel, size in sizes.items():
        chunk = None if f"/{rel}" in named else SECRETS_LOCALE_CHUNK.fullmatch(rel)
        if chunk:
            words[chunk[1]] = words.get(chunk[1], 0) + size
        else:
            own += size
    return own, words


def hosts_of(project):
    """Every address a deployment is served at: the domain, the project's own,
    and a deployment's or a preview's."""
    return (SITES.get(project, APP_SITE)["host"], f"{project}.pages.dev", f"f00dcafe.{project}.pages.dev")


def check_secrets(root, project=SECRETS_PROJECT):
    """Everything wrong with dist-secrets/ for https://secrets.pill.link, as
    lines; none when it can go."""
    wrong = []
    html, named = read_index(root, SITES[SECRETS_PROJECT]["build"], wrong)
    if html is None:
        return wrong
    check_tree(root, False, wrong)
    for rel in files_in(root):
        if rel not in ("_headers", STAMP) and not SECRETS_FILES.fullmatch(rel):
            wrong.append(f"{rel} is no file of the secret form's (its page, favicon.svg, fonts/ and assets/ alone)")
    script, sizes = scripts_of(root)
    for word in SECRETS_NEVER:
        if word in script:
            wrong.append(f"the secret form's scripts hold {word!r}: the app's code, or something kept on the device")
    for word in SECRETS_HOLDS:
        if word not in script:
            wrong.append(f"the secret form's scripts lack {word!r}: not the secret form")
    own, words = secrets_weight(sizes, named)
    if own >= SECRETS_SCRIPT_MOST:
        wrong.append(f"the secret form's scripts are {own} bytes, not under {SECRETS_SCRIPT_MOST}: more than the form is in them")
    for locale, size in sorted(words.items()):
        if own + size >= SECRETS_I18N_SCRIPT_MOST:
            wrong.append(f"the secret form's scripts with its {locale} words are {own + size} bytes, not under {SECRETS_I18N_SCRIPT_MOST}")
    if not re.search(r'<meta name="referrer" content="no-referrer"', html):
        wrong.append('index.html lacks <meta name="referrer" content="no-referrer">')
    rules = read_rules(root, "pill/client/app/secrets/public/_headers", wrong)
    if rules is not None:
        for host in hosts_of(project):
            at = (lambda page: page) if host == SECRETS_HOST else (lambda page, host=host: f"https://{host}{page}")
            for page in SECRETS_PAGES + (ASSET_PATH,):
                got = served_headers(rules, host, page, PAGES_CORS)
                for name in PAGES_CORS:
                    if name in got:
                        wrong.append(f"_headers {at(page)}: {name} is {got[name]!r}, not taken off (`! Access-Control-Allow-Origin`): Pages lets any site's script read the page")
                for name, value in SECRETS_HEADERS.items():
                    if got.get(name) != value:
                        wrong.append(f"_headers {at(page)}: {name} is {got.get(name)!r}, not {value!r}")
                csp = got.get("content-security-policy", "")
                parse_csp(csp, at(page), wrong)
                if norm_csp(csp) != norm_csp(SECRETS_CSP):
                    wrong.append(f"_headers {at(page)}: the CSP is {csp!r}, not exactly {SECRETS_CSP!r}")
                said = got.get("permissions-policy", "")
                if parse_permissions(said) != SECRETS_PERMISSIONS:
                    wrong.append(f"_headers {at(page)}: Permissions-Policy is {said!r}, not {', '.join(f'{k}={v}' for k, v in SECRETS_PERMISSIONS.items())}")
                cached = got.get("cache-control", "")
                if page == ASSET_PATH:
                    if "immutable" not in cached or "no-store" in cached:
                        wrong.append(f"_headers: {at(page)} (/assets/*) is not cached as immutable")
                elif "no-store" not in cached:
                    wrong.append(f"_headers: {at(page)} may be stored (its Cache-Control lacks no-store)")
    check_page(html, wrong)
    check_sizes(root, wrong)
    return wrong


def as_source(root, source, secrets, wrong):
    """dist/ against `source`, the site's public/ folder at the release's commit:
    a build copies it whole, so every file of it is in dist/ as it is there, and
    beside them dist/ holds only what a build makes."""
    if not os.path.isfile(os.path.join(source, "_headers")):
        wrong.append(f"{source} has no _headers: not the site's public/ folder")
        return
    held = set()
    for dirpath, dirnames, filenames in os.walk(source):
        for name in dirnames + filenames:
            if os.path.islink(os.path.join(dirpath, name)):
                wrong.append(f"{os.path.relpath(os.path.join(dirpath, name), source)} is a symlink in the release's source: refused")
    for rel in files_in(source):
        held.add(rel)
        built = os.path.join(root, rel)
        if not os.path.isfile(built) or os.path.islink(built):
            wrong.append(f"{rel} is in the release's source and not in dist/")
            continue
        with open(os.path.join(source, rel), "rb") as a, open(built, "rb") as b:
            if a.read() != b.read():
                wrong.append(f"{rel} is not as the release's source has it")
    for rel in files_in(root):
        if rel in held or rel in ("index.html", STAMP) or rel.startswith("assets/"):
            continue
        # The app's build writes its What's New beside its page.
        if secrets or "/" in rel or rel in SPECIAL or not rel.endswith(".json"):
            wrong.append(f"{rel} is not in the release's source, and nothing the build makes")


def hold_csp(csp, floor, where, wrong, only=False):
    """A policy against its floor: each directive there (or left out, where None
    is among its sources), with no source but its own; and, with `only`, no
    directive the floor does not name."""
    policy = parse_csp(csp, where, wrong)
    for directive, may in floor.items():
        have = policy.get(directive)
        # A hash is compared as written; keywords and schemes in any case.
        over = None if have is None else [w for w in have if w not in may and w.lower() not in may]
        if over or (have is None and None not in may):
            wrong.append(f"_headers {where}: the CSP's {directive} is {'missing' if have is None else ' '.join(have)!r}: every release's holds {' or '.join(sorted(w for w in may if w)) or 'nothing'} alone")
    for directive, what in SCRIPT_OVERRIDES.items():
        if directive in policy:
            wrong.append(f"_headers {where}: the CSP names {directive}, which takes script-src's place for {what}")
    for directive in policy if only else ():
        if directive not in floor and directive not in SCRIPT_OVERRIDES:
            wrong.append(f"_headers {where}: the CSP names {directive}, which no release's does")


def check_release(root, project, source):
    """Everything wrong with the build of a release, as lines; none when it can
    go: it is its own source's (`source`), and nothing is below the floor."""
    secrets = project == SECRETS_PROJECT
    floor = FLOOR_SECRETS if secrets else FLOOR_APP
    wrong = []
    html, _ = read_index(root, SITES.get(project, APP_SITE)["build"], wrong)
    if html is None:
        return wrong
    check_tree(root, not secrets, wrong)
    as_source(root, source, secrets, wrong)
    if secrets:
        script, _ = scripts_of(root)
        for word in FLOOR_SECRETS_NEVER:
            if word in script:
                wrong.append(f"the secret form's scripts hold {word!r}: the app's code, or something kept on the device")
    pages, own = (SECRETS_PAGES if secrets else APP_PAGES), {}
    if not secrets and os.path.isfile(os.path.join(root, SANDBOX_FILE)):
        own.update(dict.fromkeys(SANDBOX_PATHS, FLOOR_SANDBOX))
    if not secrets and os.path.isfile(os.path.join(root, DRAW_FILE)):
        own.update(dict.fromkeys(DRAW_PATHS, FLOOR_SANDBOX))
    if not secrets and os.path.isfile(os.path.join(root, BOUNCE_FILE)):
        with open(os.path.join(root, BOUNCE_FILE), encoding="utf-8", errors="replace", newline="") as f:
            held = re.findall(r"<script>(.*?)</script>", f.read(), re.DOTALL)
        hashes = {f"'sha256-{base64.b64encode(hashlib.sha256(text.encode()).digest()).decode()}'" for text in held}
        own.update(dict.fromkeys(BOUNCE_PATHS, {**FLOOR_BOUNCE, "script-src": hashes | {"'none'"}}))
    # A sign-in's one-time code is in the return page's address; the app's routes are its page by another name.
    never_stored = pages if secrets else ("/", "/index.html", *(page for page in BOUNCE_PATHS if page in own))
    rules = read_rules(root, "in the release's build", wrong)
    for host in hosts_of(project) if rules is not None else ():
        at = (lambda page: page) if host == hosts_of(project)[0] else (lambda page, host=host: f"https://{host}{page}")
        for page in (*pages, *own):
            got = served_headers(rules, host, page)
            age = re.search(r"(?:^|[;\s])max-age=(\d+)", got.get("strict-transport-security", ""))
            if not age or int(age.group(1)) < FLOOR_HSTS:
                wrong.append(f"_headers {at(page)}: strict-transport-security is {got.get('strict-transport-security')!r}, under {FLOOR_HSTS} seconds")
            for name, may in floor["headers"].items():
                if got.get(name) not in may:
                    wrong.append(f"_headers {at(page)}: {name} is {got.get(name)!r}, not {' or '.join(may)}")
            hold_csp(got.get("content-security-policy", ""), own.get(page, floor["csp"]), at(page), wrong, only=page in SANDBOX_PATHS + DRAW_PATHS)
            if page in never_stored and "no-store" not in got.get("cache-control", ""):
                wrong.append(f"_headers: {at(page)} may be stored (its Cache-Control lacks no-store)")
            if page in pages:
                asks = parse_permissions(got.get("permissions-policy", "")) or {}
                for feature, may in floor["permissions"].items():
                    if asks.get(feature) not in may:
                        wrong.append(f"_headers {at(page)}: Permissions-Policy gives {feature} {asks.get(feature)!r}, not {' or '.join(may)}")
    check_page(html, wrong)
    check_sizes(root, wrong)
    return wrong


def check(root, project="pill-app", source=None):
    """Everything wrong with dist/ for Pages, as lines; none when it can go.
    Its headers are checked at each address the deployment is served at. With
    `source`, as a release's build (check_release); else as this checkout's."""
    if source is not None:
        return check_release(root, project, source)
    if project == SECRETS_PROJECT:
        return check_secrets(root, project)
    hosts = hosts_of(project)
    wrong = []
    html, _ = read_index(root, APP_SITE["build"], wrong)
    if html is None:
        return wrong
    if "/src/main.tsx" in html:
        wrong.append("index.html still loads /src/main.tsx: the source page, not the built one")
    check_tree(root, True, wrong)
    bounce = bounce_csp(root, wrong)
    link_files(root, wrong)
    rules = read_rules(root, "pill/client/app/public/_headers", wrong)
    if rules is not None:
        named = {r["path"]: r for r in rules}
        for host in hosts:
            # A path at app.pill.link is said as before; one at another address with it.
            at = (lambda page: page) if host == APP_HOST else (lambda page, host=host: f"https://{host}{page}")
            served = {page: served_headers(rules, host, page) for page in CHECKED + tuple(SECRET_PATHS)}
            for page in served:
                for name, value in REQUIRED.items():
                    if served[page].get(name) != value:
                        wrong.append(f"_headers {at(page)}: {name} is {served[page].get(name)!r}, not {value!r}")
            for page in APP_PAGES:
                got = served[page]
                csp = got.get("content-security-policy")
                if not csp:
                    wrong.append(f"_headers {at(page)}: no Content-Security-Policy (the app's page would run under none)")
                    continue
                policy = parse_csp(csp, at(page), wrong)
                script = policy.get("script-src")
                if script is None or [w.lower() for w in script] != list(SCRIPT_SRC):
                    said = "missing" if script is None else f'"{" ".join(script)}"'
                    wrong.append(f"_headers {at(page)}: the CSP's script-src is {said}, not exactly {' '.join(SCRIPT_SRC)} (the app runs no inline script; views and diagrams run theirs in /sandbox/frame.html)")
                for directive, what in SCRIPT_OVERRIDES.items():
                    if directive in policy:
                        wrong.append(f"_headers {at(page)}: the CSP names {directive}, which takes script-src's place for {what}; the app needs none")
                for directive, source in CSP_NEEDS.items():
                    if source not in policy.get(directive, []):
                        wrong.append(f"_headers {at(page)}: the CSP's {directive} lacks {source}")
                for directive, sources in CSP_EXACT.items():
                    # Keywords and schemes are case-insensitive in a CSP.
                    have = policy.get(directive)
                    if have is None or {w.lower() for w in have} != sources:
                        said = "missing" if have is None else f'"{" ".join(have)}"'
                        wrong.append(f"_headers {at(page)}: the CSP's {directive} is {said}, not exactly {' '.join(sorted(sources))}")
                said = got.get("permissions-policy", "")
                if parse_permissions(said) != APP_PERMISSIONS:
                    wrong.append(f"_headers {at(page)}: Permissions-Policy is {said!r}, not camera=(self) (the sign-in page's scan), geolocation=() and microphone=(self) (dictation)")
            for page, path in ASK_NOTHING.items():
                rule = named.get(path)
                if host == APP_HOST and (rule is None or "permissions-policy" not in rule["unset"]):
                    wrong.append(f"_headers: no {path} rule with `! Permissions-Policy` (Pages would send the app's camera and microphone beside its own)")
                said = served[page].get("permissions-policy", "")
                if parse_permissions(said) != NO_PERMISSIONS:
                    wrong.append(f"_headers {at(page)}: Permissions-Policy is {said!r}, not camera=(), geolocation=() and microphone=()")
            if "immutable" not in served[ASSET_PATH].get("cache-control", ""):
                wrong.append(f"_headers: {at(ASSET_PATH)} (/assets/*) is not cached as immutable")
            for page in NEVER_STORED:
                if "no-store" not in served[page].get("cache-control", ""):
                    wrong.append(f"_headers: {at(page)} may be stored (its Cache-Control lacks no-store)")
            for page in LINK_PATHS:
                if served[page].get("content-type") != "application/json":
                    wrong.append(f"_headers {at(page)}: content-type is {served[page].get('content-type')!r}, not 'application/json' (a phone reads it as nothing else)")
            for page in DRAW_PATHS:
                if served[page].get("document-isolation-policy") != DRAW_ISOLATION:
                    wrong.append(f"_headers {at(page)}: document-isolation-policy is {served[page].get('document-isolation-policy')!r}, not {DRAW_ISOLATION!r} (a file drawn there would hold up the Views beside it)")
            for page in SANDBOX_PATHS + DRAW_PATHS:
                if host == APP_HOST:
                    rule = named.get(page)
                    if rule is None:
                        wrong.append(f"_headers: no {page} rule (the sandbox host page would be served under the app's policy, and no view or diagram drawn)")
                    elif "content-security-policy" not in rule["unset"]:
                        wrong.append(f"_headers {page}: lacks `! Content-Security-Policy` (Pages would send the /* policy beside its own, and a browser hold the page to both)")
                got = served[page].get("content-security-policy")
                if not got:
                    wrong.append(f"_headers {at(page)}: no Content-Security-Policy (the sandbox host page would run unsandboxed, as the app's own origin)")
                    continue
                framed = parse_csp(got, at(page), wrong)
                if norm_csp(got) != norm_csp(SANDBOX_CSP):
                    wrong.append(f"_headers {at(page)}: the CSP is {got!r}, not exactly {SANDBOX_CSP!r}")
                # Said again on their own, so a change to SANDBOX_CSP never loses them unseen.
                if framed.get("sandbox") != ["allow-scripts", "allow-forms"]:
                    wrong.append(f"_headers {at(page)}: the CSP's sandbox is not exactly allow-scripts allow-forms (the page would keep the app's origin, or gain more than scripts and forms)")
                if framed.get("form-action") != ["'none'"]:
                    wrong.append(f"_headers {at(page)}: the CSP's form-action is not exactly 'none' (a view's form could send what it holds away)")
                if framed.get("frame-ancestors") != ["'self'"]:
                    wrong.append(f"_headers {at(page)}: the CSP's frame-ancestors is not exactly 'self'")
                if framed.get("connect-src") != ["'none'"]:
                    wrong.append(f"_headers {at(page)}: the CSP's connect-src is not exactly 'none'")
            for page in BOUNCE_PATHS:
                rule = named.get(page)
                if host == APP_HOST and (rule is None or "content-security-policy" not in rule["unset"]):
                    wrong.append(f"_headers: no {page} rule with `! Content-Security-Policy` (the sign-in return page would be held to the app's policy too, which runs no inline script)")
                got = served[page].get("content-security-policy", "")
                if bounce and norm_csp(got) != norm_csp(bounce):
                    wrong.append(f"_headers {at(page)}: the CSP is {got!r}, not exactly {bounce!r}")
                for name, value in BOUNCE_HEADERS.items():
                    if served[page].get(name) != value:
                        wrong.append(f"_headers {at(page)}: {name} is {served[page].get(name)!r}, not {value!r}")
    frame = os.path.join(root, SANDBOX_FILE)
    if not os.path.isfile(frame):
        wrong.append(f"{SANDBOX_FILE} is missing (pill/client/app/public/sandbox/frame.html): no view or diagram would be drawn")
    if not os.path.isfile(os.path.join(root, DRAW_FILE)):
        wrong.append(f"{DRAW_FILE} is missing (pill/client/app/public/sandbox/draw.html): the Library would draw no file in a process of its own")
    check_page(html, wrong)
    check_sizes(root, wrong)
    return wrong


def token(profile):
    """CLOUDFLARE_API_TOKEN when set (it wins over --profile), else the `cf --profile` OAuth token."""
    tok = os.environ.get("CLOUDFLARE_API_TOKEN")
    if tok:
        return tok
    try:
        who = subprocess.run(["cf", "--profile", profile, "auth", "whoami"], capture_output=True, text=True)
    except FileNotFoundError:
        raise DeployError("no CLOUDFLARE_API_TOKEN and no `cf` CLI on PATH to sign in with")
    if who.returncode != 0:
        raise DeployError(f"`cf --profile {profile} auth whoami` failed: {(who.stderr or who.stdout).strip()[-300:]}")
    path = os.path.expanduser(f"~/Library/Preferences/cloudflare/config/{profile}.json")
    try:
        with open(path) as f:
            return json.load(f)["oauth_token"]
    except (OSError, ValueError, KeyError) as e:
        raise DeployError(f"no OAuth token in {path} ({type(e).__name__})")


def call(method, url, auth, body=None, content_type="application/json"):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {auth}")
    if data is not None:
        req.add_header("Content-Type", content_type)
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            out = json.load(r)
    except urllib.error.HTTPError as e:
        raise DeployError(f"{method} {url} -> HTTP {e.code}: {e.read().decode(errors='replace')[:2000]}")
    except (urllib.error.URLError, http.client.HTTPException, OSError) as e:
        # Unreachable, timed out, reset, or cut off mid-answer (IncompleteRead).
        raise DeployError(f"{method} {url}: {type(e).__name__}: {getattr(e, 'reason', e)}")
    except ValueError:
        raise DeployError(f"{method} {url}: the answer is not JSON")
    if not out.get("success", True):
        raise DeployError(f"{method} {url} failed: {out.get('errors')}")
    return out.get("result")


def live(proj, auth, dep, most=300):
    """Follows a deployment until its last stage is a success, or says why not."""
    end = time.monotonic() + most
    while True:
        stage = dep.get("latest_stage") or {}
        name, status = stage.get("name"), stage.get("status")
        if status in ("failure", "canceled"):
            raise DeployError(f"deployment {dep['id']}: stage {name} {status}")
        if name == "deploy" and status == "success":
            return dep
        if time.monotonic() > end:
            raise DeployError(f"deployment {dep['id']}: still at {name} {status} after {most}s")
        time.sleep(3)
        dep = call("GET", f"{proj}/deployments/{dep['id']}", auth)


def collect(root):
    files = {}
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_NAMES)
        for name in sorted(filenames):
            if name in SKIP_NAMES:
                continue
            full = os.path.join(dirpath, name)
            if os.path.islink(full) or name.startswith("."):
                raise DeployError(f"{full}: symlinks and dotfiles are never published")
            rel = "/" + os.path.relpath(full, root).replace(os.sep, "/")
            if rel.lstrip("/") in SPECIAL or rel == f"/{STAMP}":
                continue
            with open(full, "rb") as f:
                raw = f.read()
            b64 = base64.b64encode(raw).decode()
            ext = os.path.splitext(name)[1]
            # Content-addressed like wrangler's keys (the base64 body and the extension, 32 hex characters), but
            # BLAKE2b-128 where wrangler uses BLAKE3, which the standard library lacks: Pages takes either as an
            # opaque key; only switching between the two tools uploads everything again.
            key = hashlib.blake2b((b64 + ext.lstrip(".")).encode(), digest_size=16).hexdigest()
            ctype = "application/json" if rel in LINK_PATHS else TYPES.get(ext.lower()) or mimetypes.guess_type(name)[0] or "application/octet-stream"
            files[rel] = {"key": key, "b64": b64, "type": ctype, "size": len(raw)}
    return files


def multipart(fields):
    boundary = uuid.uuid4().hex
    parts = []
    for name, value, filename in fields:
        disp = f'form-data; name="{name}"' + (f'; filename="{filename}"' if filename else "")
        parts.append(f"--{boundary}\r\nContent-Disposition: {disp}\r\n\r\n".encode() + value.encode() + b"\r\n")
    parts.append(f"--{boundary}--\r\n".encode())
    return b"".join(parts), f"multipart/form-data; boundary={boundary}"


def git(*args):
    try:
        return subprocess.run(["git", "-C", HERE, *args], check=True, capture_output=True, text=True).stdout.strip()
    except (subprocess.CalledProcessError, FileNotFoundError):
        return ""


def deploy(root, project, account, branch, profile):
    auth = token(profile)
    proj = f"{API}/accounts/{account}/pages/projects/{project}"
    jwt = call("GET", f"{proj}/upload-token", auth)["jwt"]

    files = collect(root)
    by_key = {f["key"]: f for f in files.values()}
    missing = call("POST", f"{API}/pages/assets/check-missing", jwt, {"hashes": list(by_key)}) or []
    bucket, size = [], 0

    def flush():
        if bucket:
            call("POST", f"{API}/pages/assets/upload", jwt, [
                {"key": f["key"], "value": f["b64"], "metadata": {"contentType": f["type"]}, "base64": True}
                for f in bucket])
            bucket.clear()

    for key in missing:
        f = by_key[key]
        if bucket and (size + len(f["b64"]) > BUCKET_BYTES or len(bucket) >= BUCKET_FILES):
            flush()
            size = 0
        bucket.append(f)
        size += len(f["b64"])
    flush()
    call("POST", f"{API}/pages/assets/upsert-hashes", jwt, {"hashes": list(by_key)})

    fields = [("manifest", json.dumps({p: f["key"] for p, f in files.items()}), None), ("branch", branch, None)]
    # Recorded under the commit the build says it was built from, never this checkout's.
    stamp = read_stamp(root) or {}
    sha = stamp.get("commit")
    if isinstance(sha, str) and re.fullmatch(r"[0-9a-f]{40}", sha):
        message = git("log", "-1", "--format=%s", sha)[:384]
        dirty = "false" if stamp.get("dirty") is False else "true"
        fields += [("commit_hash", sha, None), ("commit_message", message, None), ("commit_dirty", dirty, None)]
    for special in ("_headers", "_redirects"):
        p = os.path.join(root, special)
        if os.path.isfile(p):
            with open(p, encoding="utf-8") as f:
                fields.append((special, f.read(), special))
    body, ctype = multipart(fields)
    dep = call("POST", f"{proj}/deployments", auth, body, ctype)
    print(f"uploaded {len(missing)}/{len(files)} files; deployment {dep['id']} ({dep.get('environment')}) {dep.get('url')}")
    if branch == "main" and dep.get("environment") != "production":
        raise DeployError(f"deployment {dep['id']} went to {dep.get('environment')!r}, not production: "
                          f"set {project}'s production branch to main")
    live(proj, auth, dep)
    print(f"deployment {dep['id']} is live")


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """A site that answers with another address is not serving this dist/."""

    def redirect_request(self, *_):
        return None


def fetch(url):
    """(status, {lowercased name: value}, body) of a GET; a header said twice is
    joined by a comma, as served_headers says it. No redirect is followed."""
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        r = urllib.request.build_opener(NoRedirect).open(req, timeout=20)
    except urllib.error.HTTPError as e:
        r = e
    with r:
        names = {name.lower() for name in r.headers}
        return r.status, {name: ", ".join(r.headers.get_all(name)) for name in names}, r.read()


def not_live(root, project, origin):
    """What of this dist/ `origin` does not serve, as lines; none when it does.

    Every address asked for has a query of its own. Pages answers a file it does
    not have (yet) with index.html, under /assets/*'s `immutable`: asked for by
    its plain address a moment too soon, that answer could be kept at the edge,
    for every visitor, for a year. So the page is asked first, too, and its
    assets only once it is this dist/'s."""
    nonce = f"?deploy-check={uuid.uuid4().hex}"
    wrong = []
    rules = read_rules(root, "in the dist/ given", wrong)
    _, named = read_index(root, SITES.get(project, APP_SITE)["build"], wrong)
    if wrong:
        raise DeployError(f"{root} is no build to compare a site with: " + "; ".join(wrong))
    host = SITES.get(project, APP_SITE)["host"]

    def ask(path):
        try:
            status, got, body = fetch(f"{origin}{path}{nonce}")
        except (urllib.error.URLError, http.client.HTTPException, OSError) as e:
            wrong.append(f"{path}: {type(e).__name__}: {getattr(e, 'reason', e)}")
            return None
        if status != 200:
            wrong.append(f"{path}: HTTP {status}, not 200")
            return None
        for name, value in served_headers(rules, host, path).items():
            if got.get(name) != value:
                wrong.append(f"{path}: {name} is {got.get(name)!r}, not {value!r}")
        # By the build's own _headers: one from before a header was taken off is not asked about it.
        for name in taken_off(rules, host, path):
            if name in got:
                wrong.append(f"{path}: {name} is {got[name]!r}, and _headers takes it off")
        return got, body

    page = ask("/")
    if page is None:
        return wrong
    if "no-store" not in page[0].get("cache-control", ""):
        wrong.append(f"/: may be stored (Cache-Control is {page[0].get('cache-control')!r})")
    has = entry_assets(page[1].decode("utf-8", "replace"))
    if has != named:
        wrong.append(f"/: names {', '.join(has) or 'no asset'}, not this build's {', '.join(named)}")
    if wrong:
        return wrong
    for path in named:
        asset = ask(path)
        if asset is None:
            continue
        with open(os.path.join(root, path.lstrip("/")), "rb") as f:
            if hashlib.sha256(f.read()).digest() != hashlib.sha256(asset[1]).digest():
                wrong.append(f"{path}: not this build's bytes ({len(asset[1])} bytes of {asset[0].get('content-type')!r})")
    return wrong


def verify_live(root, project, origin, most, wait=5):
    """Asks `origin` until it serves this dist/, or says what it still does not after `most` seconds."""
    end = time.monotonic() + most
    while True:
        wrong = not_live(root, project, origin)
        if not wrong:
            return
        if time.monotonic() + wait > end:
            raise DeployError(f"{origin} does not serve this build after {most}s:\n  " + "\n  ".join(wrong))
        time.sleep(wait)


def not_built_from(root, commit):
    """Why dist/ is not a clean build of `commit`, or None."""
    stamp = read_stamp(root)
    if stamp is None:
        return f"it has no readable {STAMP}"
    if stamp.get("commit") != commit:
        return f"it says it was built from {str(stamp.get('commit'))[:48]!r}, not {commit}"
    if stamp.get("dirty") is not False:
        return f"it does not say it was built with no changes on top of {commit}"
    return None


def read_stamp(root):
    """dist/pill-build.json, or None when it is missing or unreadable."""
    try:
        with open(os.path.join(root, STAMP), encoding="utf-8") as f:
            got = json.load(f)
        return got if isinstance(got, dict) else None
    except (OSError, ValueError):
        return None


def unreleased(root):
    """Why this build should not go to production from here, or None: it must be a clean build of HEAD, on main."""
    stamp = read_stamp(root)
    if stamp is None:
        return f"dist/ has no readable {STAMP}: build it again"
    built = stamp.get("commit")
    if built is None or built == "":
        return "dist/ was built where git couldn't say its commit (not from a checkout, and no PILL_BUILD_COMMIT)"
    if not isinstance(built, str) or not re.fullmatch(r"[0-9a-f]{40}", built):
        return f"dist/ names {str(built)[:48]!r} as its commit, not a full commit"
    dirty = stamp.get("dirty")
    if dirty is True:
        return f"dist/ was built from {built[:9]} with uncommitted changes in pill/client or pill/docs"
    if dirty is not False:
        return f"dist/ was built from {built[:9]} without saying whether pill/client or pill/docs differed from it (PILL_BUILD_DIRTY)"
    head = git("rev-parse", "HEAD")
    if not head:
        return "git can't say which commit is checked out here"
    if built != head:
        return f"dist/ was built from {built[:9]}, but HEAD is {head[:9]}: build it again"
    on_main = subprocess.run(["git", "-C", HERE, "merge-base", "--is-ancestor", "HEAD", "main"], capture_output=True)
    if on_main.returncode != 0:
        return f"HEAD ({head[:9]}) is not on main"
    return None


def main():
    ap = argparse.ArgumentParser(description="Publish pill/client/app/dist to Cloudflare Pages (app.pill.link), or dist-secrets (secrets.pill.link).")
    ap.add_argument("--dist", help="the built site (default: the project's own folder under pill/client/app)")
    ap.add_argument("--check", action="store_true", help="check dist/ only; send nothing")
    ap.add_argument("--dry-run", action="store_true", help="check dist/ and print the manifest; send nothing")
    ap.add_argument("--built-from", metavar="COMMIT", help="refuse a dist/ that is not a clean build of this full commit")
    ap.add_argument("--source", metavar="DIR", help="dist/ is a release's: hold it to this, the site's public/ folder at the release's commit, and to every release's floor")
    ap.add_argument("--live", action="store_true", help="ask the published site whether it serves dist/; send nothing")
    ap.add_argument("--live-for", type=int, default=180, metavar="SECONDS", help="how long --live asks again (default 180)")
    ap.add_argument("--origin", help="where --live asks instead of the project's domain (the tests)")
    ap.add_argument("--force", action="store_true", help="publish to production a build that is not a clean build of HEAD on main")
    ap.add_argument("--project", default="pill-app")
    ap.add_argument("--account", default=os.environ.get("CLOUDFLARE_ACCOUNT_ID", ""))
    ap.add_argument("--branch", default="main")
    ap.add_argument("--profile", default="main")
    a = ap.parse_args()
    site = SITES.get(a.project, APP_SITE)
    root = os.path.abspath(a.dist or os.path.join(APP_DIR, site["dist"]))
    if a.live:
        # Of what is published: it was checked before it was.
        origin = (a.origin or f"https://{site['host']}").rstrip("/")
        try:
            verify_live(root, a.project, origin, a.live_for)
        except DeployError as e:
            fail(str(e))
        print(f"{origin} serves this build")
        return
    wrong = check(root, a.project, a.source)
    if wrong:
        fail(f"{root} is not ready for Pages:\n  " + "\n  ".join(wrong))
    if a.built_from is not None:
        if not re.fullmatch(r"[0-9a-f]{40}", a.built_from):
            fail(f"--built-from: {a.built_from!r} is not a full commit")
        why = not_built_from(root, a.built_from)
        if why:
            fail(f"{root} is not the build asked for: {why}")
    try:
        if a.check:
            print(f"deploy-app-pages: {root} is ready for Pages")
            return
        if a.dry_run:
            print(json.dumps({p: {"key": f["key"], "type": f["type"], "size": f["size"]} for p, f in collect(root).items()}, indent=1))
            return
        if not a.account:
            fail("no account: set CLOUDFLARE_ACCOUNT_ID or pass --account")
        if not re.fullmatch(r"[A-Za-z0-9._-]{1,64}", a.branch):
            fail(f"{a.branch!r} is not a branch name Pages takes")
        # GitHub Actions builds the release's tag in a job of its own and checks it there (deploy-app-pages.yml).
        if a.branch == "main" and os.environ.get("GITHUB_ACTIONS") != "true" and not a.force:
            why = unreleased(root)
            if why:
                fail(f"not published to production: {why}. Merge first, deploy a preview (--branch preview), or --force")
        deploy(root, a.project, a.account, a.branch, a.profile)
    except DeployError as e:
        fail(str(e))


if __name__ == "__main__":
    main()
