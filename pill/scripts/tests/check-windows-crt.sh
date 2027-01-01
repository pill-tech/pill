#!/usr/bin/env bash
# Tests of pill/scripts/check-windows-crt.py, offline, on small PE files made
# here (fake-pe.py): a C runtime DLL in either import table fails, in a file, a
# folder or a tarball, whatever its case; so does what cannot be read, what
# names no DLL, a path with no program in it, and another reading by
# llvm-readobj (stood in for; the real one where LLVM_READOBJ names it). And
# --check-versioninfo: a program of Pill's that does not say so fails, and with
# --expected-version one that says another version than the release's.
#
#   bash pill/scripts/tests/check-windows-crt.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-windows-crt-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
pe() { python3 -I "$here/tests/fake-pe.py" "$@"; }
exits() { # name code args...
  local name="$1" want="$2" got=0
  shift 2
  python3 -I "$here/check-windows-crt.py" "$@" >"$tmp/out" 2>&1 || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want: $(cat "$tmp/out")"; fi
}
says() { if grep -qF -- "$2" "$tmp/out"; then ok "$1"; else bad "$1: '$2' not in: $(cat "$tmp/out")"; fi; }

pe "$tmp/good.exe" KERNEL32.dll api-ms-win-core-synch-l1-2-0.dll --delay krun.dll
exits "system DLLs alone" 0 "$tmp/good.exe"
pe "$tmp/old.exe" KERNEL32.dll msvcrt.dll
exits "Windows' own msvcrt.dll" 0 "$tmp/old.exe"
for dll in msvcr120.dll VCRUNTIME140.dll vcruntime140_1.dll MSVCP140.dll ucrtbase.dll api-ms-win-crt-runtime-l1-1-0.dll CONCRT140.dll vcomp140.dll \
  vccorlib140.dll mfc140u.dll MFCM140.dll atl110.dll msvcrtd.dll ext-ms-win-crt-foo-l1-1-0.dll libgcc_s_seh-1.dll libstdc++-6.dll libwinpthread-1.dll; do
  pe "$tmp/bad.exe" KERNEL32.dll "$dll"
  exits "$dll at load" 1 "$tmp/bad.exe"
  says "  ... named" "bad.exe: needs the C runtime's DLLs ($dll)"
  pe "$tmp/bad.exe" KERNEL32.dll --delay "$dll"
  exits "$dll delay-loaded" 1 "$tmp/bad.exe"
done
mkdir -p "$tmp/dir/cua" "$tmp/none"
cp "$tmp/good.exe" "$tmp/dir/a.exe"
echo text >"$tmp/dir/README.md"; echo text >"$tmp/none/README.md"
exits "a folder" 0 "$tmp/dir"
says "  ... its programs counted" "none of 1 programs"
cp "$tmp/bad.exe" "$tmp/dir/cua/deep"
exits "a program with another name, deep in it" 1 "$tmp/dir"
says "  ... named" "cua/deep: needs"
tar -czf "$tmp/t.tar.gz" -C "$tmp" dir
exits "the same in a tarball" 1 "$tmp/t.tar.gz"
says "  ... named" "dir/cua/deep: needs"
for name in claude.exe codex.exe codex-x86_64.exe bwrap libgstreamer-1.0-0.dll gst-launch-1.0.exe; do
  rm -rf "$tmp/never"; mkdir -p "$tmp/never"; cp "$tmp/good.exe" "$tmp/never/$name"
  exits "$name is never shipped" 1 "$tmp/never"
  says "  ... said" "$name: is a program Pill never ships"
done
rm -rf "$tmp/never"; mkdir -p "$tmp/never"; cp "$tmp/good.exe" "$tmp/never/pill.exe"
printf '<svg/>' >"$tmp/never/claude.svg"
exits "an icon named for one is no program" 0 "$tmp/never"
printf '\177ELF\002\001' >"$tmp/never/tool"
exits "nor is a Linux program" 1 "$tmp/never"
says "  ... said" "tool: is a Linux program"
exits "a folder with no program" 1 "$tmp/none"
exits "a path that is not there" 1 "$tmp/gone"
printf '#!/bin/sh\nexit 1\n' >"$tmp/placeholder.exe"
exits "a placeholder" 1 "$tmp/placeholder.exe"
says "  ... said" "not a PE file"
head -c 700 "$tmp/good.exe" >"$tmp/short.exe"
exits "a file cut short" 1 "$tmp/short.exe"
# Cut where an entry of each table should be: a table with no end is not one that ended.
pe "$tmp/many.exe" KERNEL32.dll USER32.dll --delay krun.dll
python3 -I - "$tmp/many.exe" "$tmp" <<'PY'
import sys
b = open(sys.argv[1], "rb").read()
names = [b.index(n) for n in (b"KERNEL32.dll", b"USER32.dll", b"krun.dll")]
# The tables, then the names: the names moved up into the header's empty room, and the file ended inside a table.
room, moved = 0x300, b
for i, (at, n) in enumerate(zip(names, (b"KERNEL32.dll", b"USER32.dll", b"krun.dll"))):
    moved = moved[: room + 32 * i] + n + b"\0" + moved[room + 32 * i + len(n) + 1 :]
load, delay = 0x400, 0x400 + 60
import struct
rva = lambda raw: 0x1000 + raw - 0x400
fix = bytearray(moved)
# The section made to begin at the file's start, so an address in the header reads.
sect = fix.index(b".rdata")
struct.pack_into("<IIII", fix, sect + 8, 0x10000, 0x1000 - 0x400, 0x10000, 0)
for i in range(2):
    struct.pack_into("<I", fix, load + 20 * i + 12, rva(room + 32 * i))
struct.pack_into("<I", fix, delay + 4, rva(room + 64))
open(sys.argv[2] + "/whole-again.exe", "wb").write(fix)
open(sys.argv[2] + "/endless-delay.exe", "wb").write(fix[: delay + 32])
nodelay = bytearray(fix)
opt = 64 + 24
struct.pack_into("<II", nodelay, opt + 112 + 8 * 13, 0, 0)
open(sys.argv[2] + "/endless-load.exe", "wb").write(nodelay[: load + 40])
PY
exits "a file with both tables whole" 0 "$tmp/whole-again.exe"
for which in load delay; do
  exits "a $which table the file ends within" 1 "$tmp/endless-$which.exe"
  says "  ... said" "an import table with no end"
done
rm -rf "$tmp/linked"; mkdir -p "$tmp/linked/real"; cp "$tmp/good.exe" "$tmp/linked/pill.exe"
exits "a folder of plain files" 0 "$tmp/linked"
for link in more.dll folder; do
  case "$link" in folder) ln -s real "$tmp/linked/folder" ;; *) ln -s pill.exe "$tmp/linked/$link" ;; esac
  exits "a link in a folder ($link)" 1 "$tmp/linked"
  says "  ... named" "$link: is a link, or no plain file"
  tar -czf "$tmp/linked.tar.gz" -C "$tmp" linked
  exits "  ... and in a tarball" 1 "$tmp/linked.tar.gz"
  says "  ... named" "linked/$link: is a link, or no plain file"
  rm "$tmp/linked/$link"
done
pe "$tmp/nothing.exe"
exits "one that names no DLL" 1 "$tmp/nothing.exe"
exits "no path" 1
cat >"$tmp/readobj" <<'SH'
#!/bin/sh
printf 'Import {\n  Name: KERNEL32.dll\n}\nImport {\n  Name: %s\n}\nDelayImport {\n  Name: krun.dll\n}\n' "${SAYS:-api-ms-win-core-synch-l1-2-0.dll}"
SH
chmod +x "$tmp/readobj"
exits "llvm-readobj reads the same" 0 --readobj "$tmp/readobj" "$tmp/good.exe"
SAYS=other.dll exits "llvm-readobj reads another table" 1 --readobj "$tmp/readobj" "$tmp/good.exe"
if [ -n "${LLVM_READOBJ:-}" ]; then exits "the real llvm-readobj" 0 --readobj "$LLVM_READOBJ" "$tmp/good.exe"; fi

# What a program says of itself, asked for alone.
made=(--says "CompanyName=Pill Technologies OÜ" --says ProductName=Pill)
whole=("${made[@]}" --says FileVersion=1.2.3.0 --says "FileDescription=Pill Hub")
v="$tmp/v"; mkdir -p "$v/cua" "$v/\$PLUGINSDIR"
pe "$v/pill-hub.exe" "${whole[@]}" --says OriginalFilename=pill-hub.exe KERNEL32.dll
exits "a program that says Pill made it" 0 --check-versioninfo "$v/pill-hub.exe"
says "  ... counted" "1 programs say Pill made them"
pe "$v/Pill.exe" "${whole[@]}" KERNEL32.dll
for other in cua/cua-driver.exe uninstall.exe pill-desktop-v1.2.3-windows-x86_64.exe '$PLUGINSDIR/x.exe' krun.dll; do pe "$v/$other" KERNEL32.dll; done
exits "a folder of them, with others' programs and a library" 0 --check-versioninfo "$v"
says "  ... Pill's alone counted" "2 programs say Pill made them"
tar -czf "$tmp/v.tar.gz" -C "$tmp" v
exits "  ... and in a tarball" 0 --check-versioninfo "$tmp/v.tar.gz"
pe "$tmp/both.exe" "${whole[@]}" KERNEL32.dll api-ms-win-core-synch-l1-2-0.dll --delay krun.dll
exits "beside --readobj" 0 --check-versioninfo --readobj "$tmp/readobj" "$tmp/both.exe"
exits "  ... either first" 0 --readobj "$tmp/readobj" --check-versioninfo "$tmp/both.exe"
exits "another's program, named itself" 1 --check-versioninfo "$v/uninstall.exe"
says "  ... said" "uninstall.exe: has no version resource"
exits "a folder with no program of Pill's" 1 --check-versioninfo "$v/cua"
says "  ... said" "holds no program of Pill's"
lacks() { # name what-it-says args...
  local name="$1" want="$2"
  shift 2
  pe "$v/pill-new.exe" "$@" KERNEL32.dll
  exits "$name" 1 --check-versioninfo "$v"
  says "  ... said" "pill-new.exe: $want"
  exits "  ... and not asked for, passes" 0 "$v"
}
lacks "a program with no version resource" "has no version resource"
lacks "one that says nothing" "says its CompanyName is None" --says ""
lacks "one of another's" "says its CompanyName is 'pill', not 'Pill Technologies OÜ'" --says CompanyName=pill --says ProductName=Pill --says FileVersion=1 --says FileDescription=x
lacks "one of another product" "says its ProductName is 'pill-new'" "${made[0]}" "${made[1]}" --says ProductName=pill-new --says FileVersion=1 --says FileDescription=x
lacks "one with no version" "says no FileVersion" "${made[@]}" --says FileDescription=x
lacks "one that does not say what it is" "says no FileDescription" "${made[@]}" --says FileVersion=1 --says FileDescription=
lacks "one that says it is another" "says it is pill-hub.exe" "${whole[@]}" --says OriginalFilename=pill-hub.exe
python3 -I - "$v/pill-hub.exe" "$v/pill-new.exe" <<'PY'
import struct, sys
b = bytearray(open(sys.argv[1], "rb").read())
at = b.index("VS_VERSION_INFO".encode("utf-16-le")) - 6
struct.pack_into("<H", b, at, 0xFFFF)
open(sys.argv[2], "wb").write(b)
PY
exits "a version resource that goes on past its end" 1 --check-versioninfo "$v/pill-new.exe"
says "  ... said" "a version resource cut short"

# The version it was built for: as a sidecar says it (win_versioninfo.rs, and
# pill-vm-net's winres), and as Tauri has Pill.exe say it.
e="$tmp/e"; mkdir -p "$e"
sidecar() { pe "$e/pill-hub.exe" "${made[@]}" --says "FileDescription=Pill Hub" --says OriginalFilename=pill-hub.exe --says "FileVersion=$1" --says "ProductVersion=$2" KERNEL32.dll; }
shell() { pe "$e/Pill.exe" "${made[@]}" --says FileDescription=Pill --says "FileVersion=$1" --says "ProductVersion=$2" KERNEL32.dll; }
for want in 1.2.3 1.2.3-redpill.1; do
  sidecar 1.2.3.0 "$want"; shell "$want" "$want"
  exits "programs of $want, held to it" 0 --check-versioninfo --expected-version "$want" "$e"
  says "  ... said" "2 programs say Pill made them, what they are and their version, $want"
  exits "  ... given with a v, and first" 0 --expected-version "v$want" --check-versioninfo "$e"
  tar -czf "$tmp/e.tar.gz" -C "$tmp" e
  exits "  ... and in a tarball" 0 --check-versioninfo --expected-version "$want" "$tmp/e.tar.gz"
done
of() { # name what-it-says version
  exits "$1" 1 --check-versioninfo --expected-version "$3" "$e"
  says "  ... said" "$2"
}
of "a prerelease's programs are not the release's" "pill-hub.exe: says its ProductVersion is '1.2.3-redpill.1', not '1.2.3'" 1.2.3
says "  ... Pill.exe neither" "Pill.exe: says its FileVersion is '1.2.3-redpill.1', not '1.2.3.0'"
of "nor another prerelease's" "pill-hub.exe: says its ProductVersion is '1.2.3-redpill.1', not '1.2.3-redpill.2'" 1.2.3-redpill.2
says "  ... Pill.exe neither" "Pill.exe: says its ProductVersion is '1.2.3-redpill.1', not '1.2.3-redpill.2'"
shell 1.2.3 1.2.3
sidecar 0.0.1.0 1.2.3
of "a FileVersion left from another build" "pill-hub.exe: says its FileVersion is '0.0.1.0', not '1.2.3.0' or '1.2.3': it is not of version 1.2.3" 1.2.3
exits "  ... and not asked for, passes" 0 --check-versioninfo "$e"
sidecar 1.2.3.0 0.0.1
of "a ProductVersion left from another build" "pill-hub.exe: says its ProductVersion is '0.0.1', not '1.2.3'" 1.2.3
sidecar 1.2.3.1 1.2.3
of "a FileVersion with a fourth number" "pill-hub.exe: says its FileVersion is '1.2.3.1'" 1.2.3
pe "$e/pill-hub.exe" "${whole[@]}" KERNEL32.dll
of "no ProductVersion" "pill-hub.exe: says its ProductVersion is None, not '1.2.3'" 1.2.3
sidecar 1.2.3.0 1.2.3
shell 0.0.1 0.0.1
of "a Pill.exe left from another build" "Pill.exe: says its FileVersion is '0.0.1', not '1.2.3.0' or '1.2.3': it is not of version 1.2.3" 1.2.3
shell 1.2.3 1.2.3
for no in "" v 1.2 1.2.3.0 1.2.3- 1.2.3+abc "1.2.3 " 01.2.3 1.2.70000 x --check-versioninfo; do
  exits "--expected-version '$no' is no version" 1 --check-versioninfo --expected-version "$no" "$e"
  says "  ... said" "--expected-version is MAJOR.MINOR.PATCH"
done
exits "--expected-version with none" 1 --check-versioninfo --expected-version
says "  ... said" "--expected-version needs a version"
exits "--expected-version alone is refused" 1 --expected-version 1.2.3 "$e"
says "  ... said" "is read with --check-versioninfo alone"

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
