#!/usr/bin/env python3
"""The parts of scripts/publish-fdroid-repo.sh that read and write structured files. Standard library alone; run it with
`python3 -I`. It opens no connection and is given no password but in `secrets`, by the names of the variables.

  repo.py signer                                   the one signer's certificate SHA-256, from `apksigner verify --print-certs`
  repo.py badging <package>                        "<code> <name>" from `aapt2 dump badging`; refuses another package
  repo.py prepare <work> <apks.tsv> <options.json> lay out what `fdroid update` reads: config, metadata, repo/
  repo.py verify <work> <apks.tsv> <options.json>  what `fdroid update` wrote is exactly what it was given
  repo.py forward <live index> <new index>         the live repository only ever moves forward
  repo.py plan <site>                              what to upload, in order: phase, cache-control, content type, path
  repo.py secrets <site> <VARIABLE>...             no file of the site holds the value of one of the variables

apks.tsv has a line for each APK, the new one first: file, version code, version name, SHA-256, signer's SHA-256.
Exits 1 with the reason on stderr.
"""

import hashlib
import json
import os
import re
import shutil
import sys
import zipfile
from pathlib import Path

PACKAGE = "dev.pill.app"
# The language F-Droid falls back on: it has the pictures and the changelogs that the others lack.
DEFAULT_LOCALE = "en-US"
# Each language's texts, by the name the index has them under.
TEXTS = {"name": "title.txt", "summary": "short_description.txt", "description": "full_description.txt"}
REVALIDATE = "no-cache"
SHORT = "public, max-age=300"
FOREVER = "public, max-age=31536000, immutable"
TYPES = {
    ".apk": "application/vnd.android.package-archive",
    ".idsig": "application/octet-stream",
    ".html": "text/html; charset=utf-8",
    ".jar": "application/java-archive",
    ".jpeg": "image/jpeg",
    ".jpg": "image/jpeg",
    ".json": "application/json",
    ".png": "image/png",
    ".svg": "image/svg+xml",
    ".txt": "text/plain; charset=utf-8",
}
# What `fdroid update` adds for browsers and for clients older than index-v1 (2017): none of it is served.
UNUSED = ("index.html", "index.css", "index.png", "index.xml", "index.jar", "index_unsigned.jar", "altstore-index.json")


class Refused(Exception):
    pass


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load(path):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError) as e:
        raise Refused(f"cannot read {Path(path).name}: {e}") from None


def read_apks(path):
    apks = []
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        file, code, name, digest, signer = line.split("\t")
        apks.append({"file": file, "code": int(code), "name": name, "sha256": digest, "signer": signer})
    return apks


def app_fields(recipe):
    """The app's own fields as the draft recipe has them, so the two repositories never say different things."""
    fields = re.search(r"^Categories:\n.*?(?=^RepoType:)", Path(recipe).read_text(encoding="utf-8"), re.M | re.S)
    if not fields:
        raise Refused(f"no fields from Categories: to RepoType: in {recipe}")
    return fields[0]


def store_text(path):
    """fdroidserver swaps bytes that are not UTF-8 for others, and says nothing."""
    try:
        text = path.read_text(encoding="utf-8").strip()
    except OSError:
        raise Refused(f"no {path.name} in {path.parent}") from None
    except UnicodeDecodeError:
        raise Refused(f"not UTF-8: {path}") from None
    if not text:
        raise Refused(f"nothing in {path}")
    return text


def locales(fastlane):
    """Every language's folder. `fdroid update` takes any name that starts with two small letters, and would publish zh_CN
    as that. So one not named as `fdroid lint` knows a language is refused here."""
    found = sorted(p for p in fastlane.iterdir() if p.is_dir() and not p.name.startswith("."))
    if DEFAULT_LOCALE not in [p.name for p in found]:
        raise Refused(f"--fastlane-dir must be the folder that holds {DEFAULT_LOCALE} and the other languages: {fastlane}")
    for path in found:
        if not re.fullmatch(r"[a-z]{2,3}(-([A-Z][A-Za-z]+|[0-9]+|[a-z]+))*", path.name):
            raise Refused(f"not named as a language is, as en-US: {path}")
    return found


def copy_locale(source, to):
    to.mkdir()
    for name in TEXTS.values():
        store_text(source / name)
        shutil.copyfile(source / name, to / name)
    if (source / "changelogs").is_dir():
        (to / "changelogs").mkdir()
        for path in sorted((source / "changelogs").glob("*.txt")):
            if re.fullmatch(r"[1-9]\d*\.txt", path.name):
                store_text(path)
                shutil.copyfile(path, to / "changelogs" / path.name)
    for path in sorted((source / "images").rglob("*")) if (source / "images").is_dir() else []:
        if not path.is_file() or path.suffix.lower() not in (".png", ".jpg", ".jpeg"):
            continue
        image = (to / "images" / path.relative_to(source / "images")).with_suffix(path.suffix.lower())
        # fdroidserver adds the hash of a graphic to its name, but publishes a screenshot under the name it has: another 1.png
        # would be served against the index before it. The hash goes after the name, which is what they are put in order by.
        if path.parent.name.endswith("Screenshots"):
            image = image.with_name(f"{path.stem}.{sha256(path)[:16]}{image.suffix}")
        image.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, image)


def apk_name(code):
    return f"{PACKAGE}_{code}.apk"


def signer():
    """apksigner names a signer once for each scheme or SDK range; a source stamp's certificate is not the app's."""
    lines = [l for l in sys.stdin.read().splitlines() if not l.startswith("Source Stamp")]
    found = {m.group(1).lower() for l in lines if (m := re.search(r"certificate SHA-256 digest: ([0-9A-Fa-f]{64})\s*$", l))}
    if len(found) != 1:
        raise Refused(f"it has {len(found)} signing certificates, not one")
    print(found.pop())


def badging(package):
    text = sys.stdin.read()
    m = re.search(r"^package: name='([^']*)' versionCode='(\d+)' versionName='([^']*)'", text, re.M)
    if not m:
        raise Refused("aapt2 names no package, version code and version name")
    if m[1] != package:
        raise Refused(f"it is {m[1]}, not {package}")
    if re.search(r"^application-debuggable", text, re.M):
        raise Refused("it is a debuggable build")
    # The name goes into file names, metadata and the page.
    if not re.fullmatch(r"[0-9A-Za-z][0-9A-Za-z.+-]{0,63}", m[3]):
        raise Refused(f"its version name is not one: {m[3]!r}")
    if not 1 <= int(m[2]) <= 2100000000:
        raise Refused(f"its version code is not one: {m[2]}")
    print(m[2], m[3])


def prepare(work, apks_file, options_file):
    work, options, apks = Path(work), load(options_file), read_apks(apks_file)
    new, old = apks[0], apks[1:]
    by_code = {new["code"]: new}
    for apk in old:
        same = by_code.setdefault(apk["code"], apk)
        if same["sha256"] != apk["sha256"]:
            raise Refused(f"version code {apk['code']} is already in the repository, as another file: a new build needs a higher code")
        if apk["code"] > new["code"]:
            raise Refused(f"version code {new['code']} is below {apk['code']}, which is already in the repository")

    repo, meta = work / "repo", work / "metadata" / PACKAGE
    for folder in (repo, meta):
        folder.mkdir(parents=True)
    for code, apk in by_code.items():
        shutil.copyfile(apk["file"], repo / apk_name(code))
    # The index before this one holds the day each version was added.
    if options["existing"] and (before := Path(options["existing"]) / "index-v2.json").is_file():
        load(before)
        shutil.copyfile(before, repo / "index-v2.json")

    icon = Path(options["icon"])
    if icon.read_bytes()[:8] != b"\x89PNG\r\n\x1a\n":
        raise Refused(f"the icon is not a PNG: {icon}")
    # Named by its bytes, as everything a client may keep forever is.
    icon_name = f"icon-{sha256(icon)[:16]}.png"
    shutil.copyfile(icon, work / icon_name)

    for source in locales(Path(options["fastlane"])):
        copy_locale(source, meta / source.name)
    default = meta / DEFAULT_LOCALE
    if not (default / "changelogs" / f"{new['code']}.txt").is_file():
        print(f"warning: no {DEFAULT_LOCALE}/changelogs/{new['code']}.txt: this version has no What's New", file=sys.stderr)
    # The launcher icon is adaptive, all XML, so fdroidserver finds no picture in the APK to list the app with.
    if not any((default / "images").glob("icon.*")):
        (default / "images").mkdir(exist_ok=True)
        shutil.copyfile(icon, default / "images" / "icon.png")

    # YAML takes JSON's strings as they are. The passwords are named, never written.
    config = {
        "repo_url": options["url"],
        "repo_name": "Pill",
        "repo_description": "Official F-Droid repository for Pill — the FOSS Android build with no Google services or push notifications",
        "repo_icon": icon_name,
        "archive_older": 0,
        "keystore": options["keystore"],
        "repo_keyalias": options["alias"],
        "keystorepass": {"env": "PILL_FDROID_REPO_KEYSTORE_PASS"},
        "keypass": {"env": "PILL_FDROID_REPO_KEY_PASS"},
    }
    write_private(work / "config.yml", "".join(f"{k}: {json.dumps(v)}\n" for k, v in config.items()))
    text = app_fields(options["recipe"]) + f"AllowedAPKSigningKeys: {json.dumps(new['signer'])}\nBuilds:\n"
    for code, apk in sorted(by_code.items()):
        text += f"  - versionName: {json.dumps(apk['name'])}\n    versionCode: {code}\n    commit: {json.dumps('mobile-v' + apk['name'])}\n"
    text += f"CurrentVersion: {json.dumps(new['name'])}\nCurrentVersionCode: {new['code']}\n"
    (work / "metadata" / f"{PACKAGE}.yml").write_text(text, encoding="utf-8")


def write_private(path, text):
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8") as f:
        f.write(text)


def signed_json(repo, stem):
    """The one file a signed jar of the index holds, which must be the one beside it."""
    name = f"{stem}.json"
    try:
        with zipfile.ZipFile(repo / f"{stem}.jar") as jar:
            held = [n for n in jar.namelist() if not n.startswith("META-INF/")]
            if held != [name]:
                raise Refused(f"{stem}.jar holds {', '.join(held) or 'nothing'}, not {name} alone")
            data = jar.read(name)
    except (OSError, zipfile.BadZipFile) as e:
        raise Refused(f"cannot read {stem}.jar: {e}") from None
    if data != (repo / name).read_bytes():
        raise Refused(f"{stem}.jar and {name} differ")
    return json.loads(data)


def verify(work, apks_file, options_file):
    """fdroidserver leaves out an APK it does not like with only a warning, so everything it was given is looked for."""
    repo, options, apks = Path(work) / "repo", load(options_file), read_apks(apks_file)
    for name in UNUSED:
        (repo / name).unlink(missing_ok=True)
    index = load(repo / "index-v2.json")
    if index["repo"]["address"] != options["url"]:
        raise Refused(f"the index is for {index['repo']['address']}, not {options['url']}")
    if list(index["packages"]) != [PACKAGE]:
        raise Refused(f"the index names {', '.join(index['packages']) or 'no app'}, not {PACKAGE} alone")
    # Who publishes the app, under what license, and where its source is: what Legal approved, whole.
    metadata, fields = index["packages"][PACKAGE]["metadata"], app_fields(options["recipe"])
    want = {"categories": re.findall(r"^  - (.+)$", fields, re.M)}
    for name in ("License", "AuthorName", "AuthorEmail", "WebSite", "SourceCode", "IssueTracker", "Changelog"):
        if not (value := re.search(rf"^{name}: (.+)$", fields, re.M)):
            raise Refused(f"no {name} in {options['recipe']}")
        want[name[0].lower() + name[1:]] = value[1]
    for name, value in want.items():
        if metadata.get(name) != value:
            raise Refused(f"the index has {name} {metadata.get(name)!r}, not {value!r}")
    for source in sorted(p for p in (Path(work) / "metadata" / PACKAGE).iterdir() if p.is_dir()):
        for name, file in TEXTS.items():
            if metadata.get(name, {}).get(source.name, "").strip() != store_text(source / file):
                raise Refused(f"the index does not have the {source.name} {name} as it is in {file}")
    if not metadata.get("icon"):
        raise Refused("the index has no icon for the app")
    versions = index["packages"][PACKAGE]["versions"]
    want = {a["sha256"]: a for a in apks}
    if set(versions) != set(want):
        raise Refused(f"the index has {len(versions)} versions, not the {len(want)} given: {len(set(want) - set(versions))} missing")
    for digest, apk in want.items():
        v = versions[digest]
        seen = (v["file"]["name"], v["file"]["sha256"], v["manifest"]["versionCode"], v["manifest"]["versionName"], v["manifest"]["signer"]["sha256"])
        if seen != (f"/{apk_name(apk['code'])}", digest, apk["code"], apk["name"], [apk["signer"]]):
            raise Refused(f"the index has version {apk['code']} wrong: {seen}")
    # Every file the index names is there, as it says.
    def entries(node):
        if isinstance(node, dict):
            if isinstance(node.get("name"), str) and isinstance(node.get("sha256"), str):
                yield node
            for child in node.values():
                yield from entries(child)
        elif isinstance(node, list):
            for child in node:
                yield from entries(child)

    for entry in entries(index):
        path = repo / entry["name"].lstrip("/")
        if not path.resolve().is_relative_to(repo.resolve()):
            raise Refused(f"the index names a file outside the repository: {entry['name']}")
        if not path.is_file() or sha256(path) != entry["sha256"]:
            raise Refused(f"{entry['name']} is not the file the index names")
    on_disk = {p.name for p in repo.glob("*.apk")}
    if on_disk != {apk_name(a["code"]) for a in apks}:
        raise Refused(f"repo/ holds other APKs than the index: {', '.join(sorted(on_disk))}")
    # The signed entry is what a client starts from: it must name this very index. An older one starts from index-v1.jar.
    named, v2 = signed_json(repo, "entry")["index"], repo / "index-v2.json"
    if (named["name"], named["sha256"], named["size"]) != ("/index-v2.json", sha256(v2), v2.stat().st_size):
        raise Refused("entry.jar does not name this index-v2.json")
    signed_json(repo, "index-v1")


def forward(live_file, new_file):
    live, new = load(live_file), load(new_file)
    if new["repo"]["address"] != live["repo"]["address"]:
        raise Refused(f"the live repository is {live['repo']['address']}, not {new['repo']['address']}")
    if new["repo"]["timestamp"] <= live["repo"]["timestamp"]:
        raise Refused("the live index is not older than this one: build it again")
    kept = new["packages"].get(PACKAGE, {}).get("versions", {})
    lost = [v["manifest"]["versionCode"] for h, v in live["packages"].get(PACKAGE, {}).get("versions", {}).items() if h not in kept]
    if lost:
        raise Refused(f"the live repository has versions this one lacks, or has as another file ({', '.join(map(str, sorted(lost)))}): give it as --existing-repo")


# In order, the first that matches. A path that matches none stops the upload. "Forever" is for names no other bytes will
# ever have. diff/ is not one: fdroidserver writes diff/<old index>.json again for each new index. Nor is a screenshot: its
# name has the hash of the file fdroidserver was given, and what it publishes is that picture saved again. entry.jar is asked
# for again each time: Cloudflare caches a .jar by itself but not a .json, and an old entry.jar beside a new index-v2.json does
# not match it.
PLAN = [
    (1, FOREVER, r"repo/dev\.pill\.app_\d+\.apk(\.idsig)?"),
    (1, FOREVER, r"repo/icons(-\d+)?/(dev\.pill\.app\.\d+|icon-[0-9a-f]{16})\.png"),
    (1, FOREVER, r"repo/dev\.pill\.app/[\w-]+/\w+_[\w-]{43}=\.(png|jpe?g)"),
    (2, SHORT, r"repo/(icons(-\d+)?|dev\.pill\.app/[\w-]+(/\w+Screenshots)?)/[\w.-]+\.(png|jpe?g)"),
    (3, SHORT, r"repo/diff/[\w.-]+\.json"),
    (3, SHORT, r"repo/(index-v1\.json|index-v1\.jar|index-v2\.json)"),
    (4, SHORT, r"repo/entry\.json"),
    (5, REVALIDATE, r"repo/entry\.jar"),
    (6, SHORT, r"index\.html|repo-qr\.svg|icon\.png|robots\.txt"),
]
REQUIRED = ("repo/index-v1.json", "repo/index-v1.jar", "repo/index-v2.json", "repo/entry.json", "repo/entry.jar", "index.html", "repo-qr.svg", "robots.txt")


def plan(site):
    site = Path(site)
    rows = []
    for path in sorted(site.rglob("*")):
        rel = path.relative_to(site).as_posix()
        if path.is_symlink():
            raise Refused(f"a link, not a file: {rel}")
        if path.is_dir():
            continue
        for phase, cache, pattern in PLAN:
            if re.fullmatch(pattern, rel, re.A):
                rows.append((phase, cache, TYPES[path.suffix], rel))
                break
        else:
            raise Refused(f"no rule for {rel}")
    missing = [r for r in REQUIRED if r not in {row[3] for row in rows}]
    if missing or not any(r[3].endswith(".apk") for r in rows):
        raise Refused(f"the site is not whole: no {', '.join(missing) or 'APK'}")
    for row in sorted(rows, key=lambda r: (r[0], r[3])):
        print(*row, sep="\t")


def secrets(site, *names):
    site = Path(site)
    values = {n: os.environ[n].encode() for n in names if os.environ.get(n)}
    # Sorted, so that of several files the same one is named on every machine.
    for path in sorted(site.rglob("*"), key=lambda p: p.relative_to(site).as_posix()):
        # Not in an APK, built before this ran; and keytool takes no password under 6 characters.
        if path.is_file() and path.suffix != ".apk":
            data = path.read_bytes()
            for name, value in values.items():
                if value in data and len(value) >= 6:
                    raise Refused(f"{path.relative_to(site).as_posix()} holds the value of {name}")


COMMANDS = {f.__name__: f for f in (signer, badging, prepare, verify, forward, plan, secrets)}
if __name__ == "__main__":
    try:
        COMMANDS[sys.argv[1]](*sys.argv[2:])
    except Refused as e:
        print(e, file=sys.stderr)
        sys.exit(1)
