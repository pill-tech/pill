#!/usr/bin/env bash
# Tests of the release's job graph (.github/workflows/release.yml and the
# vm-image.yml it calls), offline: that no release is signed, summed, attested
# or drafted but from a build whose independent rebuild was byte for byte the
# same. Checks:
#   - in every state of the jobs before it (each failed, cancelled or skipped,
#     on a tag and in a dry run), reproduce lets nothing through, and
#     every job that signs, holds a release's permissions or takes a built
#     artifact is after it;
#   - the build and the rebuild are apart: neither side needs a job of the
#     other's nor can take an artifact of the other's, and each is a clean,
#     reproducible build (no cache, no fast mode);
#   - build-macos: pill-node's macOS-only test of whose name a permission is
#     asked in runs on its arm64 leg, after what it built is uploaded, is given
#     no secret and is one that is there, and nothing is packed unless it passes;
#   - connect-matrix: the Connect-Matrix gate runs the build's own tarball once
#     reproduce matched it, is given no secret, hands on no artifact, is never
#     skipped by a condition, and nothing is released unless it passes; its
#     scope step fails safe (every built-in) with no live release to read;
#   - check-dictation-workers: sherpa-onnx's library is loaded in a job that has
#     no environment and no secret and hands on no artifact, as nobody, in no
#     job that signs, and nothing is released unless every worker passes; and
#     desktop audits Pill.app's signatures before it is sent to Apple;
#   - brand-icons: the brand icon gate runs whole on the commit being released,
#     is given no secret, is never skipped by a condition, and nothing is
#     released unless it passes;
#   - secrets: what the programs are built with is the release-build
#     environment's, given to the four jobs that compile and to no other, each
#     of which first checks that it is there; prepare, whose environment is a
#     reviewer's alone, is given none; and the live harness smoke's key is the
#     harness-smoke environment's;
#   - what is released is on the default branch or on the one release/vX.Y.Z
#     named as its tag, and the maintainers' keys are the default branch's, in
#     release.yml, mirror.yml and deploy-app-pages.yml alike;
#   - the hub and its web app are built as one version, letter for letter, in
#     both builds; and the mobile apps' web UI is packed once a side, from that
#     side's own web app;
#   - the provenance attested is released with what it attests, once it is one
#     Sigstore bundle of every file;
#   - every build requires the bundled Cua Driver's Sigstore provenance, by a
#     cosign that is the pinned one (setup-cosign.sh) or none;
#   - mirror.yml checks provenance with a gh that is the pinned one
#     (setup-gh.sh), and past the fix of its --signer-workflow;
#   - the compare steps themselves, run as the workflows do: the same bytes
#     pass, and a byte, a file or a side that is missing or differs does not.
# Read without a YAML parser (the workflows' own two-space layout, checked as
# it is read), as sign-macos-tarballs.sh does. Needs python3.
#
#   bash pill/scripts/tests/release-workflows.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/../.." && pwd)"
workflow="$repo/.github/workflows/release.yml"
vm_workflow="$repo/.github/workflows/vm-image.yml"
smoke_workflow="$repo/.github/workflows/harness-smoke.yml"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-release-workflows-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2" got=0; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err" || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err" "$tmp/out" | tr '\n' ' '))"; fi
}

cat >"$tmp/graph.py" <<'PY'
import fnmatch, itertools, re, sys

class Job:
    pass

def read(path):
    """A workflow's jobs: needs, if, matrix legs, uploads and downloads."""
    text = "".join(l for l in open(path, encoding="utf-8").read().splitlines(keepends=True) if not l.lstrip().startswith("#"))
    body = text.split("\njobs:\n", 1)[1]
    parts = re.split(r"^  ([A-Za-z0-9_-]+):\n", body, flags=re.M)
    assert not parts[0].strip(), parts[0]
    jobs = {}
    for name, block in zip(parts[1::2], parts[2::2]):
        assert name not in jobs, f"{name} twice"
        j = jobs[name] = Job()
        j.text = block
        needs = re.findall(r"^    needs:(.*)$", block, re.M)
        assert len(needs) <= 1, name
        j.needs = re.findall(r"[A-Za-z0-9_-]+", needs[0]) if needs else []
        assert not needs or j.needs, f"{name}: needs not read"
        cond = re.search(r"^    if: >-\n((?:      .*\n)+)|^    if: (.*)$", block, re.M)
        assert len(re.findall(r"^    if:", block, re.M)) == (1 if cond else 0), name
        j.cond = (cond.group(1) or cond.group(2)) if cond else None
        # The matrix: each leg's own values.
        j.legs = [dict(re.findall(r'(\w+): ("[^"]*"|[^,}]+?)(?=,| })', leg)) for leg in re.findall(r"^          - (\{.*\})$", block, re.M)]
        for key, values in re.findall(r"^        (\w+): \[(.*)\]$", block, re.M):
            assert not j.legs, name
            j.legs = [{key: v} for v in values.split(", ")]
        assert bool(j.legs) == ("      matrix:" in block), f"{name}: matrix not read"
        steps = re.split(r"^      - ", block, flags=re.M)[1:]
        j.up, j.down = set(), []
        for step in steps:
            for kind in ("upload", "download"):
                if f"actions/{kind}-artifact@" not in step:
                    continue
                named = re.findall(r"^          (name|pattern): (.*)$", step, re.M)
                assert len(named) == 1, f"{name}: an artifact step needs one name or pattern:\n{step}"
                assert "run-id:" not in step and "repository:" not in step, f"{name}: takes an artifact of another run"
                when = re.search(r"^        if: (.*)$", step, re.M)
                for leg in j.legs or [{}]:
                    got = re.sub(r"\$\{\{ matrix\.(\w+) \}\}", lambda m: leg[m.group(1)], named[0][1])
                    assert "${{" not in got, f"{name}: {got}"
                    if kind == "upload":
                        assert when is None, f"{name}: {got} is not always uploaded"
                        assert got not in j.up, f"{name}: {got} twice"
                        j.up.add(got)
                    else:
                        j.down.append((got, when.group(1) if when else None))
        assert block.count("-artifact@") == sum(("-artifact@" in s) for s in steps), name
    for name, j in jobs.items():
        assert set(j.needs) <= set(jobs), f"{name} needs {set(j.needs) - set(jobs)}"
    return jobs, text

def before(jobs, name):
    seen, todo = set(), list(jobs[name].needs)
    while todo:
        n = todo.pop()
        if n not in seen:
            seen.add(n)
            todo += jobs[n].needs
    return seen

def value(expr, results, dry):
    expr = expr.strip()
    if expr.startswith("${{"):
        expr = expr[3:-2]
    expr = expr.replace("!cancelled()", "True")
    expr = re.sub(r"needs\.prepare\.outputs\.dry_run", lambda m: repr(dry), expr)
    expr = re.sub(r"needs\.([a-z-]+)\.result", lambda m: repr(results[m.group(1)]), expr)
    expr = expr.replace("&&", " and ").replace("||", " or ")
    assert not re.search(r"needs\.|\w\(", expr), expr
    return eval(" ".join(expr.split()), {"__builtins__": {}})

def run(jobs, forced, dry):
    """Each job's result as GitHub works it out: with no status function in
    its `if`, a job runs only when every job before it, however far, passed."""
    results = {}
    def visit(name):
        if name in results:
            return
        j = jobs[name]
        for n in j.needs:
            visit(n)
        cond = j.cond or ""
        assert not re.search(r"\b(always|failure|success)\(", cond), f"{name}: {cond}"
        go = "cancelled()" in cond or all(results[n] == "success" for n in before(jobs, name))
        if go and cond:
            go = value(cond, results, dry)
        results[name] = forced.get(name, "success") if go else "skipped"
    for name in jobs:
        visit(name)
    return results
PY

exits "release.yml: nothing is released but what reproduce matched" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" <<'PY'
import fnmatch, sys
from graph import before, read, run
jobs, text = read(sys.argv[1])
gate = "reproduce"
built = {"build", "build-macos", "package-macos-universal"}
rebuilt = {"rebuild", "rebuild-macos", "repackage-macos-universal"}
free = {"prepare", "app", "vm-image", "upgrade-rollback", "harness-smoke", "brand-icons", "hold-commit"}
after = set(jobs) - built - rebuilt - free - {gate}

# The gate: no condition, nothing that carries on past a failure.
assert jobs[gate].cond is None
assert "continue-on-error" not in text
assert before(jobs, gate) == built | rebuilt | {"prepare", "app"}, before(jobs, gate)
for name in built | rebuilt | {"prepare", "app"}:
    assert jobs[name].cond is None, name

# Every job after it is known, and every one that could release anything is.
assert after == {"sign-macos-tarballs", "desktop", "check-dictation-workers", "connect-matrix", "sums", "attest", "draft-release"}, after
for name in after:
    assert gate in before(jobs, name), f"{name} does not wait for {gate}"
    # One that runs whatever failed before it asks for the gate itself.
    if "cancelled()" in (jobs[name].cond or ""):
        assert gate in jobs[name].needs and f"needs.{gate}.result == 'success'\n" in jobs[name].cond, f"{name} runs without {gate}"
# What a job outside `after` may not do: sign, attest, write, or take a build.
takes = lambda j, of: {a for n in of for a in jobs[n].up for d, _ in j.down if fnmatch.fnmatchcase(a, d)}
for name in set(jobs) - after:
    j = jobs[name]
    for word in ("APPLE_", "apple-signing", "id-token:", "attestations:", "attest-build-provenance", "gh release", "PILL_MACOS_SIGN"):
        assert word not in j.text, f"{name}: {word}"
    # hold-commit puts a branch at the commit, before anything is built.
    assert ("contents: write" in j.text) == (name == "hold-commit"), name
assert "dist" not in jobs["hold-commit"].text and not jobs["hold-commit"].down

# Every state of what comes before: whatever does not pass, nothing after runs.
for dry in ("true", "false"):
    good = run(jobs, {}, dry)
    skipped = {n for n, r in good.items() if r == "skipped"}
    assert skipped == ({"sign-macos-tarballs", "attest", "hold-commit", "draft-release"} if dry == "true" else set()), (dry, skipped)
    for name in built | rebuilt | {"prepare", "app", gate}:
        for how in ("failure", "cancelled", "skipped"):
            got = run(jobs, {name: how}, dry)
            ran = {n for n in after if got[n] != "skipped"}
            assert not ran, f"{name} {how} (dry run {dry}): {ran} ran"
print(f"{len(jobs)} jobs")
PY

exits "release.yml: the build and the rebuild are apart, and at once" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" <<'PY'
import fnmatch, re, sys
from graph import before, read
jobs, text = read(sys.argv[1])
built = {"build", "build-macos", "package-macos-universal"}
rebuilt = {"rebuild", "rebuild-macos", "repackage-macos-universal"}
shared = {"prepare", "app"}
made = {a: n for n, j in jobs.items() for a in j.up}
assert sum(len(j.up) for j in jobs.values()) == len(made), "an artifact has two makers"
for side, other in ((built, rebuilt), (rebuilt, built)):
    for name in side:
        assert not before(jobs, name) & other, f"{name} waits for the other side"
        for want, when in jobs[name].down:
            makers = {m for a, m in made.items() if fnmatch.fnmatchcase(a, want)}
            assert makers and makers <= side | {"app"} and when is None, f"{name} takes {want} of {makers}"
            assert makers <= before(jobs, name), f"{name} takes {want} before it is there"
# Neither compiling side waits for the other's compile, nor macOS for the app.
assert jobs["build-macos"].needs == jobs["rebuild"].needs == jobs["rebuild-macos"].needs == ["prepare"]
# The same legs on both sides, the same runners and images.
assert jobs["build"].legs == jobs["rebuild"].legs and len(jobs["build"].legs) == 2
assert jobs["build-macos"].legs == jobs["rebuild-macos"].legs == [{"key": "arm64", "arch": "aarch64"}, {"key": "x86_64", "arch": "x86_64"}]
# Another checkout path, Cargo home and rustup home for the rebuild.
for name in rebuilt:
    assert "          path: rebuild/source\n" in jobs[name].text and "working-directory: rebuild/source" in jobs[name].text, name
for name in ("rebuild", "rebuild-macos"):
    assert 'export CARGO_HOME="$RUNNER_TEMP/cargo-rebuild" RUSTUP_HOME="$RUNNER_TEMP/rustup-rebuild"' in jobs[name].text, name
    # Its rustup too, the pinned one, not the runner's.
    assert "\n          bash rebuild/source/pill/scripts/ci/setup-rust.sh --own-rustup" in jobs[name].text, name
assert "rustup.rs" not in text, "rustup's unpinned installer"
for name in built:
    assert "rebuild/source" not in jobs[name].text and "cargo-rebuild" not in jobs[name].text, name
# What build-release.sh is given is the same on both sides.
def given(name):
    step = [s for s in re.split(r"^      - ", jobs[name].text, flags=re.M) if "build-release.sh" in s]
    assert len(step) == 1, name
    return sorted(re.findall(r"^          ([A-Z_]+: .*)$", step[0], re.M))
for a, b in (("build", "rebuild"), ("build-macos", "rebuild-macos"), ("package-macos-universal", "repackage-macos-universal")):
    assert given(a) == given(b), (a, b)
    # Clean and reproducible: no cache, no knob that makes it otherwise.
    for name in (a, b):
        said = jobs[name].text.replace("          package-manager-cache: false\n", "")  # setup-node's own, turned off
        for word in ("actions/cache", "sccache", "SCCACHE", "RUSTC_WRAPPER", "PILL_RELEASE_MODE", "PILL_MACOS_ARCHES", "LIBKRUN_CACHE", "libkrun-cache", "cache:", "PILL_ALLOW_MISSING_PROVIDER_SECRETS"):
            assert word not in said, f"{name}: {word}"
# Every leg that compiles builds pill-vm-net, and not every runner has Go.
for name, at in (("build", ""), ("build-macos", ""), ("rebuild", "rebuild/source/"), ("rebuild-macos", "rebuild/source/")):
    assert f"\n          bash {at}pill/scripts/ci/setup-go.sh\n" in jobs[name].text, f"{name} installs no Go"
# Until they are compared, each artifact is taken by its own name.
for name in built | rebuilt | {"reproduce"}:
    assert "          pattern: " not in jobs[name].text, f"{name} takes artifacts by a pattern"
for name, part in (("package-macos-universal", "part-macos-"), ("repackage-macos-universal", "rebuild-part-macos-")):
    assert sorted(w for w, _ in jobs[name].down) == sorted(["app-dist", part + "arm64", part + "x86_64"]), jobs[name].down
# The macOS leg tests the parts under macOS's own bash.
assert "        if: runner.os == 'macOS'\n        run: /bin/bash pill/scripts/tests/build-release-macos-parts.sh\n" in jobs["desktop"].text
# The entitlements check too, beside them.
assert "        if: runner.os == 'macOS'\n        run: /bin/bash pill/scripts/tests/check-macos-entitlements.sh\n" in jobs["desktop"].text
# And the Redpill release's script, which runs on a Mac.
assert "        if: runner.os == 'macOS'\n        run: /bin/bash pill/scripts/tests/pill-redpill-release.sh\n" in jobs["desktop"].text
# The joins compile nothing and are given no secret.
for name in ("package-macos-universal", "repackage-macos-universal"):
    assert "secrets." not in jobs[name].text and "setup-rust" not in jobs[name].text and "rustup" not in jobs[name].text, name
    assert "          PILL_MACOS_PART: join\n" in jobs[name].text, name
# The bundled Cua Driver's Sigstore provenance, in every job that runs
# build-release.sh, on both sides: required, by the cosign pinned here.
for name in built | rebuilt:
    at = "rebuild/source/" if name in rebuilt else ""
    body = jobs[name].text
    assert body.count("          PILL_CUA_SIGSTORE: require\n") == 1, f"{name} does not require Cua Driver's provenance"
    assert -1 < body.find(f"\n          bash {at}pill/scripts/ci/setup-cosign.sh\n") < body.index("        run: bash pill/scripts/build-release.sh "), f"{name} has no cosign"
assert {n for n, j in jobs.items() if "run: bash pill/scripts/build-release.sh " in j.text} == built | rebuilt
# The roots a release trusts are its commit's own: no step gives a build others,
# and the pill-release it built is asked.
assert not re.search(r"^[^#\n]*PILL_(REDPILL_)?(RELEASE|SIGSTORE)_ROOT_JSON", text, flags=re.M)
assert '\n          "$pr" root as-committed pill/crates/release/keys\n' in jobs["prepare"].text
# One version for the hub (PILL_BUILD_VERSION+PILL_GIT_SHA) and its web app
# (PILL_APP_VERSION): a screen offers a reload whenever the two differ.
prepare = jobs["prepare"].text
assert '          git_sha="$(git rev-parse HEAD | cut -c1-12)"\n' in prepare and '            echo "app_version=$version+$git_sha"\n' in prepare
for out in ("git_sha", "app_version"):
    assert f"      {out}: ${{{{ steps.version.outputs.{out} }}}}\n" in prepare, out
stamps = {"PILL_BUILD_VERSION: ${{ needs.prepare.outputs.version }}", "PILL_GIT_SHA: ${{ needs.prepare.outputs.git_sha }}"}
for name in ("build", "build-macos", "rebuild", "rebuild-macos"):
    assert stamps <= set(given(name)), f"{name}: the programs' version"
for name in ("app", "rebuild"):
    step = [s for s in re.split(r"^      - ", jobs[name].text, flags=re.M) if "npm --prefix pill/client/app run build\n" in s]
    assert len(step) == 1 and "          PILL_APP_VERSION: ${{ needs.prepare.outputs.app_version }}\n" in step[0], f"{name}: the web app's version"
assert text.count("client/app run build") == 2 and text.count("          PILL_APP_VERSION: ") == 2
# The mobile apps' web UI: once a side, on the one leg, from that side's own
# web app, into what it uploads.
for name, out in (("build", "out"), ("rebuild", "second")):
    steps = re.split(r"^      - ", jobs[name].text, flags=re.M)
    at = [i for i, s in enumerate(steps) if "pack-web-ui.py" in s]
    assert len(at) == 1, name
    step = steps[at[0]]
    assert "        if: matrix.key == 'linux-x86_64'\n" in step
    assert f'run: python3 -I pill/scripts/pack-web-ui.py --dist "$RUNNER_TEMP/app-dist" --version "$VERSION" --out-dir "$RUNNER_TEMP/{out}/dist"\n' in step, name
    assert ("        working-directory: rebuild/source\n" in step) == (name == "rebuild")
    assert "build-release.sh" in steps[at[0] - 1] and f"          path: ${{{{ runner.temp }}}}/{out}/dist/*\n" in steps[at[0] + 1], name
assert text.count("pack-web-ui.py") == 2
# The first side's web app comes by an artifact, the second's from its own
# dist/: with what is hidden there (.well-known/) in both, or they differ.
upload = [s for s in re.split(r"^      - ", jobs["app"].text, flags=re.M) if s.startswith("uses: actions/upload-artifact@")]
assert len(upload) == 1 and "          name: app-dist\n" in upload[0] and "          include-hidden-files: true\n" in upload[0], upload
assert '          cp -R pill/client/app/dist/. "$RUNNER_TEMP/app-dist/"\n' in jobs["rebuild"].text
# Held to the oldest mobile app it is offered to before any of it is built, and
# that version, the commit's own, said to whoever signs: CI signs nothing.
assert "      min_native_version: ${{ steps.mobile.outputs.min_native_version }}\n" in prepare
assert '["min_native_version"]' in prepare and "pill/mobile/ota-compat.json" in prepare
app = jobs["app"].text
assert -1 < app.find("\n          node pill/scripts/check-mobile-ota-compat.mjs\n") < app.index("npm --prefix pill/client/app run build\n")
assert app.index("actions/setup-node@") < app.index("check-mobile-ota-compat.mjs") and "continue-on-error" not in app
assert app.count("$GITHUB_STEP_SUMMARY") == 1 and "Sign with \\`--min-native-version $PILL_MIN_NATIVE_VERSION\\`" in app
for name in ("build", "rebuild"):
    assert "prepare" in jobs[name].needs, name
assert "app" in jobs["build"].needs and "build" in before(jobs, "draft-release")
for name in ("app", "draft-release"):
    assert jobs[name].text.count("          PILL_MIN_NATIVE_VERSION: ${{ needs.prepare.outputs.min_native_version }}\n") == 1, name
assert "pill-release sign $TAG --min-native-version $PILL_MIN_NATIVE_VERSION, or pill-release-sign in a browser at /r/$VERSION?min_native_version=$PILL_MIN_NATIVE_VERSION" in jobs["draft-release"].text
# What it needs of the mobile apps, against the stable release before it: said
# in the run's summary and the draft, by a job that has every tag.
for out, of in (("mobile_since", "since"), ("mobile_classification", "classification"), ("native_required", "native_required"), ("foss_store_update_required", "foss_store_update_required")):
    assert f"      {out}: ${{{{ steps.mobile-release.outputs.{of} }}}}\n" in prepare, out
    assert f": ${{{{ needs.prepare.outputs.{out} }}}}\n" in jobs["draft-release"].text, out
assert "          fetch-depth: 0\n          fetch-tags: true\n" in prepare
assert -1 < prepare.find("actions/setup-node@") < prepare.index("node pill/scripts/classify-mobile-release.mjs")
assert "$MOBILE_CLASSIFICATION (native_required=$NATIVE_REQUIRED, foss_store_update_required=$FOSS_STORE_UPDATE_REQUIRED)" in jobs["draft-release"].text
# reproduce sets every tarball of one side beside the other's, by name.
gate = [w for w, when in jobs["reproduce"].down if when is None]
first, second = [w for w in gate if made[w] in built], [w for w in gate if made[w] in rebuilt]
assert sorted(first) == ["dist-linux-aarch64", "dist-linux-x86_64", "dist-macos"], first
assert sorted(second) == ["rebuild-dist-linux-aarch64", "rebuild-dist-linux-x86_64", "rebuild-dist-macos"], second
for step in re.split(r"^      - ", jobs["reproduce"].text, flags=re.M)[1:]:
    if "download-artifact@" in step:
        name, path = (re.search(rf"^          {k}: (.*)$", step, re.M).group(1) for k in ("name", "path"))
        assert path == "${{ runner.temp }}/" + ("first" if name in first else "second"), (name, path)
# What the jobs after it take of the CLI tarballs is what it compared, never
# a rebuild's nor a part.
for name in ("sign-macos-tarballs", "desktop", "sums", "attest", "draft-release"):
    for want, _ in jobs[name].down:
        makers = {m for a, m in made.items() if fnmatch.fnmatchcase(a, want)}
        assert not makers & rebuilt and "build-macos" not in makers, f"{name} takes {want} of {makers}"
PY

exits "vm-image.yml: an image is one its two builds agree on" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$vm_workflow" "$workflow" <<'PY'
import fnmatch, sys
from graph import read
jobs, text = read(sys.argv[1])
release, _ = read(sys.argv[2])
assert set(jobs) == {"version", "sources", "image"}
assert "continue-on-error" not in text and all(j.cond is None for j in jobs.values())
# Both builds of an arch are one job's, given nothing by another: two kernels,
# and a root around each, in folders of their own.
image = jobs["image"]
assert [l["arch"] for l in image.legs] == ["x86_64", "aarch64"]
assert image.needs == ["version"] and not image.down
assert "          for twin in a b; do\n" in image.text and '--out "$RUNNER_TEMP/kernel-$twin"' in image.text
assert '--kernel "$RUNNER_TEMP/kernel-$1" --out "$RUNNER_TEMP/$1"' in image.text
assert text.count("build-kernel.sh") == 1 and text.count("image/build.sh --arch") == 1
steps = [image.text.index(f"      - name: {n}\n") for n in ("Build both kernels", "Build both roots", "Compare the two builds")] + [image.text.index("actions/upload-artifact@")]
assert steps == sorted(steps), steps
for word in ("actions/cache", "sccache", "RUSTC_WRAPPER", "vm-image-release.sh", "cache:"):
    assert word not in text, word
# release.yml takes the images compared and their sources.
taken = [w for w, _ in release["sums"].down if w.startswith("vm")]
assert taken == ["vmimage-*"], taken
for name, j in jobs.items():
    for a in j.up:
        got = any(fnmatch.fnmatchcase(a, w) for r in release.values() for w, _ in r.down)
        assert got == (name in ("image", "sources")), (name, a)
assert jobs["image"].up == {"vmimage-x86_64", "vmimage-aarch64"}
PY

exits "release.yml: the Connect-Matrix gate is on the release's own programs, and nothing is released without it" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" <<'PY'
import re, sys
from graph import before, read, run
jobs, text = read(sys.argv[1])
gate = jobs["connect-matrix"]
assert gate.cond is None and "reproduce" in gate.needs
# The Linux x86_64 tarball reproduce compared, whole, and nothing else.
due = "steps.scope.outputs.scope != 'skip'"
assert gate.down == [("dist-linux-x86_64", due)], gate.down
# It runs other people's programs: no secret, no permission, no environment,
# nothing handed to a job after it, no cache.
assert not gate.up
for word in ("secrets.", "permissions:", "environment:", "actions/cache", "GITHUB_TOKEN", "github.token", "build-release.sh", "--build"):
    assert word not in gate.text, word
assert gate.text.count("persist-credentials: false") == gate.text.count("actions/checkout@") == 1
call = " ".join(re.search(r"release-connect-gate\.sh run-apart (.*?)\n          \"\$node\" -e ", gate.text, re.S).group(1).replace("\\\n", " ").split())
# As a user of its own, never the runner's: that one has sudo, and the tokens
# of the run in its environment, which could replace what sums takes.
assert "release-connect-gate.sh run " not in gate.text
assert call == '--user connect-gate --tarball "$RUNNER_TEMP/dist/pill-v$VERSION-linux-x86_64.tar.gz" --commit "$COMMIT" --scope "$SCOPE" --track stable --out "$RUNNER_TEMP/connect-gate"', call
# The runner's node, found before the gate runs and by no search after it.
assert gate.text.index('          node="$(command -v node)"\n') < gate.text.index("release-connect-gate.sh run-apart ")
assert not re.search(r"^ *node ", gate.text[gate.text.index("release-connect-gate.sh run-apart "):], re.M)
# Only its own steps are skipped, and only when it is not due.
assert re.findall(r"^        if: (.*)$", gate.text, re.M) == [due] * 3
# What built-ins install with, and the runner's tools closed to the gate's
# user, before it runs: without uv the matrix passes them untried.
tools = gate.text.index("bash pill/scripts/ci/setup-uv.sh\n"), gate.text.index('sudo -n chmod go-w "$(dirname "$RUNNER_TOOL_CACHE")"\n'), gate.text.index('sudo -n chmod -R go-w "$RUNNER_TOOL_CACHE"\n')
assert tools[0] < tools[1] < tools[2] < gate.text.index("release-connect-gate.sh run-apart ")
# A channel that hangs is one that does not answer.
assert "--max-time 30 " in gate.text
# The builds neither know of it nor wait for it.
for name in ("build", "build-macos", "package-macos-universal", "rebuild", "rebuild-macos", "repackage-macos-universal", "reproduce"):
    assert "connect" not in jobs[name].text and "connect-matrix" not in before(jobs, name), name
for dry in ("true", "false"):
    for how in ("failure", "cancelled", "skipped"):
        got = run(jobs, {"connect-matrix": how}, dry)
        assert {got[n] for n in ("sums", "attest", "draft-release")} == {"skipped"}, (how, dry, got)
PY

exits "release.yml: a Mac tests whose name pill-node's permissions are asked in, and nothing is released without it" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" "$repo/pill/crates/node/tests/parent_death.rs" <<'PY'
import re, sys
from graph import read, run
jobs, text = read(sys.argv[1])
steps = re.split(r"^      - ", jobs["build-macos"].text, flags=re.M)
at = [i for i, s in enumerate(steps) if "--test parent_death " in s]
up = [i for i, s in enumerate(steps) if s.startswith("uses: actions/upload-artifact@")]
assert len(at) == len(up) == 1 and at[0] > up[0], "not once, after the upload"
step = steps[at[0]]
assert re.findall(r"^        if: (.*)$", step, re.M) == ["matrix.key == 'arm64'"], step
assert "continue-on-error" not in step and "secrets." not in step, step
# The test it names is there, for macOS, and is looked for in what it printed.
name = re.search(r"^          TEST: (\w+)$", step, re.M).group(1)
source = open(sys.argv[2]).read()
assert re.search(r'^#\[cfg\(target_os = "macos"\)\]\n#\[tokio::test[^\n]*\]\nasync fn ' + name + r"\(\)", source, re.M), name
assert '-- --exact "$TEST" | tee ' in step and 'grep -Fqx "test $TEST ... ok" ' in step and "set -euo pipefail" in step, step
for dry in ("true", "false"):
    got = run(jobs, {"build-macos": "failure"}, dry)
    assert {got[n] for n in ("package-macos-universal", "reproduce", "sums", "attest", "draft-release")} == {"skipped"}, (dry, got)
PY

exits "release.yml: the dictation workers are run apart from what signs, and nothing is released without it" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" <<'PY'
import re, sys
from graph import before, read, run
jobs, text = read(sys.argv[1])
name = "check-dictation-workers"
gate = jobs[name]
# The one job that loads it: neither signing job does, before it signs or after.
assert {n for n, j in jobs.items() if "bash pill/scripts/check-dictation-worker.sh " in j.text} == {name}
for word in ("secrets.", "permissions:", "environment:", "actions/cache", "GITHUB_TOKEN", "github.token", "APPLE_", "PILL_MACOS_SIGN", "continue-on-error"):
    assert word not in gate.text, word
assert not gate.up and gate.text.count("persist-credentials: false") == gate.text.count("actions/checkout@") == 1
# Nor as the runner's user, who has sudo and the run's tokens, which could
# replace what sums takes: as nobody, once Rosetta is there. (What --as and an
# empty environment come to: check-dictation-worker.sh.)
call = gate.text.index('          bash pill/scripts/check-dictation-worker.sh --as nobody "${workers[@]}"\n')
assert gate.text.count("check-dictation-worker.sh ") == 1 and gate.text.index("sudo -n softwareupdate") < call
assert gate.text.count("sudo ") == 1
# Each file with the archs it must hold.
assert re.findall(r"workers\+=\((.*)\)$", gate.text, re.M) == ['--arch "$arch" "$dir/$worker"', '--arch universal "$dir/$worker"']
# GitHub's own runner, never the fleet's that signs.
assert "    runs-on: macos-15\n" in gate.text
# What sums takes, of the same jobs: a tag's signed, a dry run's as built.
dry, tag = "needs.prepare.outputs.dry_run == 'true'", "needs.prepare.outputs.dry_run != 'true'"
assert gate.down == [("dist-macos", dry), ("signed-macos-tarballs", tag), ("desktop-macos", None)], gate.down
assert {("dist-macos", dry), ("signed-macos-tarballs", tag), ("desktop-*", None)} <= set(jobs["sums"].down)
assert name not in before(jobs, "sign-macos-tarballs") | before(jobs, "desktop")
# Never one that waits for a password.
assert "sudo softwareupdate" not in text and "sudo -n softwareupdate" in gate.text
for dry in ("true", "false"):
    assert run(jobs, {}, dry)[name] == "success", dry
    # A dry run's sign-macos-tarballs is skipped as it is.
    for needed in ("desktop",) if dry == "true" else ("desktop", "sign-macos-tarballs"):
        for how in ("failure", "cancelled", "skipped"):
            assert run(jobs, {needed: how}, dry)[name] == "skipped", (needed, how, dry)
    for how in ("failure", "cancelled", "skipped"):
        got = run(jobs, {name: how}, dry)
        assert {got[n] for n in ("sums", "attest", "draft-release")} == {"skipped"}, (how, dry, got)
# What a signing job does check of them: Pill.app's signatures, the dictation
# worker's exact entitlement with them, before it is sent to Apple.
sign = [s for s in re.split(r"^      - ", jobs["desktop"].text, flags=re.M) if s.startswith("name: Sign, notarize and make the disk image (macOS)\n")]
assert len(sign) == 1
order = ['codesign --verify --strict --deep --verbose=2 "$app"\n', 'bash pill/scripts/check-macos-signatures.sh --app "$app"\n', 'notarize "$RUNNER_TEMP/Pill.zip"\n']
at = [sign[0].find("\n          " + line) for line in order]
assert -1 < at[0] < at[1] < at[2], at
assert sign[0].count("check-macos-signatures.sh") == 1
PY

exits "release.yml: the brand icon gate is on the released commit, and nothing is released without it" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" <<'PY'
import re, sys
from graph import read, run
jobs, text = read(sys.argv[1])
gate = jobs["brand-icons"]
assert gate.cond is None and gate.needs == ["prepare"] and not gate.up and not gate.down
assert "          ref: ${{ needs.prepare.outputs.commit_sha }}\n" in gate.text
# The gate alone, whole: nothing before it, after it or beside it on its line.
assert re.findall(r"^        run: (.*)$", gate.text, re.M) == ["node pill/scripts/check-brand-icons.mjs"]
for word in ("secrets.", "permissions:", "environment:", "actions/cache", "GITHUB_TOKEN", "github.token", "inputs.", "        if:"):
    assert word not in gate.text, word
for dry in ("true", "false"):
    for how in ("failure", "cancelled", "skipped"):
        got = run(jobs, {"brand-icons": how}, dry)
        assert {got[n] for n in ("sums", "attest", "draft-release")} == {"skipped"}, (how, dry, got)
PY

exits "release.yml, harness-smoke.yml: each secret is its environment's, and only the jobs that need it have it" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" "$smoke_workflow" <<'PY'
import re, sys
from graph import read
jobs, text = read(sys.argv[1])
built_with = ("PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET", "PILL_TELEGRAM_API_ID", "PILL_TELEGRAM_API_HASH")
compiles = {"build", "build-macos", "rebuild", "rebuild-macos"}
environments = lambda text: re.findall(r"^    environment:(.*)$", text, re.M)
secrets = lambda text: set(re.findall(r"\bsecrets\b[^\s}]*", text))
named = lambda j: environments(j.text)
secret = lambda j: secrets(j.text)

# No secret above the jobs, where every one of them would have it.
assert not re.search(r"\bsecrets\b", text.split("\njobs:\n", 1)[0])
# prepare waits for the reviewer of a release started by hand, and has no secret.
assert named(jobs["prepare"]) == [" ${{ github.event_name == 'workflow_dispatch' && inputs.mode == 'release' && 'release-trigger' || '' }}"], named(jobs["prepare"])
assert not secret(jobs["prepare"]), secret(jobs["prepare"])
for name, j in jobs.items():
    if name in compiles:
        assert named(j) == [" release-build"], (name, named(j))
        assert secret(j) == {f"secrets.{s}" for s in built_with}, (name, secret(j))
        continue
    for word in ("release-build", *built_with):
        assert word not in j.text, f"{name}: {word}"
assert compiles | {"sign-macos-tarballs", "desktop", "harness-smoke"} == {n for n, j in jobs.items() if secret(j)}
assert {n for n, j in jobs.items() if named(j)} == compiles | {"prepare", "sign-macos-tarballs", "desktop"}

# The four check both before anything else, alike, and whatever the leg.
checks = {}
for name in compiles:
    steps = re.split(r"^      - ", jobs[name].text.split("\n    steps:\n", 1)[1], flags=re.M)[1:]
    first, rest = steps[:2], "".join(steps[2:])
    assert [s.split("\n", 1)[0] for s in first] == ["name: Antigravity's client secret is set", "name: Pill's Telegram app is set"], (name, first)
    for step in first:
        assert not re.search(r"^        (if|uses|shell|continue-on-error):", step, re.M), (name, step)
        assert "          DRY_RUN: ${{ needs.prepare.outputs.dry_run }}\n" in step and "the release-build environment" in step, (name, step)
    assert "prepare" in jobs[name].needs
    assert re.findall(r"secrets\.(\w+)", "".join(first)) == list(built_with), name
    assert "actions/checkout@" in rest and "setup-rust.sh" in rest and "build-release.sh" in rest, name
    checks[name] = first
assert all(c == checks["build"] for c in checks.values()), "the four jobs' checks differ"

# The live harness smoke: its one job's key, asked of whoever calls it.
smoke = "".join(l for l in open(sys.argv[2], encoding="utf-8") if not l.lstrip().startswith("#"))
top, body = smoke.split("\njobs:\n", 1)
assert re.findall(r"^  (\S.*)$", body, re.M) == ["smoke:"], "more than one job"
assert environments(body) == [" harness-smoke"], environments(body)
assert secrets(body) == {"secrets.OPENROUTER_API_KEY"} and "secrets." not in top
called = top.split("\n  workflow_call:\n", 1)[1].split("\n  workflow_dispatch:\n", 1)[0]
assert called.endswith("\n    secrets:\n      OPENROUTER_API_KEY:\n        required: true"), called
caller = jobs["harness-smoke"].text
assert "    uses: ./.github/workflows/harness-smoke.yml\n" in caller
assert caller.split("\n    secrets:\n", 1)[1].strip() == "OPENROUTER_API_KEY: ${{ secrets.OPENROUTER_API_KEY }}", caller
PY

exits "release.yml: the provenance attested is the provenance released" 0 env PYTHONPATH="$tmp" PYTHONDONTWRITEBYTECODE=1 python3 - "$workflow" <<'PY'
import re, sys
from graph import read
jobs, text = read(sys.argv[1])
attest, draft = jobs["attest"], jobs["draft-release"]
# Attested from release-dist, which it is never added to: an artifact of its own.
assert attest.down == [("release-dist", None)] and attest.up == {"release-attestation"}, (attest.down, attest.up)
steps = [attest.text.index(w) for w in ("actions/attest-build-provenance@", "        id: provenance\n", '          subject-path: "dist/*"\n', "      - name: The provenance bundle\n", "actions/upload-artifact@")]
assert steps == sorted(steps), steps
assert "          BUNDLE: ${{ steps.provenance.outputs.bundle-path }}\n" in attest.text
assert "          path: slsa-provenance.sigstore.json\n" in attest.text
# Drafted beside what it attests, and taken by no other job.
assert ("release-attestation", None) in draft.down and "attest" in draft.needs
assert [n for n, j in jobs.items() if any(w == "release-attestation" for w, _ in j.down)] == ["draft-release"]
took = [s for s in re.split(r"^      - ", draft.text, flags=re.M) if "name: release-attestation" in s]
assert len(took) == 1 and "          path: dist\n" in took[0]
assert draft.text.index("[ -s dist/slsa-provenance.sigstore.json ]") < draft.text.index("gh release create")
assert draft.text.rstrip().endswith(" dist/*")
PY

exits "release.yml, mirror.yml, deploy-app-pages.yml: a release is the default branch's, or its own release branch's" 0 python3 - "$repo/.github/workflows" <<'PY'
import re, sys
def steps(name):
    """Every step of a workflow, by name, with no comment lines."""
    text = "".join(l for l in open(f"{sys.argv[1]}/{name}", encoding="utf-8") if not l.lstrip().startswith("#"))
    found = {}
    for step in re.split(r"^      - ", text, flags=re.M)[1:]:
        title = re.match(r"name: (.*)\n", step)
        if title:
            assert title.group(1) not in found or name != "mirror.yml", title.group(1)
            found.setdefault(title.group(1), step)
    return text, found

semver = r"[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$ ]]"
main = "refs/remotes/origin/$DEFAULT_BRANCH"
by_tag = "The tag is on the default branch or its release branch, and signed by a maintainer if signed at all"
checks = (
    # The step, the tag as it names it, the commit, the default branch.
    ("release.yml", "The tag is signed by a maintainer and on the default branch or its release branch", "$GITHUB_REF_NAME", "$GITHUB_SHA", f'"{main}"', "github.event_name == 'push'"),
    ("release.yml", "The commit is on the default branch or its release branch and the version is free", "$TAG", "$GITHUB_SHA", f'"{main}"', "github.event_name == 'workflow_dispatch' && inputs.mode == 'release'"),
    ("mirror.yml", by_tag, "$TAG", "$tag_sha", "HEAD", None),
    ("deploy-app-pages.yml", by_tag, "$TAG", "$tag_sha", "HEAD", None),
)
for name, title, tag, commit, default, when in checks:
    step = steps(name)[1][title]
    said = re.search(r"^        if: (.*)$", step, re.M)
    assert (said and said.group(1)) == when, (name, title, said)
    assert "continue-on-error" not in step
    # The tag's form, then the default branch, then the release branch of that
    # very name, fetched, and its history the default branch's.
    order = [
        f'[[ "{tag}" =~ ^v{semver}',
        f'git merge-base --is-ancestor "{commit}" {default}',
        f'git fetch --no-tags origin "+refs/heads/release/{tag}:refs/remotes/origin/release/{tag}"',
        f'git merge-base --is-ancestor "{commit}" "refs/remotes/origin/release/{tag}"',
        f'git merge-base {default} "{commit}" >/dev/null',
    ]
    at = [step.find(o) for o in order]
    assert -1 not in at and at == sorted(at), (name, title, at)
    assert all(step.count(o) == 1 for o in order), (name, title)
    # A Redpill tag has no release branch.
    redpill = step.find(f'<<<"{tag}")" != *redpill* ]]')
    assert at[0] < redpill < at[2], (name, title, "redpill")
    for branch in re.findall(r"refs/(?:heads|remotes/origin)/release/([^\s:\"]*)", step):
        assert branch == tag, (name, title, branch)

for name in ("release.yml", "mirror.yml", "deploy-app-pages.yml"):
    text, found = steps(name)
    # Never a pattern of release branches, and no short name of a remote's
    # branch: a tag of that name is read before it.
    for branch in re.findall(r"refs/(?:heads|remotes/origin)/release/([^\s:\"]*)", text):
        assert branch in ("$TAG", "$tag", "$GITHUB_REF_NAME"), (name, branch)
    assert not re.search(r"(?<!refs/remotes/)\borigin/", text), f"{name}: a short origin/ name"
    # The maintainers' keys: read once, from the default branch.
    keys = [l.strip() for l in text.splitlines() if re.search(r"\b(cp|cat|git show|git checkout|git restore)\b.*maintainers_allowed_signers", l)]
    if name == "release.yml":
        assert keys == [f'git show "{main}:pill/scripts/maintainers_allowed_signers" >"$signers"'], keys
    else:
        assert keys == ['cp pill/scripts/maintainers_allowed_signers "$signers"'], keys
        # The checkout those are of, which nothing moves.
        trusted = text[:text.index(keys[0])].rsplit("actions/checkout@", 1)[1]
        assert "          ref: ${{ github.event.repository.default_branch }}\n" in trusted and "          fetch-depth: 0\n" in trusted, name
        assert not re.search(r"\bgit (checkout|switch|reset|restore|merge|pull)\b(?!-)", text), name
    assert text.count("gpg.ssh.allowedSignersFile=") == text.count('gpg.ssh.allowedSignersFile="$signers"') == 1, name

# Started by hand, only the branch it runs from is asked about, by its name.
by_hand = steps("release.yml")[1][checks[1][1]]
assert re.findall(r"^          (?:el)?if (.*); then$", by_hand, re.M) == ['[ "${GITHUB_REF:-}" = "refs/heads/$DEFAULT_BRANCH" ]', '[ "${GITHUB_REF:-}" = "refs/heads/release/$TAG" ]']
assert re.search(r"^          else\n            echo \"::error::[^\n]*; exit 1\n          fi$", by_hand, re.M)

version = steps("release.yml")[1]["Version"]
order = ["*redpill*", f'[[ "$version" =~ ^{semver}', '[ "$GITHUB_REF" = "refs/heads/$DEFAULT_BRANCH" ] || [ "$GITHUB_REF" = "refs/heads/release/$tag" ] \\\n', '[ "$INPUT_COMMIT" = "$GITHUB_SHA" ]']
at = [version.find(o) for o in order]
assert -1 not in at and at == sorted(at), at
assert version.count("=~ ^[0-9]+") == version.count(f'[[ "$version" =~ ^{semver}') == 2
PY

# ------------------------------------------------ the compare steps, run
step() { # <workflow> <job> <step>: its run block
  awk -v j="  $2:" -v s="      - name: $3" '
    $0 == j { in_job = 1; next }
    in_job && /^  [^ #]/ { exit }
    in_job && $0 == s { f = 1; next }
    f && /^      - / { exit }
    f && /^        run: \|$/ { r = 1; next }
    r && /^        [^ ]/ { exit }
    r { sub(/^          /, ""); print }' "$1"
}
step "$workflow" reproduce "Byte for byte" >"$tmp/compare.sh"
if [ -s "$tmp/compare.sh" ] && bash -n "$tmp/compare.sh"; then ok "reproduce: its step is found"; else bad "reproduce: its step is found"; fi
rt="$tmp/rt"
sides() { # both sides, the same five tarballs and web UI
  rm -rf "$rt"; mkdir -p "$rt/first" "$rt/second"
  local on
  for on in linux-x86_64 linux-aarch64 macos-aarch64 macos-x86_64 macos-universal; do
    printf 'bytes of %s' "$on" | tee "$rt/first/pill-v1.2.3-$on.tar.gz" >"$rt/second/pill-v1.2.3-$on.tar.gz"
  done
  printf 'the web ui' | tee "$rt/first/pill-web-ui-v1.2.3.zip" >"$rt/second/pill-web-ui-v1.2.3.zip"
}
compare() { (cd "$tmp" && env RUNNER_TEMP="$rt" GITHUB_STEP_SUMMARY="$tmp/summary" VERSION=1.2.3 bash -e "$tmp/compare.sh"); }
sides
exits "reproduce: the same bytes pass" 0 compare
for f in "$rt/first"/*; do
  n="$(basename "$f")"
  for side in first second; do
    sides; printf x >>"$rt/$side/$n"
    exits "reproduce: one byte more in the $side $n" 1 compare
    sides; rm "$rt/$side/$n"
    exits "reproduce: no $side $n" 1 compare
  done
  sides; rm "$rt/first/$n" "$rt/second/$n"
  exits "reproduce: $n on neither side" 1 compare
done
sides; echo x >"$rt/first/more"; echo x >"$rt/second/more"
exits "reproduce: a file more on both sides" 1 compare
sides; rm -f "$rt/first"/* "$rt/second"/*
exits "reproduce: two empty sides" 1 compare
sides; rm -rf "$rt/second"
exits "reproduce: no second side" 1 compare
sides; for s in first second; do mv "$rt/$s/pill-v1.2.3-macos-universal.tar.gz" "$rt/$s/pill-v1.2.2-macos-universal.tar.gz"; done
exits "reproduce: another version's on both sides" 1 compare

# The secrets' checks, run as each compiling job does, with no program on PATH:
# in the bare container they come before any is installed.
for j in build build-macos rebuild rebuild-macos; do
  step "$workflow" "$j" "Antigravity's client secret is set" >"$tmp/check-ag.sh"
  step "$workflow" "$j" "Pill's Telegram app is set" >"$tmp/check-tg.sh"
  if [ -s "$tmp/check-ag.sh" ] && [ -s "$tmp/check-tg.sh" ]; then ok "$j: its secrets' checks are found"; else bad "$j: its secrets' checks are found"; fi
  check() { # <ag|tg> <dry run> <env...>
    local which="$1" dry="$2"; shift 2
    env -i PATH=/nonexistent DRY_RUN="$dry" "$@" "$BASH" --noprofile --norc -exo pipefail "$tmp/check-$which.sh"
  }
  says() { if grep -q "^::$1::.*the release-build environment" "$tmp/out"; then ok "  ... with ${1/#error/an error}"; else bad "  ... with $1: $(cat "$tmp/out")"; fi; }
  for dry in true false; do
    exits "$j: Antigravity's secret set (dry run: $dry)" 0 check ag "$dry" AG_SECRET=sentinel-value
    cat "$tmp/out" "$tmp/err" >"$tmp/said"
    exits "$j: Telegram's app set (dry run: $dry)" 0 check tg "$dry" TG_ID=sentinel-value TG_HASH=sentinel-value
    cat "$tmp/out" "$tmp/err" >>"$tmp/said"
    want=1 how=error; [ "$dry" = false ] || want=0 how=warning
    exits "$j: no Antigravity secret (dry run: $dry)" "$want" check ag "$dry" AG_SECRET=; says "$how"
    for given in "TG_ID= TG_HASH=" "TG_ID=sentinel-value TG_HASH=" "TG_ID= TG_HASH=sentinel-value"; do
      # shellcheck disable=SC2086
      exits "$j: Telegram's app with ${given//sentinel-value/x} (dry run: $dry)" "$want" check tg "$dry" $given; says "$how"
      cat "$tmp/out" "$tmp/err" >>"$tmp/said"
    done
    if grep -q sentinel-value "$tmp/said"; then bad "  ... no value printed: $(cat "$tmp/said")"; else ok "  ... no value printed, under bash -x too"; fi
  done
done

# attest's bundle step, on bundles made here: one, of every file there is.
step "$workflow" attest "The provenance bundle" >"$tmp/bundle.sh"
if [ -s "$tmp/bundle.sh" ] && bash -n "$tmp/bundle.sh"; then ok "attest: its bundle step is found"; else bad "attest: its bundle step is found"; fi
bt="$tmp/attest"
bundle_of() { # <file...>: a bundle of dist's files named
  python3 - "$bt/attestation.json" "$bt/dist" "$@" <<'PY'
import base64, hashlib, json, sys
out, dist, *names = sys.argv[1:]
subject = [{"name": n, "digest": {"sha256": hashlib.sha256(open(f"{dist}/{n}", "rb").read()).hexdigest()}} for n in names]
payload = base64.b64encode(json.dumps({"_type": "https://in-toto.io/Statement/v1", "subject": subject}).encode()).decode()
bundle = {"mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json", "verificationMaterial": {}, "dsseEnvelope": {"payload": payload, "payloadType": "application/vnd.in-toto+json", "signatures": [{"sig": "x"}]}}
with open(out, "w") as f:
    f.write(json.dumps(bundle) + "\n")
PY
}
bundle_step() { # <the bundle's path>
  rm -f "$bt/slsa-provenance.sigstore.json"
  (cd "$bt" && env RUNNER_TEMP="$bt" BUNDLE="$1" bash -e "$tmp/bundle.sh")
}
no_bundle() { if [ ! -e "$bt/slsa-provenance.sigstore.json" ]; then ok "  ... none is released"; else bad "  ... one is released"; fi; }
mkdir -p "$bt/dist"
for f in SHA256SUMS a.tar.gz 'b c.dmg'; do printf 'bytes of %s' "$f" >"$bt/dist/$f"; done
bundle_of SHA256SUMS a.tar.gz 'b c.dmg'
exits "attest: a bundle of every file" 0 bundle_step "$bt/attestation.json"
if cmp -s "$bt/attestation.json" "$bt/slsa-provenance.sigstore.json"; then ok "  ... released as it is"; else bad "  ... released as it is"; fi
bundle_of SHA256SUMS a.tar.gz
exits "attest: a bundle that leaves a file out" 1 bundle_step "$bt/attestation.json"; no_bundle
bundle_of SHA256SUMS a.tar.gz 'b c.dmg'; printf x >>"$bt/dist/a.tar.gz"
exits "attest: a bundle of other bytes" 1 bundle_step "$bt/attestation.json"; no_bundle
bundle_of SHA256SUMS a.tar.gz 'b c.dmg'; cp "$bt/attestation.json" "$bt/one"; cat "$bt/one" >>"$bt/attestation.json"
exits "attest: two bundles in one file" 1 bundle_step "$bt/attestation.json"; no_bundle
for said in '' '{}' 'not json' '[]' '{"mediaType":"application/json"}'; do
  printf '%s' "$said" >"$bt/attestation.json"
  exits "attest: a bundle that is '$said'" 1 bundle_step "$bt/attestation.json"; no_bundle
done
exits "attest: no bundle" 1 bundle_step "$bt/none"; no_bundle
exits "attest: no bundle named" 1 bundle_step ""; no_bundle

# The cosign that verifies Cua Driver: the pinned one, or none.
cg="$tmp/cosign"
mkdir -p "$cg/bin" "$cg/home"
cat >"$cg/bin/curl" <<'FAKE'
#!/bin/sh
while [ $# -gt 1 ]; do [ "$1" != -o ] || o="$2"; shift; done
echo "$1" >>"$CURL_LOG"
printf '#!/bin/sh\necho not the pinned one\n' >"$o"
FAKE
cp "$cg/bin/curl" "$cg/bin/cosign"; chmod 755 "$cg/bin/curl" "$cg/bin/cosign"
cosign_setup() { : >"$cg/env"; env PATH="$cg/bin:$PATH" HOME="$cg/home" CURL_LOG="$cg/log" GITHUB_ENV="$cg/env" bash "$repo/pill/scripts/ci/setup-cosign.sh"; }
exits "setup-cosign.sh: a download that is not the pinned one" 1 cosign_setup
if [ ! -s "$cg/env" ] && [ -z "$(ls -A "$cg/home/.local/cosign")" ]; then ok "  ... is not installed, nor one on PATH taken"; else bad "  ... $(cat "$cg/env") $(ls -A "$cg/home/.local/cosign")"; fi
printf '#!/bin/sh\n' >"$cg/home/.local/cosign/cosign"
exits "setup-cosign.sh: one there already that is not the pinned one" 1 cosign_setup
if [ ! -s "$cg/env" ] && sort -u "$cg/log" | grep -qx 'https://github.com/sigstore/cosign/releases/download/v[0-9.]*/cosign-[a-z]*-[a-z0-9]*'; then ok "  ... is not taken, and the official release's is fetched"; else bad "  ... $(cat "$cg/env" "$cg/log")"; fi
exits "setup-cosign.sh: its pins are the integration's" 0 python3 - "$repo" <<'PY'
import json, re, sys
script = open(f"{sys.argv[1]}/pill/scripts/ci/setup-cosign.sh").read()
pin = json.load(open(f"{sys.argv[1]}/pill/plugins/integrations/cosign/pill-plugin.json"))["install"]
assert f"\nversion={pin['version']}\n" in script
ours = dict(re.findall(r"on=(\S+); sum=([0-9a-f]{64}) ;;", script))
theirs = {pin["download_urls"][k].rsplit("/cosign-", 1)[1]: v for k, v in pin["sha256"].items()}
assert len(ours) == 4 and ours == theirs, (ours, theirs)
PY

# The gh that checks provenance in mirror.yml: the pinned one, or none, and
# never one older than the fix of --signer-workflow (GHSA-wjmr-j3rp-mh2g).
hg="$tmp/gh"
mkdir -p "$hg/bin" "$hg/home"
cp "$cg/bin/curl" "$hg/bin/curl"; cp "$cg/bin/curl" "$hg/bin/gh"
gh_setup() { : >"$hg/path"; env PATH="$hg/bin:$PATH" HOME="$hg/home" CURL_LOG="$hg/log" GITHUB_PATH="$hg/path" bash "$repo/pill/scripts/ci/setup-gh.sh"; }
exits "setup-gh.sh: a download that is not the pinned one" 1 gh_setup
if [ ! -s "$hg/path" ] && [ ! -e "$hg/home/.local/gh" ]; then ok "  ... is not installed, nor one on PATH taken"; else bad "  ... $(cat "$hg/path")"; fi
if grep -qx 'https://github.com/cli/cli/releases/download/v[0-9.]*/gh_[0-9.]*_linux_[a-z0-9]*\.tar\.gz' "$hg/log"; then ok "  ... the official release's is fetched"; else bad "  ... $(cat "$hg/log")"; fi
exits "setup-gh.sh: its pins are the integration's, and past the fix" 0 python3 - "$repo" <<'PY'
import json, re, sys
script = open(f"{sys.argv[1]}/pill/scripts/ci/setup-gh.sh").read()
pin = json.load(open(f"{sys.argv[1]}/pill/plugins/integrations/github/pill-plugin.json"))["install"]
assert f"\nversion={pin['version']}\n" in script
assert tuple(map(int, pin["version"].split("."))) >= (2, 102, 0), pin["version"]
ours = {f"gh_{pin['version']}_{on}.tar.gz": s for on, s in re.findall(r"on=(\S+); sum=([0-9a-f]{64}) ;;", script)}
theirs = {pin["download_urls"][k].rsplit("/", 1)[1]: v for k, v in pin["sha256"].items() if k.startswith("linux_")}
assert len(ours) == 2 and ours == theirs, (ours, theirs)
PY
exits "mirror.yml: checks provenance with that gh, its version said again there" 0 python3 - "$repo/.github/workflows/mirror.yml" <<'PY'
import re, sys
text = "".join(l for l in open(sys.argv[1], encoding="utf-8") if not l.lstrip().startswith("#"))
setup = text.index("\n          bash pill/scripts/ci/setup-gh.sh\n")
assert not re.search(r"apt-install\.sh .*\bgh\b", text), "apt's gh"
assert setup < text.index("gh release view") and setup < text.index("gh attestation verify")
floor = text.index("sort -V | head -n 1)\" = 2.102.0 ]")
assert text.index("- name: Verify the manifest and every artifact") < floor < text.index("gh attestation verify") < text.index("- name: Mirror to R2")
PY

# build-release.sh: Cua Driver's provenance is required when asked for, and
# anything else said is refused rather than read as off.
mkdir -p "$tmp/web/assets" "$tmp/rustbin"; echo x >"$tmp/web/index.html"
# The plan asks rustc for its sysroot and commit: no Rust needed.
printf '#!/bin/sh\n[ "$1" = --print ] && echo /rh/t || echo "commit-hash: c0ffee"\n' >"$tmp/rustbin/rustc"
chmod +x "$tmp/rustbin/rustc"
cua_mode() { # <PILL_CUA_SIGSTORE, or - for unset>
  if [ "$1" = - ]; then set -- -u PILL_CUA_SIGSTORE; else set -- PILL_CUA_SIGSTORE="$1"; fi
  env "$@" PATH="$tmp/rustbin:$PATH" SOURCE_DATE_EPOCH=1700000000 PILL_RELEASE_PLAN_ONLY=1 bash "$repo/pill/scripts/build-release.sh" 1.2.3 linux "$tmp/web" "$tmp/plan"
}
for said in "-:--no-sigstore" ":--no-sigstore" "off:--no-sigstore" "0:--no-sigstore" "require:--require-sigstore" "1:--require-sigstore"; do
  exits "build-release.sh: PILL_CUA_SIGSTORE '${said%%:*}'" 0 cua_mode "${said%%:*}"
  if grep -qxF "cua-driver provenance: ${said#*:}" "$tmp/out"; then ok "  ... ${said#*:}"; else bad "  ... $(cat "$tmp/out")"; fi
done
for said in Require true yes auto; do exits "build-release.sh: PILL_CUA_SIGSTORE '$said' is refused" 2 cua_mode "$said"; done
fetches="$(grep -c 'sync-cua-driver.sh" --fetch' "$repo/pill/scripts/build-release.sh")"
given_it="$(grep -c 'sync-cua-driver.sh" --fetch .* "$cua_sigstore"; then$' "$repo/pill/scripts/build-release.sh")"
if [ "$fetches" = 2 ] && [ "$given_it" = 2 ]; then ok "build-release.sh: every fetch is given it"; else bad "build-release.sh: $given_it of $fetches fetches are given it"; fi

# The gate's scope step, run on a stand-in checkout: what the live channel says is
# compared with the commit; a channel that does not answer, or says nothing a
# commit can be read from, tries every built-in.
step "$workflow" connect-matrix "What changed since the live release" >"$tmp/scope.sh"
mkdir -p "$tmp/scope-bin"
cat >"$tmp/scope-bin/curl" <<'FAKE'
#!/bin/sh
case "$*" in *" https://releases.pill.dev/channels/stable.json") ;; *) echo "unexpected: $*" >&2; exit 99 ;; esac
[ "$LIVE" != down ] || exit 22
printf '%s' "$LIVE"
FAKE
chmod +x "$tmp/scope-bin/curl"
sg="$tmp/scope-repo"
mkdir -p "$sg/pill/plugins/integrations/exa"
sgit() { git -C "$sg" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false "$@"; }
git init -q "$sg"
echo 1 >"$sg/README.md"; sgit add README.md; sgit commit -q -m 1; sg_base="$(sgit rev-parse HEAD)"
echo 2 >"$sg/README.md"; sgit add README.md; sgit commit -q -m 2; sg_docs="$(sgit rev-parse HEAD)"
echo '{}' >"$sg/pill/plugins/integrations/exa/pill-plugin.json"; sgit add pill/plugins; sgit commit -q -m 3; sg_one="$(sgit rev-parse HEAD)"
scope_step() { # <live> <commit>
  : >"$tmp/gh-out"
  # This checkout's script, reading the stand-in's history.
  sed "s#bash pill/scripts/release-connect-gate.sh scope#bash $repo/pill/scripts/release-connect-gate.sh scope --repo $sg#" "$tmp/scope.sh" >"$tmp/scope-run.sh"
  (cd "$sg" && env PATH="$tmp/scope-bin:$PATH" LIVE="$1" COMMIT="$2" GITHUB_OUTPUT="$tmp/gh-out" GITHUB_STEP_SUMMARY="$tmp/summary" bash -e "$tmp/scope-run.sh")
}
scoped() { if [ "$(cat "$tmp/gh-out")" = "scope=$2" ]; then ok "  ... $1"; else bad "  ... $1: $(cat "$tmp/gh-out")"; fi; }
exits "connect-matrix: only documents changed" 0 scope_step "{\"commit\":\"$sg_base\"}" "$sg_docs"; scoped "not due" skip
exits "connect-matrix: a built-in changed" 0 scope_step "{\"commit\":\"$sg_base\"}" "$sg_one"; scoped "that one" exa
for live in down '' '{}' 'not json' '{"commit":null}' '{"commit":"ffffffffffffffffffffffffffffffffffffffff"}'; do
  exits "connect-matrix: the live channel says '$live'" 0 scope_step "$live" "$sg_docs"; scoped "every built-in" all
done

# What a release needs of the mobile apps, on a stand-in checkout: compared with
# the stable release before it by version, wherever its tag is.
step "$workflow" prepare "What the release needs of the mobile apps" >"$tmp/mobile-release.sh"
mr="$tmp/mobile-release-repo"
mkdir -p "$mr/pill/mobile/ios" "$mr/pill/client/app/src" "$tmp/mr-temp"
mgit() { git -C "$mr" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false "$@"; }
mcommit() { echo "$2" >"$mr/$1"; mgit add -A; mgit commit -q -m x; mgit rev-parse HEAD; }
git init -q "$mr"
mr_first="$(mcommit pill/client/app/src/a.ts 1)"
mr_app="$(mcommit pill/mobile/ios/a.swift 1)"; mgit tag v1.0.9
# On a branch of its own, as a release cut from an earlier commit is.
mgit checkout -q -b side; mcommit README.md 1 >/dev/null; mgit tag v1.0.10; mgit checkout -q -
mgit tag v1.1.0-rc.1; mgit tag v1.0.10-redpill.3; mgit tag v9.0.0; mgit tag vnext
mr_web="$(mcommit pill/client/app/src/a.ts 2)"
mr_ios="$(mcommit pill/mobile/ios/a.swift 2)"
mobile_release() { # <version> <commit>
  : >"$tmp/gh-out"; : >"$tmp/summary"
  sed "s#node pill/scripts/classify-mobile-release.mjs#node $repo/pill/scripts/classify-mobile-release.mjs --repo $mr#" "$tmp/mobile-release.sh" >"$tmp/mobile-release-run.sh"
  (cd "$mr" && env VERSION="$1" GITHUB_SHA="$2" RUNNER_TEMP="$tmp/mr-temp" GITHUB_OUTPUT="$tmp/gh-out" GITHUB_STEP_SUMMARY="$tmp/summary" bash -e "$tmp/mobile-release-run.sh")
}
mobile_said() { # <what> <since> <classification> <native> <foss>
  if [ "$(cat "$tmp/gh-out")" = "since=$2
classification=$3
native_required=$4
foss_store_update_required=$5" ]; then ok "  ... $1"; else bad "  ... $1: $(cat "$tmp/gh-out")"; fi
  if grep -qF "| classification | \`$3\` |" "$tmp/summary" && grep -qF "| Since ${2:-none} | |" "$tmp/summary"; then ok "  ... and in the summary"; else bad "  ... and in the summary: $(cat "$tmp/summary")"; fi
}
exits "release.yml: the web UI alone changed since the last stable release" 0 mobile_release 1.1.0 "$mr_web"; mobile_said "no new app, but for F-Droid" v1.0.10 ota_only false true
exits "release.yml: an app changed" 0 mobile_release 1.1.0 "$mr_ios"; mobile_said "a new app" v1.0.10 native_required true true
exits "release.yml: a release candidate" 0 mobile_release 1.1.0-rc.2 "$mr_web"; mobile_said "is compared with the last stable one" v1.0.10 ota_only false true
exits "release.yml: a patch of an older line" 0 mobile_release 1.0.10 "$mr_app"; mobile_said "is compared with the one before it" v1.0.9 no_mobile_changes false false
exits "release.yml: the first release of all" 0 mobile_release 1.0.0 "$mr_first"; mobile_said "is compared with none, and says so" "" unknown unknown unknown
exits "release.yml: a commit that cannot be compared stops it" 1 mobile_release 1.1.0 0000000000000000000000000000000000000001

step "$vm_workflow" version Version >"$tmp/vm-version.sh"
vm_version() { # <version> <epoch>
  : >"$tmp/gh-out"
  (cd "$repo" && env GITHUB_OUTPUT="$tmp/gh-out" IN_VERSION="$1" IN_EPOCH="$2" bash -e "$tmp/vm-version.sh")
}
given() { if [ "$(cat "$tmp/gh-out")" = "$2" ]; then ok "  ... $1"; else bad "  ... $1: $(cat "$tmp/gh-out")"; fi; }
exits "vm-image.yml: a version and a time" 0 vm_version v1.2.3-rc.1 1700000000
given "handed on, without the v" "version=1.2.3-rc.1
epoch=1700000000"
for v in 1.2 1.2.3+x ../1.2.3 '1.2.3 ' '1.2.3;id' $'1.2.3\nepoch=1' $'x\n1.2.3'; do
  exits "vm-image.yml: version $(printf %q "$v") is refused" 1 vm_version "$v" 1700000000
  given "nothing handed on" ""
done
for e in soon -1 1.5 '1 2' $'1\nversion=9.9.9'; do
  exits "vm-image.yml: epoch $(printf %q "$e") is refused" 1 vm_version 1.2.3 "$e"
  given "nothing handed on" ""
done
step "$vm_workflow" image "Compare the two builds" >"$tmp/vm-compare.sh"
step "$vm_workflow" image "Build both roots" >"$tmp/vm-roots.sh"
for f in vm-compare vm-roots; do
  if [ -s "$tmp/$f.sh" ] && bash -n "$tmp/$f.sh"; then ok "vm-image.yml: the $f step is found"; else bad "vm-image.yml: the $f step is found"; fi
done
twins() { # <arch>: both builds, as build.sh leaves them
  local t f
  rm -rf "$rt"
  files=(vmlinux rootfs.img "pill-vm-image-v1.2.3-linux-$1.tar.gz" "pill-vm-source-v1.2.3-linux-$1.json")
  [ "$1" != x86_64 ] || files+=(bzImage)
  for t in a b; do
    mkdir -p "$rt/$t"
    for f in "${files[@]}"; do printf 'bytes of %s' "$f" >"$rt/$t/$f"; done
    [ "$1" != x86_64 ] || { head -c 514 /dev/zero; printf HdrS; } >"$rt/$t/bzImage"
    printf '{"bzimage_sha256": "%s"}' "$(sha256sum "$rt/$t/vmlinux" | cut -d' ' -f1)" >"$rt/$t/manifest.json"
    [ "$1" != x86_64 ] || printf '{"bzimage_sha256": "%s"}' "$(sha256sum "$rt/$t/bzImage" | cut -d' ' -f1)" >"$rt/$t/manifest.json"
  done
  files+=(manifest.json)
}
vm_compare() { (cd "$tmp" && env RUNNER_TEMP="$rt" GITHUB_STEP_SUMMARY="$tmp/summary" VERSION=1.2.3 ARCH="$1" bash -e "$tmp/vm-compare.sh"); }
nothing() { if [ -n "$(ls -A "$rt/dist" 2>/dev/null)" ]; then bad "  ... no image"; else ok "  ... no image"; fi; }
for a in x86_64 aarch64; do
  twins $a
  exits "vm-image.yml, $a: the same bytes pass" 0 vm_compare $a
  if [ "$(cd "$rt/dist" && echo *)" = "pill-vm-image-v1.2.3-linux-$a.tar.gz pill-vm-source-v1.2.3-linux-$a.json" ]; then ok "  ... the release's two files"; else bad "  ... the release's two files: $(ls "$rt/dist")"; fi
  for f in "${files[@]}"; do
    twins $a; printf x >>"$rt/b/$f"
    exits "vm-image.yml, $a: another $f" 1 vm_compare $a; nothing
    twins $a; rm "$rt/a/$f" "$rt/b/$f"
    exits "vm-image.yml, $a: $f in neither" 1 vm_compare $a; nothing
  done
  twins $a; rm -rf "$rt/b"
  exits "vm-image.yml, $a: no second build" 1 vm_compare $a; nothing
done
twins x86_64; for t in a b; do printf 'no kernel' >"$rt/$t/bzImage"; done
exits "vm-image.yml: a bzImage that is none, in both" 1 vm_compare x86_64; nothing
# The roots' step: each around its own kernel, at once or one after the other,
# and either one failing fails it.
mkdir -p "$tmp/roots/pill/crates/node/vm/image" "$tmp/mem"
cat >"$tmp/roots/pill/crates/node/vm/image/build.sh" <<'FAKE'
while [ $# -gt 0 ]; do case "$1" in --kernel) k="$2" ;; --out) o="$2" ;; esac; shift 2; done
echo "$(basename "$k") $(basename "$o")" >>"$ROOTS"
[ "$(basename "$o")" != "${FAIL_TWIN:-}" ] || { echo "it broke"; exit 3; }
echo built
FAKE
for mem in 16 32; do
  # The step reads /proc/meminfo: this machine's stands aside for a given one.
  printf 'MemTotal: %s kB\n' "$((mem * 1048576))" >"$tmp/mem/$mem"
  sed "s#/proc/meminfo#$tmp/mem/$mem#" "$tmp/vm-roots.sh" >"$tmp/vm-roots-$mem.sh"
  for bad_twin in "" a b; do
    rm -rf "$rt"; mkdir -p "$rt"; : >"$tmp/roots.log"
    exits "vm-image.yml: the roots, $mem GB${bad_twin:+, build $bad_twin failing}" "$([ -z "$bad_twin" ] && echo 0 || echo 1)" \
      env -C "$tmp/roots" ROOTS="$tmp/roots.log" FAIL_TWIN="$bad_twin" RUNNER_TEMP="$rt" VERSION=1.2.3 ARCH=x86_64 bash -e "$tmp/vm-roots-$mem.sh"
    [ -n "$bad_twin" ] || { if [ "$(sort "$tmp/roots.log" | tr '\n' ' ')" = "kernel-a a kernel-b b " ]; then ok "  ... each around its own kernel"; else bad "  ... each around its own kernel: $(cat "$tmp/roots.log")"; fi; }
  done
done

echo "release-workflows: $passed passed, $failed failed"
[ "$failed" = 0 ]
