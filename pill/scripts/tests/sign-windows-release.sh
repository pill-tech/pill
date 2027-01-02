#!/usr/bin/env bash
# Tests of pill/scripts/sign-windows-release.py, sign-windows-file.py and
# windows-files-list.py --no-uninstaller, offline, with nothing of Windows and
# no secret. The programs are fake-pe.py's. The signer is a stand-in that
# writes its signature at the end of a file, over what is before it, and checks
# it as Windows would (a file changed since is not Valid); AzureSignTool,
# CodeSignTool, signtool, PowerShell, 7z, msiextract, MpCmdRun and the Tauri CLI
# (which has Pill.exe signed again for each installer, and goes on, as makensis
# does, when the uninstaller could not be signed) are stand-ins too. Checks:
#   - the list with and without the uninstaller;
#   - one file: NSIS's .tmp, what each backend's tool is given, the timestamp
#     server and the tries at it, each refusal with the file left as it was, and
#     that no secret is printed or put where it may not be;
#   - a release: every file of it, the lists' sizes after signing, the hashes
#     from before, the offer of source naming the release, the checkout
#     untouched, the same bytes for the same signed files;
#   - each way it can fail, with nothing in --out-dir and nothing left beside it;
#   - the .ps1 entries: run under PowerShell where there is one (pwsh).
#
#   bash pill/scripts/tests/sign-windows-release.sh            all of it, its parts at once
#   bash pill/scripts/tests/sign-windows-release.sh <part>     files, release, inputs, packed or given
set -uo pipefail
# What ls and sort say is held to an order written here: the same one on every machine.
export LC_ALL=C
here="$(cd "$(dirname "$0")/.." && pwd)"
if [ "$#" -eq 0 ]; then
  # Each part has a folder of its own and shares nothing with the others.
  logs="$(mktemp -d "${TMPDIR:-/tmp}/pill-sign-windows-logs.XXXXXX")" || exit 1
  [ -n "$logs" ] || exit 1
  trap 'rm -rf "$logs"' EXIT
  parts=(files release inputs packed given) pids=() failed=0
  for part in "${parts[@]}"; do bash "$0" "$part" >"$logs/$part" 2>&1 & pids+=($!); done
  for i in "${!parts[@]}"; do
    wait "${pids[$i]}" || failed=1
    echo "-- ${parts[$i]}"; cat "$logs/${parts[$i]}"
  done
  exit "$failed"
fi
case "$1" in files | release | inputs | packed | given) part="$1" ;; *) echo "usage: sign-windows-release.sh [files|release|inputs|packed|given]" >&2; exit 2 ;; esac
pill="$(cd "$here/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-sign-windows-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
holds() { local name="$1"; shift; if "$@"; then ok "$name"; else bad "$name"; fi; }
lacks() { local name="$1"; shift; if "$@"; then bad "$name"; else ok "$name"; fi; }
says() { if grep -qF -- "$2" "$tmp/out"; then ok "$1"; else bad "$1: '$2' not in: $(tail -n 30 "$tmp/out")"; fi; }
pe() { python3 -I "$here/tests/fake-pe.py" "$@"; }
sha() { sha256sum "$1" | cut -d' ' -f1; }
size() { wc -c <"$1" | tr -d ' '; }

# Nothing of whoever runs this.
for v in $(compgen -e | grep -E '^(PILL_|AZURE_|TAURI_)'); do unset "$v"; done

target=x86_64-pc-windows-msvc
repo="$tmp/repo" tools="$tmp/tools" fake="$tmp/fake"
mkdir -p "$tools" "$fake"

# --- The stand-ins. ---
cat >"$fake/signature.py" <<'PY'
"""sign <file> <url> | verify <file>: a signature of the bytes before it."""
import base64, hashlib, json, os, sys
what, file = sys.argv[1:3]
MARK = b"\n# PILL-TEST-SIGNATURE "
env = os.environ.get
data = open(file, "rb").read()
body, mark, told = data.rpartition(MARK)
if what == "sign":
    name = os.path.basename(file)
    with open(env("FAKE") + "/signed", "a") as log:
        print(name, sys.argv[3], file=log)
    if env("LEAK"):
        print("signing with", env("LEAK"))
    left = env("FAKE") + "/transient"
    if os.path.exists(left):
        n = int(open(left).read())
        if n:
            open(left, "w").write(str(n - 1))
            # Half done, as a tool that signs and then timestamps leaves it; or gone.
            if env("TAKES_COPY"):
                os.remove(file)
            else:
                open(file, "ab").write(b"half a signature")
            sys.exit("SignTool Error: The specified timestamp server either could not be reached or returned an invalid response.")
    if env("FAIL_FOR") and env("FAIL_FOR") in name:
        sys.exit("SignTool Error: No certificates were found that met all the given criteria.")
    if env("SIGNS_NOTHING") and env("SIGNS_NOTHING") in name:
        sys.exit(0)
    if mark:
        sys.exit(f"{name} is signed already: signed twice")
    said = {"sha": hashlib.sha256(data).hexdigest(), "ts": not (env("NO_TIMESTAMP") and env("NO_TIMESTAMP") in name), "by": "Pill Technologies OÜ"}
    if env("OTHER_SIGNER") and env("OTHER_SIGNER") in name:
        said["by"] = "Somebody Else"
    if env("BROKEN_FOR") and env("BROKEN_FOR") in name:
        said["sha"] = "0" * 64
    open(file, "wb").write(data + MARK + json.dumps(said).encode())
else:
    said, end = json.JSONDecoder().raw_decode(told.decode("utf-8", "replace")) if mark else ({"ts": False, "by": ""}, 0)
    whole = mark and end == len(told) and said["sha"] == hashlib.sha256(body).hexdigest()
    status = "NotSigned" if not mark else "Valid" if whole else "HashMismatch"
    print(f"pill-signature status={status} timestamped={bool(said['ts'])} signer={base64.b64encode(said['by'].encode()).decode()}")
PY
cat >"$fake/sign" <<'SH2'
#!/bin/sh
# What may be done to what is still to be signed, while the first program is.
case "$1" in *cua-driver.exe) [ -z "$BEFOREHAND" ] || (cd "$TMPDIR"/pws-* && eval "$BEFOREHAND") ;; esac
# What a scanner may do to what is made already, while the last file is signed.
case "$1" in *install.ps1) [ -z "$MEANWHILE" ] || (cd "$DIST"/.signing-* && eval "$MEANWHILE") ;; esac
exec python3 -IS "$FAKE/signature.py" sign "$@"
SH2
cat >"$fake/verify" <<'SH2'
#!/bin/sh
exec python3 -IS "$FAKE/signature.py" verify "$@"
SH2
# Windows' own answer, and what runs a .ps1: its .py beside it, as it does.
cat >"$tools/powershell" <<'SH2'
#!/usr/bin/env bash
[ -z "${PSModulePath:-}" ] || [ "${*: -2:1}" != -Command ] || { echo "Get-AuthenticodeSignature: the module could not be loaded"; exit 1; }
while [ "$#" -gt 0 ]; do
  case "$1" in
    -NoProfile | -NonInteractive) shift ;;
    -ExecutionPolicy) shift 2 ;;
    -File) [ -f "$2" ] || exit 1; script="${2%.ps1}.py"; shift 2; exec "$PILL_PYTHON" -I "$script" "$@" ;;
    -Command)
      case "$2" in *'Get-AuthenticodeSignature -LiteralPath $env:PILL_WIN_VERIFY_PATH'*) ;; *) exit 1 ;; esac
      env >"$FAKE/verify.env"
      exec python3 -IS "$FAKE/signature.py" verify "$PILL_WIN_VERIFY_PATH" ;;
    *) exit 1 ;;
  esac
done
SH2
# Each signing tool writes down what it was given, and its environment, and signs.
cat >"$tools/AzureSignTool" <<'SH2'
#!/usr/bin/env bash
printf '%s\n' "${0##*/}" "$@" >"$FAKE/args"; env >"$FAKE/env"
exec python3 -IS "$FAKE/signature.py" sign "${!#}" x
SH2
cat >"$tools/signtool" <<'SH2'
#!/usr/bin/env bash
if [ "$1" = verify ]; then
  printf '%s\n' "$@" >"$FAKE/verify.args"
  said="$(python3 -IS "$FAKE/signature.py" verify "${!#}")"
  case "$said" in *status=Valid*timestamped=True*) exit 0 ;; *status=Valid*) echo "SignTool Warning: not timestamped"; exit 2 ;; *) echo "SignTool Error: $said"; exit 1 ;; esac
fi
printf '%s\n' "${0##*/}" "$@" >"$FAKE/args"; env >"$FAKE/env"
exec python3 -IS "$FAKE/signature.py" sign "${!#}" x
SH2
cat >"$tools/CodeSignTool" <<'SH2'
#!/usr/bin/env bash
printf '%s\n' "${0##*/}" "$@" >"$FAKE/args"; env >"$FAKE/env"
for a in "$@"; do case "$a" in -input_file_path=*) from="${a#*=}" ;; -output_dir_path=*) to="${a#*=}" ;; esac; done
# As SSL.com's own launchers: from CODE_SIGN_TOOL_PATH, which they do not quote, else from where it is run.
rm -f "$FAKE/conf"
for at in ${CODE_SIGN_TOOL_PATH:-.}; do [ -d "$at" ] || { echo "Error: Could not find or load main class"; exit 1; }; done
[ ! -f "$at/conf/code_sign_tool.properties" ] || cp "$at/conf/code_sign_tool.properties" "$FAKE/conf"
[ -z "${SAYS_DONE:-}" ] || { echo "Error: invalid otp"; exit 0; }
cp "$from" "$to/" && exec python3 -IS "$FAKE/signature.py" sign "$to/${from##*/}" x
SH2
# `cargo tauri bundle ...` in the copy of desktop/. $CHANGE is run in the folder
# the installer is unpacked to, with what a bad bundler would do.
cat >"$tools/cargo" <<'SH2'
#!/usr/bin/env bash
set -euo pipefail
if [ "$*" = "tauri --version" ]; then
  [ -z "${NO_TAURI:-}" ] || { echo "error: no such command: \`tauri\`" >&2; exit 101; }
  echo "tauri-cli ${TAURI_VERSION:-$TAURI_PIN}"
  exit
fi
echo "$*" >>"$FAKE/cargo.args"; pwd >"$FAKE/cargo.pwd"; env >"$FAKE/cargo.env"
[ "$1 $2" = "tauri bundle" ]
kind="$(printf '%s\n' "$@" | sed -n '/^--bundles$/{n;p;}')"
# Every --config over the one before, as Tauri merges them.
mapfile -t confs < <(printf '%s\n' "$@" | sed -n '/^--config$/{n;p;}')
jq -s 'reduce .[1:][] as $more (.[0]; . * $more)' tauri.windows.conf.json "${confs[@]}" >"$FAKE/$kind.json"
conf="$FAKE/$kind.json"
# Tauri reads each language's file from the app's folder.
while IFS= read -r from; do [ -f "$from" ] || { echo "no language file $from" >&2; exit 1; }; done < <(jq -r '.bundle.windows.nsis.customLanguageFiles // {} | .[]' "$conf")
[ -f ../crates/release/Cargo.toml ] && [ -f ../Cargo.toml ] || { echo "failed to load manifest" >&2; exit 1; }
mapfile -t sign < <(jq -r '.bundle.windows.signCommand | .cmd, .args[]' "$conf")
sign() { "${sign[@]/#%1/$1}"; }
rel="$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release"
held="$FAKE/held-$kind"; rm -rf "$held"
app="$held"; [ "$kind" = nsis ] || app="$held/PFiles64/Pill"
mkdir -p "$app" "$rel/bundle/$kind"
case " $* " in *" --no-binary-patching "*) ;; *) printf NSS >>"$rel/Pill.exe" ;; esac
sign "$rel/Pill.exe"
cp "$rel/Pill.exe" "$app/Pill.exe"
for f in binaries/*; do n="${f##*/}"; cp "$f" "$app/${n%-x86_64-pc-windows-msvc.exe}.exe"; done
while IFS=$'\t' read -r from to; do
  case "$from" in
    */) mkdir -p "$app/$to"; cp -R "$from." "$app/$to" ;;
    *) mkdir -p "$(dirname "$app/$to")"; cp "$from" "$app/$to" ;;
  esac
done < <(jq -r '.bundle.resources | to_entries[] | "\(.key)\t\(.value)"' "$conf")
version="$(jq -r .version "$conf")"
if [ "$kind" = nsis ]; then
  # The script it makes the installer from, and a file that includes, deeper in.
  mkdir -p "$rel/nsis/x64/pages"
  printf '\357\273\277Unicode true\n%s\n%s\n' '    RmDir /r "$APPDATA\${BUNDLEID}"' '    RmDir /r "$LOCALAPPDATA\${BUNDLEID}"' >"$rel/nsis/x64/installer.nsi"
  printf '\357\273\277%s\n' "${REMOVES:-  RMDir \"\$INSTDIR\"}" >"$rel/nsis/x64/pages/reinstall.nsh"
  [ -z "${NO_SCRIPT:-}" ] || rm "$rel/nsis/x64/installer.nsi"
  hooks="$(jq -r .bundle.windows.nsis.installerHooks "$conf")"
  cp "$(dirname "$hooks")/../resources/pill-files.json" "$app/pill-files.part.json"
  mkdir "$app/\$PLUGINSDIR"
  python3 -I "$FAKE_PE" "$app/\$PLUGINSDIR/System.dll" KERNEL32.dll
  sign "$app/\$PLUGINSDIR/System.dll"
  python3 -I "$FAKE_PE" "$FAKE/nst1A2B.tmp" KERNEL32.dll
  sign "$FAKE/nst1A2B.tmp" || echo "!uninstfinalize: a warning alone"
  mv "$FAKE/nst1A2B.tmp" "$app/uninstall.exe"
  made="$rel/bundle/nsis/Pill_${version}_x64-setup.exe"
  python3 -I "$FAKE_PE" "$made" KERNEL32.dll
else
  jq -r .bundle.windows.wix.version "$conf" >"$FAKE/wix.version"
  made="$rel/bundle/msi/Pill_${version}_x64_en-US.msi"
  printf '\320\317\021\340\241\261\032\341 an .msi' >"$made"
  cp "$made" "$held/Pill.msi"
fi
(cd "$app" && eval "${CHANGE:-:}")
[ "${UNSIGNED:-}" = "$kind" ] || sign "$made"
SH2
cat >"$tools/7z" <<'SH2'
#!/usr/bin/env bash
env >"$FAKE/7z.env"
for a in "$@"; do case "$a" in -o*) mkdir -p "${a#-o}" && cp -R "$FAKE/held-nsis/." "${a#-o}" ;; esac; done
SH2
cat >"$tools/msiextract" <<'SH2'
#!/usr/bin/env bash
[ "$1" = -C ] && cp -R "$FAKE/held-msi/." "$2"
SH2
cat >"$tools/MpCmdRun" <<'SH2'
#!/usr/bin/env bash
printf '%s\n' "$@" >"$FAKE/defender"
ls "$5" >"$FAKE/scanned"
[ -z "${INFECTED:-}" ] || { echo "Threat : Trojan:Win32/Test"; exit 2; }
[ -z "${TAKES_AWAY:-}" ] || rm "$5"/*.msi
SH2
chmod +x "$tools/"* "$fake/sign" "$fake/verify"

TAURI_PIN="$(sed -n 's/^TAURI_CLI_VERSION=//p' "$here/build-release.sh")"
export TAURI_PIN FAKE="$fake" FAKE_PE="$here/tests/fake-pe.py" PATH="$tools:$PATH" PILL_WIN_SIGN_RETRY_DELAY=0
test_signer=(PILL_WIN_SIGN_BACKEND=command PILL_WIN_SIGN_ALLOW_TEST_BACKEND=1 PILL_WIN_SIGN_COMMAND="$fake/sign" PILL_WIN_VERIFY_COMMAND="$fake/verify")

valid() { "$fake/verify" "$1" | grep -q 'status=Valid timestamped=True'; }
secret='s3cr3t/Value+1=' otp='totp+Secret/2=='

if [ "$part" = files ]; then
# --- The list. ---
mkdir -p "$tmp/list/binaries"
echo program >"$tmp/list/Pill.exe"; echo hub >"$tmp/list/binaries/pill-hub-$target.exe"; echo l >"$tmp/list/l"
echo '{"mainBinaryName": "Pill", "bundle": {"externalBin": ["binaries/pill-hub"], "resources": {"l": "notices/L"}}}' >"$tmp/list/conf.json"
listed() { python3 -I "$here/windows-files-list.py" "$@" "$tmp/list/conf.json" "$tmp/list" 1.2.3 "$target" "$tmp/list/Pill.exe" "$tmp/list/out.json" >"$tmp/out" 2>&1; }
holds "a list for the installer" listed
holds "  ... names the uninstaller, of no size" test "$(jq -c .files "$tmp/list/out.json")" = '{"Pill.exe":8,"notices/L":2,"pill-files.json":null,"pill-hub.exe":4,"uninstall.exe":null}'
holds "a list for the .msi" listed --no-uninstaller
holds "  ... names none, and all the rest" test "$(jq -c .files "$tmp/list/out.json")" = '{"Pill.exe":8,"notices/L":2,"pill-files.json":null,"pill-hub.exe":4}'
lacks "nor any other option" listed --uninstaller

# --- One file. ---
one() { # name exit-code [VAR=value]... -- argument...
  local name="$1" want="$2" got=0 set=()
  shift 2
  while [ "$1" != -- ]; do set+=("$1"); shift; done
  shift
  rm -f "$fake/signed" "$fake/args" "$fake/env" "$fake/verify.args" "$fake/verify.env"
  env "${set[@]}" python3 -I "$here/sign-windows-file.py" "$@" >"$tmp/out" 2>&1 || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want: $(cat "$tmp/out")"; fi
  if grep -q Traceback "$tmp/out"; then bad "  ... with no traceback: $(cat "$tmp/out")"; fi
}
f="$tmp/one/a b.exe"
fresh() { rm -rf "$tmp/one"; mkdir -p "$tmp/one"; pe "$tmp/one/a b.exe" KERNEL32.dll; pe "$tmp/one/nstF00.tmp" KERNEL32.dll; cp "$f" "$tmp/one-as-it-was"; rm -f "$fake/transient"; }
untouched() { holds "  ... the file left as it was" cmp -s "$f" "$tmp/one-as-it-was"; holds "  ... and nothing beside it" test "$(find "$tmp/one" -type f | wc -l | tr -d ' ')$(find "$tmp/one" -mindepth 1 -type d)" = 2; }

fresh
one "a program is signed" 0 "${test_signer[@]}" -- "$f"
holds "  ... and it is" valid "$f"
holds "  ... timestamped by DigiCert's server" grep -qx 'a b.exe http://timestamp.digicert.com' "$fake/signed"
one "  ... and checked again" 0 "${test_signer[@]}" -- --verify "$f"
sha "$f" >"$tmp/done"; cp "$f" "$tmp/kept"
one "one signed here before is left as it is" 0 "${test_signer[@]}" PILL_WIN_SIGN_DONE="$tmp/done" -- "$f"
holds "  ... the same bytes" cmp -s "$f" "$tmp/kept"
holds "  ... signed by nothing" test ! -e "$fake/signed"
printf x >>"$f"; sha "$f" >"$tmp/done"
one "  ... but never unless its signature holds" 1 "${test_signer[@]}" PILL_WIN_SIGN_DONE="$tmp/done" -- "$f"
one "a file changed since it was signed does not pass" 1 "${test_signer[@]}" -- --verify "$f"
says "  ... said" "not valid (HashMismatch)"
fresh
one "nor one nobody signed" 1 "${test_signer[@]}" -- --verify "$f"
says "  ... said" "not valid (NotSigned)"

one "NSIS's uninstaller, a .tmp" 0 "${test_signer[@]}" -- "$tmp/one/nstF00.tmp"
holds "  ... signed as a .exe" grep -q '^nstF00.exe ' "$fake/signed"
holds "  ... in its place, by its name" valid "$tmp/one/nstF00.tmp"
holds "  ... with nothing left beside it" test "$(find "$tmp/one" -mindepth 1 | wc -l | tr -d ' ')" = 2
pe "$tmp/one/makensisAb12Cd" KERNEL32.dll
one "  ... and makensis on Linux's, with no ending" 0 "${test_signer[@]}" -- "$tmp/one/makensisAb12Cd"
holds "  ... in its place too" valid "$tmp/one/makensisAb12Cd"
echo text >"$tmp/one/x.tmp"
one "a .tmp that is no program" 1 "${test_signer[@]}" -- "$tmp/one/x.tmp"
says "  ... said" "nothing that can be signed"
cp "$tmp/one/x.tmp" "$tmp/one/x.dll"
one "a .dll that is no library" 1 "${test_signer[@]}" -- "$tmp/one/x.dll"
ln -s "$f" "$tmp/one/link.exe"
one "a link" 1 "${test_signer[@]}" -- "$tmp/one/link.exe"

# Who signs is said, and is one of those there are.
fresh
one "no backend" 1 -- "$f"
says "  ... said" "no signing backend"
one "an empty one" 1 PILL_WIN_SIGN_BACKEND= -- "$f"
one "one there is not" 1 PILL_WIN_SIGN_BACKEND=pfx -- "$f"
says "  ... said" "'pfx' is no signing backend"
one "the tests' own, not said to be a test" 1 "${test_signer[@]}" PILL_WIN_SIGN_ALLOW_TEST_BACKEND=0 -- "$f"
says "  ... said" "for tests alone"
for name in azure-keyvault esigner artifact-signing; do one "$name with nothing set" 1 PILL_WIN_SIGN_BACKEND="$name" -- "$f"; says "  ... said" "is not set"; done
for url in '' ftp://x.example timestamp.example 'http://' 'http://u:p@x.example' 'http://x.example/a b' 'file:///x' 'http://x.example/";calc'; do
  one "the timestamp URL '$url'" 1 "${test_signer[@]}" PILL_WIN_SIGN_TIMESTAMP_URL="$url" -- "$f"
  says "  ... refused" "the timestamp URL is"
done
holds "  ... before anything is signed" test ! -e "$fake/signed"
untouched
one "another timestamp server" 0 "${test_signer[@]}" PILL_WIN_SIGN_TIMESTAMP_URL=https://ts.example/rfc3161 -- "$f"
holds "  ... asked" grep -qF ' https://ts.example/rfc3161' "$fake/signed"

# What each tool is given.
given() { # name line...
  local name="$1"; shift
  if cmp -s <(printf '%s\n' "$@") <(sed 's|/[^ ]*/\.pill-sign-[^/]*/|<copy>/|' "$fake/args"); then ok "$name"; else bad "$name: $(cat "$fake/args")"; fi
}
vault=(PILL_WIN_SIGN_BACKEND=azure-keyvault PILL_WIN_SIGN_KEYVAULT_URL=https://v.vault.azure.net PILL_WIN_SIGN_KEYVAULT_CERTIFICATE=pill-ov GITHUB_TOKEN=ghp_other_secret)
fresh
one "Azure Key Vault, by Azure's own chain" 0 "${vault[@]}" AZURE_CLIENT_SECRET="$secret" PSModulePath=seven -- "$f"
given "  ... no secret on its command line" AzureSignTool sign -kvu https://v.vault.azure.net -kvc pill-ov -kvm -tr http://timestamp.digicert.com -td sha256 -fd sha256 -v '<copy>/a b.exe'
holds "  ... Azure's in its environment" grep -qxF "AZURE_CLIENT_SECRET=$secret" "$fake/env"
lacks "  ... and no other" grep -q ghp_other_secret "$fake/env"
holds "  ... checked by signtool, with its timestamp" test "$(head -n 4 "$fake/verify.args" | paste -sd' ' -)" = 'verify /pa /all /tw'
lacks "  ... and by Windows, which is given no secret" grep -qE 'ghp_other_secret|s3cr3t' "$fake/verify.env"
fresh
one "  ... with an access token" 0 "${vault[@]}" PILL_WIN_SIGN_KEYVAULT_AUTH=access-token PILL_WIN_SIGN_KEYVAULT_ACCESS_TOKEN="$secret" -- "$f"
given "  ... given" AzureSignTool sign -kvu https://v.vault.azure.net -kvc pill-ov -kva "$secret" -tr http://timestamp.digicert.com -td sha256 -fd sha256 -v '<copy>/a b.exe'
fresh
one "  ... with a client's secret" 0 "${vault[@]}" PILL_WIN_SIGN_KEYVAULT_AUTH=client-secret AZURE_TENANT_ID=ten AZURE_CLIENT_ID=cli AZURE_CLIENT_SECRET="$secret" -- "$f"
given "  ... given" AzureSignTool sign -kvu https://v.vault.azure.net -kvc pill-ov -kvt ten -kvi cli -kvs "$secret" -tr http://timestamp.digicert.com -td sha256 -fd sha256 -v '<copy>/a b.exe'
lacks "  ... never printed" grep -qF "$secret" "$tmp/out"
fresh
one "  ... in no other way" 1 "${vault[@]}" PILL_WIN_SIGN_KEYVAULT_AUTH=password -- "$f"
one "  ... nor at an address that is no vault's" 1 "${vault[@]}" PILL_WIN_SIGN_KEYVAULT_URL=http://v.vault.azure.net -- "$f"
one "a secret where it has no place" 1 "${vault[@]}" AZURE_CLIENT_SECRET="$secret" PILL_WIN_SIGN_KEYVAULT_CERTIFICATE="$secret" -- "$f"
says "  ... said" "a secret would be on AzureSignTool's command line"
lacks "  ... and not shown" grep -qF "$secret" "$tmp/out"
holds "  ... nor run" test ! -e "$fake/args"
untouched

ssl=(PILL_WIN_SIGN_BACKEND=esigner PILL_WIN_SIGN_ESIGNER_USERNAME=u@example.com PILL_WIN_SIGN_ESIGNER_PASSWORD="$secret" PILL_WIN_SIGN_ESIGNER_TOTP_SECRET="$otp")
one "eSigner" 0 "${ssl[@]}" PILL_WIN_SIGN_ESIGNER_CREDENTIAL_ID=cred-1 -- "$f"
given "  ... given" CodeSignTool sign -username=u@example.com "-password=$secret" "-totp_secret=$otp" -credential_id=cred-1 '-input_file_path=<copy>/a b.exe' "$(grep '^-output_dir_path=' "$fake/args" | sed 's|/[^ ]*/\.pill-sign-[^/]*/|<copy>/|')"
holds "  ... and signed" valid "$f"
lacks "  ... its secrets not in its environment too" grep -qF "$secret" "$fake/env"
fresh
one "  ... saying it signed what it did not" 1 "${ssl[@]}" SAYS_DONE=1 -- "$f"
says "  ... is not believed" "said it signed it, and did not"
untouched
one "  ... with no TOTP secret, never asking for one" 1 "${ssl[@]}" PILL_WIN_SIGN_ESIGNER_TOTP_SECRET= -- "$f"
one "  ... whose own timestamp server is not the one asked for" 1 "${ssl[@]}" PILL_WIN_SIGN_TIMESTAMP_URL=http://timestamp.digicert.com -- "$f"
says "  ... said" "CodeSignTool timestamps by its own configuration"
mkdir -p "$tmp/cst/conf"; cp "$tools/CodeSignTool" "$tmp/cst/CodeSignTool.bat"; printf 'CLIENT_ID=x\nTSA_URL=http\\://timestamp.digicert.com\n' >"$tmp/cst/conf/code_sign_tool.properties"
one "  ... and is, by its configuration" 0 "${ssl[@]}" PILL_WIN_CODESIGNTOOL="$tmp/cst/CodeSignTool.bat" PILL_WIN_SIGN_TIMESTAMP_URL=http://timestamp.digicert.com -- "$f"
holds "  ... which is the one it reads" cmp -s "$tmp/cst/conf/code_sign_tool.properties" "$fake/conf"
fresh
mkdir -p "$tmp/elsewhere/conf"; printf 'TSA_URL=http\\://elsewhere.example\n' >"$tmp/elsewhere/conf/code_sign_tool.properties"
one "  ... whatever other one is named" 0 "${ssl[@]}" CODE_SIGN_TOOL_PATH="$tmp/elsewhere" PILL_WIN_CODESIGNTOOL="$tmp/cst/CodeSignTool.bat" PILL_WIN_SIGN_TIMESTAMP_URL=http://timestamp.digicert.com -- "$f"
holds "  ... still the one it reads" cmp -s "$tmp/cst/conf/code_sign_tool.properties" "$fake/conf"
fresh
cp -R "$tmp/cst" "$tmp/Code Sign Tool"
for set in "" "$tmp/Code Sign Tool"; do
  one "  ... in a folder with spaces, CODE_SIGN_TOOL_PATH '${set##*/}'" 0 "${ssl[@]}" CODE_SIGN_TOOL_PATH="$set" PILL_WIN_CODESIGNTOOL="$tmp/Code Sign Tool/CodeSignTool.bat" PILL_WIN_SIGN_TIMESTAMP_URL=http://timestamp.digicert.com -- "$f"
  holds "  ... signed" valid "$f"
  holds "  ... by its own configuration" cmp -s "$tmp/cst/conf/code_sign_tool.properties" "$fake/conf"
  lacks "  ... the variable not passed on" grep -q '^CODE_SIGN_TOOL_PATH=' "$fake/env"
  fresh
done
mkdir -p "$tmp/cst0/conf"; cp "$tools/CodeSignTool" "$tmp/cst0/"; printf 'CLIENT_ID=x\nTSA_URL=\n' >"$tmp/cst0/conf/code_sign_tool.properties"
one "  ... and one that names none is not taken for the usual" 1 "${ssl[@]}" PILL_WIN_CODESIGNTOOL="$tmp/cst0/CodeSignTool" -- "$f"
says "  ... said" "names an empty TSA_URL"
printf 'CLIENT_ID=x\n' >"$tmp/cst0/conf/code_sign_tool.properties"
one "  ... though one that says nothing of it is" 0 "${ssl[@]}" PILL_WIN_CODESIGNTOOL="$tmp/cst0/CodeSignTool" -- "$f"
fresh
one "  ... its .bat and a password cmd.exe would read" 1 "${ssl[@]}" PILL_WIN_CODESIGNTOOL="$tmp/cst/CodeSignTool.bat" PILL_WIN_SIGN_TIMESTAMP_URL=http://timestamp.digicert.com PILL_WIN_SIGN_ESIGNER_PASSWORD='abcdef&calc' -- "$f"
says "  ... said" "CodeSignTool.bat cannot be given"
lacks "  ... and not shown" grep -qF 'abcdef&calc' "$tmp/out"

echo dll >"$tmp/dlib.dll"
echo '{"Endpoint": "https://weu.codesigning.azure.net", "CodeSigningAccountName": "pill", "CertificateProfileName": "public"}' >"$tmp/metadata.json"
artifact=(PILL_WIN_SIGN_BACKEND=artifact-signing PILL_WIN_SIGN_ARTIFACT_DLIB="$tmp/dlib.dll" PILL_WIN_SIGN_ARTIFACT_METADATA="$tmp/metadata.json")
one "Azure Artifact Signing" 0 "${artifact[@]}" -- "$f"
given "  ... given" signtool sign /v /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 /dlib "$tmp/dlib.dll" /dmdf "$tmp/metadata.json" '<copy>/a b.exe'
fresh
echo '{"Endpoint": "https://weu.codesigning.azure.net"}' >"$tmp/metadata.json"
one "  ... with half its metadata" 1 "${artifact[@]}" -- "$f"
one "  ... or no library" 1 "${artifact[@]}" PILL_WIN_SIGN_ARTIFACT_DLIB="$tmp/none.dll" -- "$f"

# The timestamp server, tried again and not for ever.
echo 2 >"$fake/transient"
one "a timestamp server that answers the third time" 0 "${test_signer[@]}" -- "$f"
holds "  ... asked three times" test "$(wc -l <"$fake/signed" | tr -d ' ')" = 3
holds "  ... and the file signed once, from as it was" valid "$f"
fresh; echo 2 >"$fake/transient"
one "  ... though the tool took its copy with it each time" 0 "${test_signer[@]}" TAKES_COPY=1 -- "$f"
holds "  ... asked three times too" test "$(wc -l <"$fake/signed" | tr -d ' ')" = 3
holds "  ... and the file signed" valid "$f"
fresh; echo 9 >"$fake/transient"
one "  ... and never answers" 1 "${test_signer[@]}" TAKES_COPY=1 -- "$f"
says "  ... said as any other" "did not answer in 3 tries"
untouched
fresh; echo 9 >"$fake/transient"
one "one that never does" 1 "${test_signer[@]}" -- "$f"
says "  ... said" "did not answer in 3 tries"
holds "  ... asked no more than that" test "$(wc -l <"$fake/signed" | tr -d ' ')" = 3
untouched
one "tries without end" 1 "${test_signer[@]}" PILL_WIN_SIGN_ATTEMPTS=99999 -- "$f"
rm -f "$fake/transient"
one "any other failure" 1 "${test_signer[@]}" FAIL_FOR=a -- "$f"
holds "  ... is not tried again" test "$(wc -l <"$fake/signed" | tr -d ' ')" = 1
untouched
# What a tool says of its own work is never enough.
one "a signer that signs nothing" 1 "${test_signer[@]}" SIGNS_NOTHING=a -- "$f"
says "  ... said" "said it signed it, and did not"
one "a signature with no timestamp" 1 "${test_signer[@]}" NO_TIMESTAMP=a -- "$f"
says "  ... said" "has no timestamp"
fresh
one "  ... by signtool's own check" 1 "${vault[@]}" NO_TIMESTAMP=a -- "$f"
says "  ... said" "signtool does not take its signature (exit 2)"
one "a signature that does not hold" 1 "${test_signer[@]}" BROKEN_FOR=a -- "$f"
says "  ... said" "not valid (HashMismatch)"
one "a check that says nothing" 1 "${test_signer[@]}" PILL_WIN_VERIFY_COMMAND=/bin/true -- "$f"
says "  ... said" "could not be read"
one "a publisher other than the one said" 1 "${test_signer[@]}" PILL_WIN_SIGN_PUBLISHER='Somebody Else' -- "$f"
untouched
one "  ... and the one said" 0 "${test_signer[@]}" PILL_WIN_SIGN_PUBLISHER='Pill Technologies OÜ' -- "$f"
# Secrets.
fresh
for form in "$secret" "$(python3 -c 'import sys, urllib.parse; print(urllib.parse.quote(sys.argv[1], safe=""))' "$secret")"; do
  one "a tool that prints a secret" 1 "${test_signer[@]}" AZURE_CLIENT_SECRET="$secret" LEAK="$form" -- "$f"
  says "  ... said" "printed a secret"
  says "  ... taken out" "signing with [redacted]"
  lacks "  ... and not shown" grep -qF "$form" "$tmp/out"
done
untouched
# One of several lines, which a tool prints a line at a time.
pem="$(printf -- '-----BEGIN PRIVATE KEY-----\nMIIfirstLineOfTheKey0123\nsecondLineOfTheKey4567==\n-----END PRIVATE KEY-----')"
one "a tool that prints a key of several lines" 1 "${test_signer[@]}" SOME_PRIVATE_KEY="$pem" LEAK="$pem" -- "$f"
says "  ... said" "printed a secret"
lacks "  ... and no line of it shown" grep -qE 'firstLine|secondLine|PRIVATE KEY' "$tmp/out"
one "  ... or one line of it" 1 "${test_signer[@]}" SOME_PRIVATE_KEY="$pem" LEAK=secondLineOfTheKey4567== -- "$f"
lacks "  ... nor that" grep -q secondLine "$tmp/out"
one "  ... though a brace, in one that is JSON, is no secret" 0 "${test_signer[@]}" SOME_SECRET="$(printf '{\n  "key": "valueOfTheKey"\n}')" LEAK='{ }' -- "$f"

# --- The .ps1 entries. ---
for n in sign-windows-file sign-windows-release; do
  lacks "$n.ps1 is ASCII, as Windows PowerShell reads a file with no mark" env LC_ALL=C grep -q '[^ -~]' "$here/$n.ps1"
  holds "  ... runs the .py beside it" grep -qF "[IO.Path]::Combine(\$PSScriptRoot, '$n.py')" "$here/$n.ps1"
  holds "  ... and ends with its exit code" test "$(tail -n 2 "$here/$n.ps1" | paste -sd'|' -)" = 'if ($null -eq $LASTEXITCODE) { exit 1 }|exit $LASTEXITCODE'
done
if command -v pwsh >/dev/null 2>&1; then
  mkdir "$tmp/ps"; cp "$here"/sign-windows-*.ps1 "$tmp/ps/"
  for n in sign-windows-file sign-windows-release; do
    printf 'import json, sys\nprint(json.dumps(sys.argv[1:]))\nsys.exit(int(sys.argv[-1]))\n' >"$tmp/ps/$n.py"
    ps() { PILL_PYTHON="${py:-python3}" pwsh -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$tmp/ps/$n.ps1" "$@" >"$tmp/out" 2>&1; echo $?; }
    holds "$n.ps1 under PowerShell passes on 0" test "$(ps --version 'a b' -File 0)" = 0
    holds "  ... and every argument as it is" grep -qxF '["--version", "a b", "-File", "0"]' "$tmp/out"
    holds "  ... and 3" test "$(ps --verify 3)" = 3
    holds "  ... and 1 when there is no Python" test "$(py="$tmp/none" ps 0)" = 1
  done
else
  echo "skip the .ps1 entries under PowerShell: no pwsh here"
fi
fi

if [ "$part" != files ]; then
# --- A release. ---
mkdir -p "$repo/pill/scripts" "$repo/pill/desktop/windows" "$repo/pill/desktop/target" "$repo/pill/desktop/resources" "$repo/pill/packaging" "$repo/pill/crates"
cp "$here"/{sign-windows-release.py,sign-windows-file.py,sign-windows-file.ps1,check-windows-crt.py,check-nsis-removes.py,windows-files-list.py,build-release.sh,package.sh} "$repo/pill/scripts/"
cp "$pill/desktop/tauri.windows.conf.json" "$pill/desktop/Cargo.toml" "$repo/pill/desktop/"
cp "$pill/desktop/windows/"*.nsh "$repo/pill/desktop/windows/"
cp -R "$pill/desktop/chinese" "$repo/pill/desktop/"
cp "$pill/packaging/WRITTEN_OFFER.txt" "$repo/pill/packaging/"
cp "$pill/Cargo.toml" "$repo/pill/"
for c in release platform; do mkdir -p "$repo/pill/crates/$c/src"; cp "$pill/crates/$c/Cargo.toml" "$repo/pill/crates/$c/"; echo '//' >"$repo/pill/crates/$c/src/lib.rs"; done
echo old >"$repo/pill/desktop/target/old"; echo old >"$repo/pill/desktop/resources/old"
for n in LICENSE NOTICE THIRD_PARTY_NOTICES.md pill/README.md pill/packaging/cua-driver.LICENSE pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md; do echo "text of $n" >"$repo/$n"; done
for plugin in sendblue linq photon whatsapp telegram integrations/x; do
  mkdir -p "$repo/pill/plugins/$plugin/tests"
  echo "{\"id\":\"$plugin\"}" >"$repo/pill/plugins/$plugin/pill-plugin.json"
  echo test >"$repo/pill/plugins/$plugin/tests/t"
done
mkdir -p "$tmp/bin/cua" "$tmp/bin/lib" "$tmp/app/assets" "$tmp/shell"
echo '<html>' >"$tmp/app/index.html"; echo js >"$tmp/app/assets/a.js"
sidecars=()
while IFS= read -r name; do sidecars+=("$name"); done < <(jq -r '.bundle.externalBin[] | ltrimstr("binaries/")' "$repo/pill/desktop/tauri.windows.conf.json")
program() { # file what-it-is FileVersion ProductVersion: as the real ones, it says it is Pill's and of a release
  pe "$1" --says "CompanyName=Pill Technologies OÜ" --says ProductName=Pill --says "FileDescription=$2" --says "FileVersion=$3" --says "ProductVersion=$4" \
    --says "OriginalFilename=${1##*/}" KERNEL32.dll
  echo "$2" >>"$1"
}
built_for=""
build() { # version: every program of it, but Cua's own, which says nothing of itself
  local name
  built_for="$1"
  for name in pill "${sidecars[@]}"; do
    if [ "$name" = cua-driver ]; then pe "$tmp/bin/cua/$name.exe" KERNEL32.dll; echo "$name" >>"$tmp/bin/cua/$name.exe"
    else program "$tmp/bin/$name.exe" "Pill $name" "${1%%-*}.0" "$1"; fi
  done
  program "$tmp/shell/Pill.exe" Pill "$1" "$1" # Tauri's has the version whole
}
build 1.2.3
for n in krun.dll libkrunfw.dll; do pe "$tmp/bin/$n" KERNEL32.dll; echo "$n" >>"$tmp/bin/$n"; done
for n in lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt; do echo "text of $n" >"$tmp/bin/$n"; done
printf "# Installs pill\nexit 0\n" >"$tmp/install.ps1"
state() { (cd "$1" && find . -type f -exec sha256sum {} + | sort -k2); }
state "$repo" >"$tmp/repo.before"; state "$tmp/bin" >"$tmp/bin.before"

v=1.2.3
sums_of() { # version feed: as build-release.sh writes them
  [ -z "$2" ] || echo "# updates from $2"
  printf '%064d  %s\n' 1 "pill-v$1-windows-x86_64.tar.gz" 2 "pill-desktop-v$1-windows-x86_64.exe"
}
release() { # name exit-code [VAR=value]... -- argument...
  local name="$1" want="$2" got=0 set=()
  shift 2
  while [ "$1" != -- ]; do set+=("$1"); shift; done
  shift
  [ "$built_for" = "$v" ] || build "$v"
  rm -rf "$tmp/dist"; mkdir -p "$tmp/dist/out" "$tmp/work"; rm -f "$fake/signed" "$fake/cargo.args" "$fake/cargo.env" "$fake/transient"
  printf '{"commit":null,"app_version":"%s"}\n' "${built-$v+0123456789ab}" >"$tmp/app/pill-build.json"
  sums_of "$v" "${feed-https://releases.pill.dev}" >"$tmp/build.sums"
  env "${test_signer[@]}" DIST="$tmp/dist" SOURCE_DATE_EPOCH=1700000000 TMPDIR="$tmp/work" "${set[@]}" python3 -I "$repo/pill/scripts/sign-windows-release.py" \
    --version "$v" --bin-dir "$tmp/bin" --pill-exe "$tmp/shell/Pill.exe" --app-dist "$tmp/app" --install-ps1 "$tmp/install.ps1" --unsigned-sums "$tmp/build.sums" --out-dir "$tmp/dist/out" "$@" >"$tmp/out" 2>&1 || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want: $(cat "$tmp/out")"; fi
  if grep -q Traceback "$tmp/out"; then bad "  ... with no traceback"; fi
  [ "$want" = 0 ] || holds "  ... nothing in --out-dir, or beside it" test "$(find "$tmp/dist" -mindepth 1)" = "$tmp/dist/out"
  holds "  ... nor left where it worked" test -z "$(ls -A "$tmp/work")"
}
out="$tmp/dist/out" cli="pill-v$v-windows-x86_64" app="pill-desktop-v$v-windows-x86_64"

if [ "$part" = release ]; then
release "a release" 0 -- --defender-scan
# Each held to its version but Cua's own, NSIS's and the installer itself: as built, with pill.exe and Pill.exe;
# then the tarball's, which has no Pill.exe, and each installer's, which has no pill.exe.
of_ours() { grep -cxF "  check-windows-crt.py: $1 programs say Pill made them, what they are and their version, $v" "$tmp/out"; }
holds "  ... every program of Pill's of this version, as built" test "$(of_ours $((${#sidecars[@]} + 1)))" = 1
holds "  ... and in the tarball and both installers" test "$(of_ours ${#sidecars[@]})" = 3
holds "  ... every file of it, and no other" test "$(ls "$out" | paste -sd' ' -)" = "install.ps1 $app.exe $app.msi $cli-unsigned.sha256 $cli.sums $cli.tar.gz"
holds "  ... its sums right" bash -c "cd '$out' && sha256sum --quiet -c '$cli.sums'"
holds "  ... of every file but themselves" test "$(sed '1d; s/^[^ ]*  //' "$out/$cli.sums" | paste -sd' ' -)" = "install.ps1 $app.exe $app.msi $cli-unsigned.sha256 $cli.tar.gz"
holds "  ... after the build's own first line, as pill-redpill-release reads it" test "$(head -n 1 "$out/$cli.sums")|$(sed -n 's/^# updates from //p' "$out/$cli.sums")" = "# updates from https://releases.pill.dev|https://releases.pill.dev"
for n in install.ps1 "$app.exe" "$app.msi"; do holds "  ... $n signed" valid "$out/$n"; done
holds "  ... install.ps1 with its own text first" test "$(head -n 2 "$out/install.ps1")" = "$(cat "$tmp/install.ps1")"
# The hashes from before.
hashed="$out/$cli-unsigned.sha256"
holds "  ... the hashes of ${#sidecars[@]} sidecars, the CLI, two libraries and the app from before" test "$(wc -l <"$hashed" | tr -d ' ')" = $((${#sidecars[@]} + 4))
mkdir -p "$tmp/before/desktop"; cp -R "$tmp/bin/." "$tmp/before/"; cp "$tmp/shell/Pill.exe" "$tmp/before/desktop/"
holds "  ... which are those of what was built" bash -c "cd '$tmp/before' && sha256sum --quiet -c '$hashed'"
# The CLI's tarball.
mkdir "$tmp/cli"; tar -xzf "$out/$cli.tar.gz" -C "$tmp/cli"
n=0; for at in $(cd "$tmp/cli/$cli" && find . \( -name '*.exe' -o -name '*.dll' \)); do valid "$tmp/cli/$cli/$at" && n=$((n + 1)); done
holds "  ... all $((${#sidecars[@]} + 3)) programs in the tarball signed" test "$n" = $((${#sidecars[@]} + 3))
holds "  ... beside the web app, the plugins and the notices" test -f "$tmp/cli/$cli/app/index.html" -a -f "$tmp/cli/$cli/plugins/integrations/x/pill-plugin.json" -a -f "$tmp/cli/$cli/lib/LICENSE-libkrun"
holds "  ... its offer of source naming this release" cmp -s "$tmp/cli/$cli/WRITTEN_OFFER.txt" <(sed "s/<RELEASE_VERSION>/$v/g" "$pill/packaging/WRITTEN_OFFER.txt")
holds "  ... owned by nobody, at the commit's time, modes fixed" test "$(TZ=UTC tar --numeric-owner --full-time -tvzf "$out/$cli.tar.gz" | awk '{ print $1, $2, $4, $5 }' | sort -u | paste -sd'|' -)" = "-rw-r--r-- 0/0 2023-11-14 22:13:20|-rwxr-xr-x 0/0 2023-11-14 22:13:20|drwxr-xr-x 0/0 2023-11-14 22:13:20"
holds "  ... in order" bash -c "tar -tzf '$out/$cli.tar.gz' | sed 's|/\$||' | LC_ALL=C sort -c"
# The installers.
for kind in nsis msi; do
  root="$fake/held-$kind"; [ "$kind" = nsis ] || root="$root/PFiles64/Pill"
  list="$root/pill-files.json"
  holds "  ... $kind: its list has Pill.exe's size as signed" test "$(jq '.files["Pill.exe"]' "$list")" = "$(size "$root/Pill.exe")"
  holds "  ... $kind: which is more than it was" test "$(jq '.files["Pill.exe"]' "$list")" -gt "$(size "$tmp/shell/Pill.exe")"
  holds "  ... $kind: and pill-hub.exe's" test "$(jq '.files["pill-hub.exe"]' "$list")" = "$(size "$root/pill-hub.exe")" -a "$(size "$root/pill-hub.exe")" -gt "$(size "$tmp/bin/pill-hub.exe")"
  holds "  ... $kind: and names every file" cmp -s <(jq -r '.files | keys[]' "$list" | sort) <(cd "$root" && find . -type f ! -path './$PLUGINSDIR/*' ! -name pill-files.part.json | sed 's|^\./||' | sort)
  holds "  ... $kind: the offer of source names this release" cmp -s "$root/notices/WRITTEN_OFFER.txt" <(sed "s/<RELEASE_VERSION>/$v/g" "$pill/packaging/WRITTEN_OFFER.txt")
  lacks "  ... $kind: and nowhere its place alone" grep -rqF '<RELEASE_VERSION>' "$root"
  holds "  ... $kind: no plugin's tests in it" test ! -e "$root/plugins/linq/tests"
done
holds "  ... the installer's list names the uninstaller, of no size" test "$(jq -c '.files | has("uninstall.exe"), .["uninstall.exe"]' "$fake/held-nsis/pill-files.json" | paste -sd' ' -)" = "true null"
holds "  ... the .msi's does not" test "$(jq '.files | has("uninstall.exe")' "$fake/held-msi/PFiles64/Pill/pill-files.json")" = false
holds "  ... the uninstaller signed" valid "$fake/held-nsis/uninstall.exe"
holds "  ... Pill.exe signed once, whatever Tauri asks" test "$(grep -c '^Pill.exe ' "$fake/signed")" = 1
holds "  ... Tauri told to compile nothing and leave Pill.exe be" test "$(grep -cE '^tauri bundle --ci --target x86_64-pc-windows-msvc --bundles (nsis|msi) --no-binary-patching --config ' "$fake/cargo.args")" = 2
holds "  ... in a copy of desktop/, outside the checkout" grep -q "^$tmp/work/" "$fake/cargo.pwd"
holds "  ... the offer never in the configuration itself" test "$(jq '.bundle.resources | has("resources/WRITTEN_OFFER.txt")' "$repo/pill/desktop/tauri.windows.conf.json")" = false
holds "  ... Defender told to look, and take nothing away" test "$(sed '5d' "$fake/defender" | paste -sd' ' -)" = "-Scan -ScanType 3 -File -DisableRemediation"
holds "  ... at every file" test "$(paste -sd' ' - <"$fake/scanned")" = "install.ps1 $app.exe $app.msi $cli-unsigned.sha256 $cli.tar.gz"
holds "the checkout is as it was" cmp -s "$tmp/repo.before" <(state "$repo")
holds "  ... and what was built" cmp -s "$tmp/bin.before" <(state "$tmp/bin")
says "a stand-in's release says it is one" "for a test, never a release"
cp -R "$out" "$tmp/first"
release "the same again" 0 --
holds "  ... the same bytes" diff -r "$tmp/first" "$out"
holds "the plugins are build-windows-desktop.sh's" grep -qF "for plugin in $(sed -n 's/^PLUGINS = (\(.*\))$/\1/p' "$here/sign-windows-release.py" | tr -d '",'); do" "$here/build-windows-desktop.sh"

# The installer's languages, as build-windows-desktop.sh has them.
one_config() { [ "$(grep -o -- '--config' "$fake/cargo.args" | wc -l | tr -d ' ')" = "$1" ]; }
says_languages() { [ "$(jq -c '.bundle.windows.nsis.languages' "$fake/nsis.json")" = "$1" ]; }
holds "with PILL_I18N_CHINESE unset, the installer is in English alone" says_languages null
holds "  ... each of the two made with one configuration, as ever" one_config 2
for off in 0 true; do
  release "with PILL_I18N_CHINESE=$off" 0 PILL_I18N_CHINESE="$off" -- --targets nsis
  holds "  ... the installer is in English alone" says_languages null
  holds "  ... made with one configuration, as ever" one_config 1
done
release "with PILL_I18N_CHINESE=1" 0 PILL_I18N_CHINESE=1 --
holds "  ... the installer is in English and both Chineses" says_languages '["English","TradChinese","SimpChinese"]'
holds "  ... by the copy's own files" grep -qE -- "--bundles nsis .*--config $tmp/work/[^ ]*/pill/desktop/chinese/tauri.windows.json" "$fake/cargo.args"
holds "  ... signed as ever" valid "$out/$app.exe"
holds "  ... and the .msi as it was" test "$(grep -- '--bundles msi' "$fake/cargo.args" | grep -c chinese)|$(jq -c .bundle.windows.nsis "$fake/msi.json")" = "0|$(jq -c .bundle.windows.nsis "$pill/desktop/tauri.windows.conf.json")"

release "the installer alone" 0 -- --targets nsis
holds "  ... and no .msi" test -f "$out/$app.exe" -a ! -e "$out/$app.msi"
release "the .msi alone" 0 -- --targets msi
holds "  ... and no installer" test -f "$out/$app.msi" -a ! -e "$out/$app.exe"
release "a target there is not" 1 -- --targets nsis,deb
v=1.2.3-redpill.4 release "a Redpill's release" 0 --
holds "  ... its .msi's version in numbers" grep -qx 1.2.3.4 "$fake/wix.version"
v=1.2.3-rc release "a pre-release Windows Installer cannot count" 1 --
v=1.2.3-rc release "  ... can still have an installer" 0 -- --targets nsis
v=1.2 release "no version" 1 --
# The versions check-windows-crt.py takes, and no other: one it would refuse is refused here, before anything is read.
version_said() { # version: what the script, given nothing that is there, says of it
  python3 -I "$repo/pill/scripts/sign-windows-release.py" --version "$1" --bin-dir "$tmp/gone" --pill-exe "$tmp/gone" --app-dist "$tmp/gone" --install-ps1 "$tmp/gone" \
    --unsigned-sums "$tmp/gone" --out-dir "$tmp/gone-out" >"$tmp/out" 2>&1
}
checker_said() { python3 -I "$here/check-windows-crt.py" --check-versioninfo --expected-version "$1" "$tmp/shell/Pill.exe" >"$tmp/out" 2>&1; } # version
for no in "" v vv1.2.3 1.2.3.0 1.2.3- 1.2.3-. 1.2.3-.a 1.2.3-a. 1.2.3-a..b 1.2.3+abc "1.2.3 " 01.2.3 1.02.3 1.2.03 1.2.70000 1.2.65536 1.2.100000 x; do
  lacks "'$no' is no version" version_said "$no"
  says "  ... said" "--version: '${no#v}' is not a version (MAJOR.MINOR.PATCH"
  checker_said "$no"
  says "  ... by check-windows-crt.py too" "--expected-version is MAJOR.MINOR.PATCH"
done
for yes in 1.2.3 v1.2.3 0.0.0 1.2.65535 1.2.3-redpill.4 1.2.3-a-b.0c; do
  lacks "'$yes' with nothing there to sign" version_said "$yes"
  lacks "  ... is a version all the same" grep -qF "is not a version" "$tmp/out"
  checker_said "$yes"
  lacks "  ... to check-windows-crt.py too" grep -qF -- "--expected-version is" "$tmp/out"
done
fi

if [ "$part" = inputs ]; then
# By a real backend's tools, with secrets about: Tauri's children sign with the
# one that is theirs, and are given no other.
kv=(PILL_WIN_SIGN_BACKEND=azure-keyvault PILL_WIN_SIGN_KEYVAULT_URL=https://v.vault.azure.net PILL_WIN_SIGN_KEYVAULT_CERTIFICATE=pill-ov AZURE_CLIENT_SECRET="$secret"
  GITHUB_TOKEN=ghp_other_secret PILL_WIN_SIGN_ESIGNER_PASSWORD=other_backends_own)
release "a release by Azure Key Vault" 0 "${kv[@]}" PILL_WIN_SIGN_PUBLISHER='Pill Technologies OÜ' --
for n in install.ps1 "$app.exe" "$app.msi"; do holds "  ... $n signed" valid "$out/$n"; done
holds "  ... Tauri given what signs" grep -qxF "AZURE_CLIENT_SECRET=$secret" "$fake/cargo.env"
holds "  ... and whose name it must be" grep -qxF 'PILL_WIN_SIGN_PUBLISHER=Pill Technologies OÜ' "$fake/cargo.env"
lacks "  ... and no other secret" grep -qE 'ghp_other_secret|other_backends_own' "$fake/cargo.env"
release "  ... with no publisher said" 1 "${kv[@]}" --
says "  ... said" "PILL_WIN_SIGN_PUBLISHER is not set"
release "  ... or another's certificate" 1 "${kv[@]}" PILL_WIN_SIGN_PUBLISHER='Somebody Else' --
says "  ... said" "signed by Pill Technologies OÜ, not Somebody Else"

# Where the app looks for its updates, and which version it is.
feed='' release "a build that does not say where its app looks for updates" 1 --
says "  ... said" "does not say, once, where the app looks for its updates"
feed='' release "  ... not for a test either" 1 PILL_DESKTOP_TEST_BUILD=1 --
feed=http://127.0.0.1:8899 release "one that looks elsewhere" 1 --
says "  ... said" "looks for its updates at http://127.0.0.1:8899, not https://releases.pill.dev"
holds "  ... with nothing signed" test ! -e "$fake/signed"
feed=http://127.0.0.1:8899 release "  ... said to be a test" 0 PILL_DESKTOP_TEST_BUILD=1 -- --targets nsis
says "  ... is one, out loud" "http://127.0.0.1:8899: for a test, never a release"
holds "  ... and in its sums" test "$(head -n 1 "$out/$cli.sums")" = "# updates from http://127.0.0.1:8899"
sums_of 1.2.2 https://releases.pill.dev >"$tmp/old.sums"
release "another version's sums" 1 -- --unsigned-sums "$tmp/old.sums"
says "  ... said" "it is not this version's build's"
built=1.2.2+0123456789ab release "a web app of another version" 1 --
says "  ... said" "the web app says it was built as '1.2.2+0123456789ab', not 1.2.3"
built='' release "one of no version" 1 --
built=1.2.3 release "one that names no commit" 0 -- --targets nsis

# The Tauri CLI the installers are made with is the one the build had.
holds "the Tauri CLI's pin is release.yml's too" test -n "$TAURI_PIN" -a "$(sed -n 's/^ *TAURI_CLI_VERSION: "\(.*\)"$/\1/p' "$pill/../.github/workflows/release.yml")" = "$TAURI_PIN"
for other in 2.12.9 "$TAURI_PIN-rc.1" "${TAURI_PIN}1"; do
  release "another Tauri CLI, $other" 1 TAURI_VERSION="$other" --
  says "  ... said" "the Tauri CLI here is $other, not $TAURI_PIN, which the build has"
  holds "  ... with nothing signed, or made" test ! -e "$fake/signed" -a ! -e "$fake/cargo.args"
done
release "  ... for the .msi too" 1 TAURI_VERSION=2.12.9 -- --targets msi
release "no Tauri CLI" 1 NO_TAURI=1 --
says "  ... said" "no Tauri CLI answers here (cargo tauri --version, exit 101): install $TAURI_PIN"
cp -p "$repo/pill/scripts/build-release.sh" "$tmp/aside"; sed -i.bak '/^TAURI_CLI_VERSION=/d' "$repo/pill/scripts/build-release.sh"; rm "$repo/pill/scripts/build-release.sh.bak"
release "a build that pins none" 1 --
says "  ... said" "build-release.sh does not say, once, which Tauri CLI it builds with"
mv "$tmp/aside" "$repo/pill/scripts/build-release.sh"

# A caller's list of what is signed already is not this run's.
release "a list of the caller's that is not there" 0 PILL_WIN_SIGN_DONE="$tmp/none" -- --targets nsis
cp "$tmp/install.ps1" "$tmp/aside"; "$fake/sign" "$tmp/install.ps1" x; sha "$tmp/install.ps1" >"$tmp/ambient"
release "an install.ps1 it says is signed" 1 PILL_WIN_SIGN_DONE="$tmp/ambient" -- --targets nsis
says "  ... is signed again all the same" "install.ps1 is signed already: signed twice"
mv "$tmp/aside" "$tmp/install.ps1"

# What is left out is not looked at: a build's own links stop nothing.
ln -s /nowhere "$repo/pill/desktop/target/link"; ln -s /nowhere "$repo/pill/plugins/linq/tests/link"
release "links in what an earlier build left, and in a plugin's tests" 0 -- --targets nsis
rm "$repo/pill/desktop/target/link" "$repo/pill/plugins/linq/tests/link"
ln -s /nowhere "$repo/pill/desktop/windows/link"
release "  ... but not in what is packed" 1 -- --targets nsis
says "  ... said" "windows/link is a link"
rm "$repo/pill/desktop/windows/link"

# msiexec, which is on Windows alone, not ending.
cat >"$tmp/hang.py" <<'PY2'
import importlib.util, subprocess, sys
spec = importlib.util.spec_from_file_location("release", sys.argv[1])
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)
def hangs(line, timeout, **_):
    raise subprocess.TimeoutExpired(line, timeout)
release.subprocess.run = hangs
try:
    release.Release.run_line(None, "msiexec /a x", "x.msi cannot be unpacked")
except release.Refused as err:
    print(err)
PY2
holds "an msiexec that does not end is refused as all else is" test "$(python3 -IB "$tmp/hang.py" "$repo/pill/scripts/sign-windows-release.py")" = "x.msi cannot be unpacked (msiexec did not end in 1800 seconds)"
fi

fails() { release "$1" 1 "${@:3}" --; says "  ... said" "$2"; }
if [ "$part" = packed ]; then
# --- Each way what is packed can be wrong. ---
fails "an installer with an inner program changed" "holds another pill-node.exe than the one made for it" CHANGE='printf x >>pill-node.exe'
fails "an inner program as it was before it was signed" "holds another pill-hub.exe than the one made for it" CHANGE="cp '$tmp/bin/pill-hub.exe' pill-hub.exe"
says "  ... and unsigned, too" "pill-hub.exe, a program that is not one signed here"
fails "an uninstaller that was not signed" "uninstall.exe, not signed as it must be" FAIL_FOR=nst1A2B
says "  ... though Tauri went on" "a warning alone"
fails "an uninstaller with no timestamp" "uninstall.exe, not signed as it must be" NO_TIMESTAMP=nst1A2B
fails "an uninstaller somebody else signed" "signed by another than the rest" OTHER_SIGNER=nst1A2B
fails "no uninstaller" "holds no uninstall.exe" CHANGE='rm -f uninstall.exe'
fails "a plugin of NSIS's that is not signed" 'bad.dll, not signed as it must be' CHANGE='[ ! -d "\$PLUGINSDIR" ] || python3 -I "$FAKE_PE" "\$PLUGINSDIR/bad.dll" KERNEL32.dll'
stale="for l in pill-files.json pill-files.part.json; do [ ! -f \$l ] || { jq '.files[\"pill-hub.exe\"] = $(size "$tmp/bin/pill-hub.exe")' \$l >l && mv l \$l; }; done"
fails "a list with a size from before signing" "holds a list that says pill-hub.exe is $(size "$tmp/bin/pill-hub.exe") bytes, not" CHANGE="$stale"
release "  ... in the .msi alone" 1 CHANGE="$stale" -- --targets msi
says "  ... said" "holds a list that says pill-hub.exe is"
release "a .msi whose list names an uninstaller" 1 CHANGE="jq '.files[\"uninstall.exe\"] = null' pill-files.json >l && mv l pill-files.json" -- --targets msi
says "  ... said" "holds a list that is wrong about uninstall.exe"
# What the uninstaller removes whole, by the script Tauri made it from.
fails "an uninstaller that removes another folder whole" 'than installer-hooks.nsh keeps it from: RMDir /REBOOTOK /r "$INSTDIR"; RmDir /r "$APPDATA\${BUNDLEID}"; RmDir /r "$LOCALAPPDATA\${BUNDLEID}"' REMOVES='  RMDir /REBOOTOK /r "$INSTDIR"'
says "  ... and why it matters" "the uninstaller could remove what is not Pill's (above)"
fails "  ... in the middle of a line" 'keeps it from: /* all */ ${IfThen} $0 == 1 ${|} RMDir /r "$INSTDIR" ${|}; RmDir' REMOVES='/* all */ ${IfThen} $0 == 1 ${|} RMDir /r "$INSTDIR" ${|}'
cp -p "$repo/pill/desktop/windows/installer-hooks.nsh" "$tmp/aside"; echo '!define WIPE "RMDir /r"' >>"$repo/pill/desktop/windows/installer-hooks.nsh"
fails "hooks that could remove a folder whole" 'keeps it from: !define WIPE "RMDir /r"; RmDir'
mv "$tmp/aside" "$repo/pill/desktop/windows/installer-hooks.nsh"
fails "no script to look at" "Tauri left no installer.nsi in" NO_SCRIPT=1
release "  ... which the .msi has none of" 0 NO_SCRIPT=1 REMOVES='RMDir /r x' -- --targets msi
fails "a first list that is not the last" "holds another pill-files.part.json" CHANGE='echo >>pill-files.part.json'
for kind in nsis msi; do
  release "$kind: no offer of source" 1 CHANGE='rm notices/WRITTEN_OFFER.txt' -- --targets $kind
  says "  ... said" "holds no notices/WRITTEN_OFFER.txt"
  release "$kind: an offer that names no release" 1 CHANGE="cp '$pill/packaging/WRITTEN_OFFER.txt' notices/" -- --targets $kind
  says "  ... said" "holds a notices/WRITTEN_OFFER.txt that names no release"
  release "$kind: a file of its own" 1 CHANGE='echo x >extra.txt' -- --targets $kind
  says "  ... said" "holds extra.txt, which nothing here put in it"
done
release "a .msi with files outside the app's folder" 1 CHANGE='echo x >../../x.txt' -- --targets msi
says "  ... said" "puts files outside the app's folder: x.txt"
release "  ... or another .msi in a folder of its own" 1 CHANGE='mkdir ../../more; echo x >../../more/x.msi' -- --targets msi
says "  ... said" "puts files outside the app's folder: more/x.msi"
fi

if [ "$part" = given ]; then
# --- Each way signing can fail. ---
fails "an installer that was not signed" "$app.exe: its signature is not valid (NotSigned)" UNSIGNED=nsis
fails "a .msi that was not signed" "$app.msi: its signature is not valid (NotSigned)" UNSIGNED=msi
fails "install.ps1 that was not signed" "install.ps1: command failed" FAIL_FOR=install.ps1
fails "  ... and a signer that says it was" "install.ps1: command said it signed it, and did not" SIGNS_NOTHING=install.ps1
fails "one program no signature could be put on" "libkrunfw.dll: command failed" FAIL_FOR=libkrunfw
fails "one somebody else signed" "signed by another than the rest" OTHER_SIGNER=pill-shim
fails "a plugin that needs the C runtime's DLLs" "needs the C runtime's DLLs (VCRUNTIME140.dll)" CHANGE='[ ! -d "\$PLUGINSDIR" ] || { python3 -I "$FAKE_PE" "\$PLUGINSDIR/crt.dll" VCRUNTIME140.dll; "$FAKE/sign" "\$PLUGINSDIR/crt.dll" x; }'
# Between its hash, in unsigned.sha256, and its turn to be signed.
for at in bin/pill.exe bin/libkrunfw.dll shell/Pill.exe; do
  fails "$at changed since it was hashed" "${at##*/} has changed since its SHA-256 was taken" BEFOREHAND="printf x >>$at"
  lacks "  ... and not signed" grep -q "^${at##*/} " "$fake/signed"
done
# Between its check and the end, with no scan asked for.
for n in "$app.msi" "$app.exe" "$cli.tar.gz" "$cli-unsigned.sha256"; do
  fails "$n gone since it was checked" "holds no $n, which was made and checked" MEANWHILE="rm '$n'"
  fails "$n changed since" "holds a $n that has changed since it was checked" MEANWHILE="printf x >>'$n'"
done
fails "a file nothing here made" "holds more.exe, which nothing here made" MEANWHILE='echo x >more.exe'
release "an installer gone before a scan that finds nothing" 1 MEANWHILE="rm '$app.exe'" -- --defender-scan
says "  ... said" "holds no $app.exe, which was made and checked"
release "Defender finding something" 1 INFECTED=1 -- --defender-scan
says "  ... said" "Microsoft Defender found something"
release "Defender taking something away" 1 TAKES_AWAY=1 -- --defender-scan
says "  ... said" "holds no $app.msi, which was made and checked"
fails "a signer that prints a secret" "printed a secret" AZURE_CLIENT_SECRET="$secret" LEAK="$secret"
lacks "  ... which is not shown" grep -qF "$secret" "$tmp/out"
release "a secret and no trouble" 0 AZURE_CLIENT_SECRET="$secret" --
lacks "  ... 7z is not given it" grep -qF "$secret" "$fake/7z.env"
fails "a secret on a command line" "a secret would be on" SOME_TOKEN="$repo"
fails "a signing backend not said" "no signing backend" PILL_WIN_SIGN_BACKEND=
fails "the tests' own backend, not said to be a test" "for tests alone" PILL_WIN_SIGN_ALLOW_TEST_BACKEND=
fails "no timestamp server" "the timestamp URL is empty" PILL_WIN_SIGN_TIMESTAMP_URL=
fails "no time to pack at" "SOURCE_DATE_EPOCH is not set" SOURCE_DATE_EPOCH=

# What came: whole, and refused before anything is signed.
without() { # name says file command...
  local at="$3"
  cp -p "$at" "$tmp/aside"; eval "$4"
  fails "$1" "$2"
  holds "  ... with nothing signed" test ! -e "$fake/signed"
  rm -rf "$at"; cp -p "$tmp/aside" "$at"
}
for n in pill-vm-krun.exe cua/cua-driver.exe pill.exe krun.dll lib/NOTICE-libkrun; do without "no $n" "no $n: it is needed" "$tmp/bin/$n" 'rm "$at"'; done
without "no Pill.exe" "no Pill.exe: it is needed" "$tmp/shell/Pill.exe" 'rm "$at"'
without "an empty one" "no Pill.exe: it is needed" "$tmp/shell/Pill.exe" ': >"$at"'
without "no install.ps1" "no install.ps1: it is needed" "$tmp/install.ps1" 'rm "$at"'
without "no web app" "no index.html in the web app" "$tmp/app/index.html" 'rm "$at"'
without "a sidecar that is a link" "pill-hub.exe is a link" "$tmp/bin/pill-hub.exe" 'ln -sf /bin/true "$at"'
without "a link in the web app" "assets/a.js is a link" "$tmp/app/assets/a.js" 'ln -sf /etc/hosts "$at"'
without "a program that needs the C runtime's DLLs" "needs the C runtime's DLLs (VCRUNTIME140.dll)" "$tmp/bin/pill-hub.exe" 'pe "$at" VCRUNTIME140.dll'
# Left from an earlier build, or saying nothing of itself.
without "a Pill.exe of an earlier version" "Pill.exe: says its FileVersion is '1.2.2', not '1.2.3.0' or '1.2.3': it is not of version 1.2.3" "$tmp/shell/Pill.exe" 'program "$at" Pill 1.2.2 1.2.2'
without "one of this version's pre-release" "Pill.exe: says its ProductVersion is '1.2.3-redpill.1', not '1.2.3'" "$tmp/shell/Pill.exe" 'program "$at" Pill 1.2.3-redpill.1 1.2.3-redpill.1'
without "one that does not say who made it" "Pill.exe: has no version resource" "$tmp/shell/Pill.exe" 'pe "$at" KERNEL32.dll'
without "a sidecar of an earlier version" "pill-hub.exe: says its FileVersion is '1.2.2.0', not '1.2.3.0' or '1.2.3': it is not of version 1.2.3" "$tmp/bin/pill-hub.exe" 'program "$at" "Pill Hub" 1.2.2.0 1.2.2'
without "a CLI of an earlier version" "pill.exe: says its ProductVersion is '1.2.2', not '1.2.3'" "$tmp/bin/pill.exe" 'program "$at" Pill 1.2.2.0 1.2.2'
without "no written offer" "no pill/packaging/WRITTEN_OFFER.txt: it is needed" "$repo/pill/packaging/WRITTEN_OFFER.txt" 'rm "$at"'
without "one with no place for the release" "names no release" "$repo/pill/packaging/WRITTEN_OFFER.txt" 'echo offer >"$at"'
without "a checkout with Windows' line ends" "LICENSE has Windows' line ends" "$repo/LICENSE" 'printf "a\r\n" >"$at"'
pe "$tmp/app/x.exe" KERNEL32.dll
fails "a program in the web app" "app/x.exe, a program that is not one signed here"
rm -f "$tmp/app/x.exe"
# --out-dir as it was.
release "a release to go over" 0 --
state "$out" >"$tmp/there"
env "${test_signer[@]}" SOURCE_DATE_EPOCH=1 python3 -I "$repo/pill/scripts/sign-windows-release.py" --version 1.2.3 --bin-dir "$tmp/bin" --pill-exe "$tmp/shell/Pill.exe" \
  --app-dist "$tmp/app" --install-ps1 "$tmp/install.ps1" --unsigned-sums "$tmp/build.sums" --out-dir "$out" >"$tmp/out" 2>&1 && bad "a folder with something in it" || ok "a folder with something in it"
says "  ... said" "--out-dir is there already"
holds "  ... and left as it was" cmp -s "$tmp/there" <(state "$out")
fi
holds "the checkout is as it was, after all of it" cmp -s "$tmp/repo.before" <(state "$repo")

fi

echo "$passed passed, $failed failed"
[ "$failed" -eq 0 ]
