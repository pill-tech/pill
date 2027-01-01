#!/usr/bin/env bash
# Tests of pill/scripts/pack-web-ui.py, offline, on small builds made here: the
# same bytes whatever the order, times and modes of the files; every reason a
# build is refused, with nothing written; and what the zip holds (sorted plain
# files under one time and mode, no source map or brotli copy, every licence).
# Needs python3; with node, sync-web.mjs is asked about the same pages.
#
#   bash pill/scripts/tests/pack-web-ui.sh
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
PYTHONDONTWRITEBYTECODE=1 python3 - "$here" <<'PY'
import hashlib, importlib.util, json, os, re, shutil, subprocess, sys, tempfile, unittest, zipfile

SCRIPTS = sys.argv.pop(1)
TOOL = os.path.join(SCRIPTS, "pack-web-ui.py")
spec = importlib.util.spec_from_file_location("pack_web_ui", TOOL)
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)

V = "1.0.2-redpill.3"
with open(tool.APP_PAGE, encoding="utf-8") as f:
    SOURCE = f.read()
POLICY = tool.own_policies(SOURCE)[0]
HELD = f'<meta http-equiv="Content-Security-Policy" content="{POLICY}">'
BUILD = {
    "index.html": f'<!doctype html>{HELD}<link rel="icon" href="/favicon.svg"><script type="module" src="/assets/i-1.js"></script><a href="https://pill.dev">',
    "pill-build.json": json.dumps({"commit": None, "dirty": None, "app_version": f"{V}+0123456789ab"}),
    "assets/i-1.js": "let a = 1;\n" * 400,
    "assets/i-1.js.br": "brotli",
    "assets/i-1.js.map": "{}",
    "assets/lone.br": "a file of its own",
    "assets/z/deep.css": "a{}",
    "fonts/ü.woff2": "font",
    "licenses/OFL-A.txt": "SIL Open Font License",
    "licenses/OFL-A.txt.br": "not a copy to leave out here",
    "licenses/deep/NOTICE.map": "nor a source map",
}

# Pages that may run code that is not the app's own, and pages that cannot.
REMOTE = [
    '<script src="https://x.example/a.js"></script>',
    "<script defer src='//x.example/a.js'></script>",
    "<LINK rel=stylesheet HREF=http://x.example/a.css>",
    '<link\n rel="preload"\n href = "https://x.example/a">',
    # Each of these got past the pattern this check once was.
    '<script src=" https://x.example/a.js"></script>',
    '<script src="\t//x.example/a.js"></script>',
    '<link rel="stylesheet" href=" https://x.example/a.css">',
    '<script src="&#x68;ttps://x.example/a.js"></script>',
    '<script data-x="a>b" src="https://x.example/a.js"></script>',
    '<script src="\\\\x.example/a.js"></script>',
    '<base href="https://x.example/">',
    '<script type="module">import("https://x.example/a.js")</script>',
    # And their like.
    '<script src="/\\x.example/a.js"></script>',
    '<script src="/\t/x.example/a.js"></script>',
    '<script src="data:text/javascript,1"></script>',
    '<script src="/a.js" src="https://x.example/a.js"></script>',
    '<script src=""></script>',
    '<script/src=https://x.example/a.js></script>',
    '<script a="1"src="https://x.example/a.js"></script>',
    '<script src="https://x.example/a.js',
    "<script>let a = 1;</script>",
    '<svg><script href="https://x.example/a.js"/></svg>',
    '<svg><script xlink:href="https://x.example/a.js"/></svg>',
    '<!--><script src="https://x.example/a.js"></script>-->',
    '<img src="/a.png" onerror="import(\'https://x.example/a.js\')">',
    '<iframe srcdoc="x"></iframe>',
    '<object data="https://x.example/a"></object>',
]
OWN = [
    '<script type="module" crossorigin src="/assets/index-Bjo1OBDU.js"></script>',
    "<script src=assets/a.js></script><script src='./a.js'></script>",
    '<link rel="icon" href="/favicon-32x32.png" sizes="32x32"><link rel="x">',
    '<a href="https://pill.dev">Pill</a><p>1 < 2, a<b</p><!-- a script, never inline -->',
    "<style>a::after{content:'<'}</style><meta name=\"viewport\" content=\"width=device-width\" />",
]

# Pages that hold their frames to the app's own list of sites, and pages that may not.
HOLDS = [
    SOURCE,
    HELD,
    f"<!DOCTYPE html>\n<html lang=en>\n<head>\n<meta charset=utf-8>\n<!-- a <link> in words -->{HELD}<link rel=x>",
    HELD.replace("<meta", "<META").replace("http-equiv", "HTTP-EQUIV"),
    HELD.replace("object-src 'none'", "") + HELD,
]
LOOSE = [
    "",
    "<!doctype html><html><head></head></html>",
    HELD.replace("frame-src ", "frame-src * "),
    HELD.replace(" https://*.run.cloud", ""),
    HELD.replace("http-equiv", "name"),
    HELD.replace("http-equiv", 'http-equiv="refresh" http-equiv'),
    HELD[:-1],
    f"<!-- {HELD} -->",
    f"<!--> {HELD} -->",
    f"<!-- a --!> <script> // --> {HELD}",
    f"<link rel=icon href=/a.svg>{HELD}",
    f"<style>a{{}}</style>{HELD}",
    f"<script src=/a.js></script>{HELD}",
    f"<html><body>{HELD}",
    f"<html><head></head>{HELD}",
    f"words{HELD}",
]


class Pack(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="pill-pack-web-ui.")
        self.addCleanup(tmp.cleanup)
        self.tmp = tmp.name
        self.out = os.path.join(self.tmp, "out")

    def build(self, change={}, name="dist", backwards=False):
        dist = os.path.join(self.tmp, name)
        os.mkdir(dist)
        files = {k: v for k, v in {**BUILD, **change}.items() if v is not None}
        for path in sorted(files, reverse=backwards):
            at = os.path.join(dist, path)
            os.makedirs(os.path.dirname(at), exist_ok=True)
            with open(at, "w", encoding="utf-8") as f:
                f.write(files[path])
        return dist

    def run_tool(self, dist, version=V, out=None):
        return subprocess.run([sys.executable, "-I", TOOL, "--dist", dist, "--version", version, "--out-dir", out or self.out], capture_output=True, text=True)

    def refused(self, dist, why, version=V, code=1):
        ran = self.run_tool(dist, version)
        self.assertEqual(ran.returncode, code, ran.stderr)
        self.assertIn(why, ran.stderr)
        self.assertNotIn("Traceback", ran.stderr)
        self.assertEqual(ran.stdout, "")
        self.assertEqual(os.listdir(self.out) if os.path.isdir(self.out) else [], [])

    def test_the_same_build_gives_the_same_bytes(self):
        a, b = self.build(name="a"), self.build(name="b", backwards=True)
        for i, (folder, _, names) in enumerate(os.walk(b)):
            for n in names:
                os.utime(os.path.join(folder, n), (10**9 + i, 10**9 + i))
                os.chmod(os.path.join(folder, n), 0o755)
        sums = set()
        for i, dist in enumerate((a, a, b)):
            ran = self.run_tool(dist, out=os.path.join(self.tmp, f"out{i}"))
            self.assertEqual(ran.returncode, 0, ran.stderr)
            with open(ran.stdout.strip(), "rb") as f:
                sums.add(hashlib.sha256(f.read()).hexdigest())
        self.assertEqual(len(sums), 1)

    def test_what_the_zip_holds(self):
        ran = self.run_tool(self.build(), version=f"v{V}")
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(ran.stdout.strip(), os.path.join(self.out, f"pill-web-ui-v{V}.zip"))
        self.assertEqual(os.listdir(self.out), [f"pill-web-ui-v{V}.zip"])
        with zipfile.ZipFile(ran.stdout.strip()) as z:
            self.assertIsNone(z.testzip())
            names = z.namelist()
            self.assertEqual(names, sorted(names))
            self.assertEqual(set(names), set(BUILD) - {"assets/i-1.js.br", "assets/i-1.js.map"})
            for info in z.infolist():
                self.assertEqual((info.date_time, info.compress_type, info.external_attr, info.create_system, info.extra), ((1980, 1, 1, 0, 0, 0), zipfile.ZIP_DEFLATED, 0o644 << 16, 3, b""), info.filename)
                self.assertEqual(z.read(info).decode(), BUILD[info.filename])

    def test_no_licence_is_ever_left_out(self):
        ran = self.run_tool(self.build())
        with zipfile.ZipFile(ran.stdout.strip()) as z:
            self.assertEqual({n for n in z.namelist() if n.startswith("licenses/")}, {k for k in BUILD if k.startswith("licenses/")})
        os.unlink(ran.stdout.strip())
        none = self.build({k: None for k in BUILD if k.startswith("licenses/")}, name="none")
        self.refused(none, "licenses/ is missing or empty")
        os.makedirs(os.path.join(none, "licenses/deep"))
        self.refused(none, "licenses/ is missing or empty")

    def test_a_zip_there_already_is_replaced(self):
        os.mkdir(self.out)
        at = os.path.join(self.out, f"pill-web-ui-v{V}.zip")
        with open(at, "w") as f:
            f.write("an earlier one")
        self.assertEqual(self.run_tool(self.build()).returncode, 0)
        self.assertTrue(zipfile.is_zipfile(at))

    def test_a_build_that_is_not_whole(self):
        for i, (gone, why) in enumerate(((("index.html",), "no index.html"), (("pill-build.json",), "no pill-build.json"), ([k for k in BUILD if k.startswith("assets/")], "assets/ is missing or empty"))):
            self.refused(self.build({k: None for k in gone}, name=f"d{i}"), why)
        # Nothing in assets/ an app would be sent.
        empty = self.build({**{k: None for k in BUILD if k.startswith("assets/")}, "assets/i.js.map": "{}"}, name="maps")
        self.refused(empty, "assets/ is missing or empty")
        self.refused(os.path.join(self.tmp, "none"), "no web build at")

    def test_code_from_another_origin(self):
        for page in REMOTE:
            self.assertIsNotNone(tool.foreign_code(page), page)
        for page in OWN:
            self.assertIsNone(tool.foreign_code(page), page)
        self.refused(self.build({"index.html": BUILD["index.html"] + REMOTE[4]}), "from another origin: the app bundles everything")
        wide = self.build(name="wide")
        with open(os.path.join(wide, "index.html"), "w", encoding="utf-16") as f:
            f.write(REMOTE[0])
        self.refused(wide, "index.html is not UTF-8")

    def test_a_page_that_does_not_hold_its_frames(self):
        self.assertRegex(POLICY, "^frame-src 'self' blob: https://docs")
        for page in HOLDS:
            self.assertIsNone(tool.frame_policy_problem(page, SOURCE), page)
        for page in LOOSE:
            self.assertIsNotNone(tool.frame_policy_problem(page, SOURCE), page)
            self.assertIsNotNone(tool.frame_policy_problem(HELD, page), "nothing to compare it with is no pass")
        for i, (page, why) in enumerate((("", "has lost its frame-src policy"), (HELD.replace("frame-src ", "frame-src * "), "index.html says"), (f"<title>Pill</title>{HELD}", "below something else"))):
            self.refused(self.build({"index.html": BUILD["index.html"].replace(HELD, page)}, name=f"d{i}"), why)

    def test_sync_web_reads_a_page_the_same(self):
        module = os.path.abspath(os.path.join(SCRIPTS, "../mobile/scripts/sync-web.mjs"))
        with open(module, encoding="utf-8") as f:
            text = f.read()
        for name in ("TAG", "ATTRIBUTE", "OWN_PATH"):
            said = re.search(rf"^const {name} = /(.*)/;$", text, re.M).group(1)
            self.assertEqual(said.replace("\\/", "/"), getattr(tool, name).pattern, name)
        self.assertEqual(re.search(r"^const BEFORE = /(.*)/i;$", text, re.M).group(1), tool.BEFORE.pattern)
        if not shutil.which("node"):
            self.skipTest("no node: the patterns alone are compared")
        ask = "import { readFileSync } from 'node:fs'; const { foreignCode } = await import(process.argv[2]); console.log(JSON.stringify(JSON.parse(readFileSync(0, 'utf8')).map((page) => foreignCode(page) !== null)));"
        ran = subprocess.run(["node", "--input-type=module", "-e", ask, "pages", module], input=json.dumps(REMOTE + OWN), capture_output=True, text=True)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(json.loads(ran.stdout), [True] * len(REMOTE) + [False] * len(OWN))
        ask = "import { readFileSync } from 'node:fs'; const { framePolicyProblem } = await import(process.argv[2]); const [source, pages] = JSON.parse(readFileSync(0, 'utf8')); console.log(JSON.stringify(pages.map((page) => framePolicyProblem(page, source) === null)));"
        ran = subprocess.run(["node", "--input-type=module", "-e", ask, "pages", module], input=json.dumps([SOURCE, HOLDS + LOOSE]), capture_output=True, text=True)
        self.assertEqual(ran.returncode, 0, ran.stderr)
        self.assertEqual(json.loads(ran.stdout), [True] * len(HOLDS) + [False] * len(LOOSE))

    def test_two_files_that_are_one_on_an_iphone(self):
        for i, (a, b) in enumerate((("assets/Foo.js", "assets/foo.js"), ("assets/A/x.js", "assets/a/y.js"), ("assets/n", "assets/N/x.js"), ("fonts/\u00e9.woff2", "fonts/e\u0301.woff2"), ("Assets/x.js", "assets/i-1.js"))):
            try:
                dist = self.build({a: "a", b: "b"}, name=f"d{i}")
            except OSError:
                continue  # this disk is one that cannot hold both
            if sum(len(f) for _, _, f in os.walk(dist)) < len({**BUILD, a: 0, b: 0}):
                continue
            self.refused(dist, "are one name on an iPhone or a Mac")

    def test_a_build_that_grows_while_it_is_packed(self):
        files = tool.packed(tool.files_of(self.build()))
        os.mkdir(self.out)
        sizes = [os.path.getsize(p) for _, p in files]
        for limit, at in (("MOST_ONE", max(sizes) - 1), ("MOST_ALL", sum(sizes) - 1)):
            was = getattr(tool, limit)
            try:
                setattr(tool, limit, at)
                with self.assertRaisesRegex(tool.Refused, "grew past"):
                    tool.write(files, os.path.join(self.out, "x.zip"))
            finally:
                setattr(tool, limit, was)
            self.assertEqual(os.listdir(self.out), [])

    def test_a_build_of_another_version(self):
        for i, said in enumerate(("", None, 7, "1.0.2", "1.0.2-redpill.30", f"{V}+0123", f"{V}+0123456789AB", f"{V}-0123456789ab", f"v{V}", f"{V}+0123456789ab\n", "1x0.2-redpill.3")):
            self.refused(self.build({"pill-build.json": json.dumps({"app_version": said})}, name=f"d{i}"), "pill-build.json says it was built as")
        for i, text in enumerate(("[]", "null", "{}")):
            self.refused(self.build({"pill-build.json": text}, name=f"e{i}"), "built as None")
        self.refused(self.build({"pill-build.json": "{not json"}, name="f"), "pill-build.json is not JSON")
        plain = self.build({"pill-build.json": json.dumps({"app_version": V})}, name="plain")
        self.assertEqual(self.run_tool(plain).returncode, 0)

    def test_a_version_that_is_none(self):
        dist = self.build()
        for v in ("", "v", "1.0", "1.0.2+0123456789ab", "../1.0.2", "1.0.2-", "1.0.2\n"):
            self.refused(dist, "is not MAJOR.MINOR.PATCH", version=v, code=2)

    def test_symlinks_and_odd_files(self):
        for i, (at, to) in enumerate((("assets/l.js", "i-1.js"), ("more", "assets"), ("gone", "nowhere"), ("assets/l.js.map", "i-1.js"))):
            dist = self.build(name=f"d{i}")
            os.symlink(to, os.path.join(dist, at))
            self.refused(dist, f"{at} is a symlink")
        dist = self.build(name="real")
        os.symlink(dist, os.path.join(self.tmp, "link"))
        self.refused(os.path.join(self.tmp, "link"), "is a symlink")
        os.mkfifo(os.path.join(dist, "pipe"))
        self.refused(dist, "pipe is not a plain file")
        for i, name in enumerate(("a\\b.js", "a\nb.js")):
            self.refused(self.build({f"assets/{name}": "x"}, name=f"n{i}"), "is not a name an app unpacks")

    def test_more_than_an_app_unpacks(self):
        files = tool.packed(tool.files_of(self.build()))
        tool.check(files, V)
        sizes = [os.path.getsize(p) for _, p in files]
        for limit, at in (("MOST_FILES", len(files)), ("MOST_ONE", max(sizes)), ("MOST_ALL", sum(sizes))):
            was = getattr(tool, limit)
            try:
                setattr(tool, limit, at)
                tool.check(files, V)
                setattr(tool, limit, at - 1)
                with self.assertRaisesRegex(tool.Refused, "at most"):
                    tool.check(files, V)
            finally:
                setattr(tool, limit, was)


unittest.main(verbosity=1)
PY
