#!/usr/bin/env bash
# Builds the guest image of a node's Isolated VM (pill/docs/microvm.md) for
# one architecture, the same bytes on every rebuild of a commit, whatever the
# machine and the folders it is built in (with the same tools):
#
#   <out>/vmlinux              the kernel (kernel/build-kernel.sh)
#   <out>/bzImage              x86_64 only: the same kernel as a bzImage, for
#                              Virtualization.framework on an Intel Mac. Always
#                              made, named in the manifest (bzimage_sha256) and
#                              packed, though Windows and Linux boot vmlinux:
#                              one x86_64 image serves every system. A folder
#                              copied without it still installs where it is
#                              not booted (src/vm/image.rs, install_from)
#   <out>/rootfs.img           ext4, read only in every VM: Debian (pinned,
#                              debian.lock and packages.lock), Node.js,
#                              pill-vm-guest and the init
#   <out>/manifest.json        what `pill-node vm image install` checks
#   <out>/kernel-source.json   where the kernel's source is (GPL-2.0)
#   <out>/rootfs-source.json   where the root's packages' sources are
#   <out>/pill-vm-image-v<version>-linux-<arch>.tar.gz   all of the above,
#                              packed for a release (what `pill-node vm image
#                              install --release` fetches; kind `vm-image`)
#   <out>/pill-vm-source-v<version>-linux-<arch>.json   where the kernel's
#                              (GPL-2.0) and the packages' sources are,
#                              published with every release (kind `vm-source`)
#
#   ./build.sh --arch aarch64|x86_64 [--out <dir>] [--version <v>] [--kernel <dir>]
#
# --kernel names a folder build-kernel.sh filled (else it runs here).
# Runs on Linux as root, or with sudo (the root's files are owned by root):
# curl, python3, GNU tar, gzip, xz, dpkg-deb, openssl, flock, mkfs.ext4 1.47
# or later, cargo with the <arch>-unknown-linux-musl target (rust-lld links it
# for another architecture) and what build-kernel.sh needs. No chroot and no
# emulator: the packages of either architecture are unpacked, and what their
# install scripts would have made is made here (set_up), none of them run.
#
#   --refresh-lock [--snapshot <time>]   writes packages.lock.<arch> for what
#                    debian.lock asks for, from its snapshot of the archive or
#                    from another, whose lines for debian.lock are printed
set -euo pipefail
export LC_ALL=C
# The modes of what is made here are the image's: never the build machine's
# own umask, under which the guest's user could be kept from reading them.
umask 022

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
node="$(cd "$here/../.." && pwd)"
arch="$(uname -m)"
out="$here/out"
version=""
kernel=""
refresh=0
snapshot=""
while [ $# -gt 0 ]; do
    case "$1" in
        --out) out=$2; shift 2 ;;
        --arch) arch=$2; shift 2 ;;
        --version) version=$2; shift 2 ;;
        --kernel) kernel=$2; shift 2 ;;
        --refresh-lock) refresh=1; shift ;;
        --snapshot) snapshot=$2; shift 2 ;;
        *) echo "build.sh: unknown argument $1" >&2; exit 2 ;;
    esac
done
case "$arch" in arm64) arch=aarch64 ;; amd64) arch=x86_64 ;; esac
case "$arch" in aarch64|x86_64) ;; *) echo "build.sh: --arch aarch64 or x86_64" >&2; exit 2 ;; esac
host="$(uname -m)"
[ "$(uname -s)" = Linux ] || { echo "build.sh: builds on Linux" >&2; exit 1; }

lock="$here/packages.lock.$arch"
debian() { python3 -I -B "$here/debian.py" "$@"; }
if [ "$refresh" = 1 ]; then
    debian lock --arch "$arch" --config "$here/debian.lock" --out "$lock" ${snapshot:+--new-snapshot "$snapshot"}
    echo "build.sh: wrote $lock"
    exit 0
fi
[ -f "$lock" ] || { echo "build.sh: no $lock (build.sh --arch $arch --refresh-lock)" >&2; exit 1; }
for tool in curl python3 dpkg-deb xz openssl mkfs.ext4 debugfs flock cargo rustc; do
    command -v "$tool" >/dev/null || { echo "build.sh: $tool is needed" >&2; exit 1; }
done
# shellcheck source=debian.lock
. "$here/debian.lock"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$here" log -1 --pretty=%ct 2>/dev/null || echo 0)}"
[ -n "$version" ] || version="$(date -u -d "@$SOURCE_DATE_EPOCH" +%Y.%m.%d)"
size_mb=${ROOTFS_MB:-1024}
sudo=""
[ "$(id -u)" = 0 ] || sudo="sudo"

mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
# --- guest_src: begin (pill/scripts/tests/vm-image-rootfs-repro.sh runs this)
# Cargo hashes a path dependency from outside the workspace's root (pill/crates/
# proto, for pill/crates/node) by its absolute path, into every symbol name it
# has: from another checkout path the guest agent came out laid out otherwise.
# So cargo builds it through a link at one path, the same on every machine
# (pill/scripts/build-release.sh does so too, through one of its own).
# Builds of one checkout may run at once and share the link, each with a shared
# lock on its folder; one of another checkout waits. The link is made and taken
# away under the exclusive lock alone, so it never moves under a build, and a
# build that dies leaves no lock behind.
guest_src=/tmp/pill-vm-guest-src
take_guest_src() { # <repo>
    local held said=0
    while :; do
        mkdir -p "$guest_src" || return 1
        # Gone since, here and below: another build took it away as it ended.
        case "$(LC_ALL=C stat -c '%u %F' "$guest_src" 2>/dev/null)" in
            "") continue ;;
            "$EUID directory") ;;
            *) echo "build.sh: $guest_src is not this user's own folder; remove it" >&2; return 1 ;;
        esac
        { exec 9<"$guest_src"; } 2>/dev/null || continue
        flock -s 9 || return 1
        [ "$guest_src" -ef /dev/fd/9 ] || continue
        held="$(readlink "$guest_src/repo" || true)"
        [ "$held" != "$1" ] || return 0
        if ! flock -n -x 9; then
            if [ -n "$held" ] && [ "$said" = 0 ]; then
                echo "build.sh: waiting for the guest agent's build from $held to end" >&2
                said=1
            fi
            flock -x 9 || return 1
        fi
        [ "$guest_src" -ef /dev/fd/9 ] || continue
        ln -sfn "$1" "$guest_src/repo" || return 1
        [ "$(readlink "$guest_src/repo")" = "$1" ] || { echo "build.sh: $guest_src/repo is not a link to $1; remove it" >&2; return 1; }
    done
}
# The last build using it takes it away.
release_guest_src() {
    if [ "$guest_src" -ef /dev/fd/9 ] && flock -n -x 9; then
        rm -f "$guest_src/repo"
        rmdir "$guest_src" 2>/dev/null || true
    fi
    exec 9<&-
}
# --- guest_src: end
guest_src_held=0
cleanup() {
    if [ "$guest_src_held" = 1 ]; then release_guest_src || true; fi
    $sudo rm -rf "$work"
}
trap cleanup EXIT
sum() { sha256sum "$1" | cut -d' ' -f1; }

# Unpacks packages (names on stdin) from <debs> over <root>, by the build
# machine's root, whatever architecture they are for. /bin, /lib and the like
# are links into /usr (base-files'), and stay so. No manuals, translations or
# change logs; every package's copyright stays.
unpack() { # <debs> <root>
    local name
    while read -r name; do
        dpkg-deb --fsys-tarfile "$1/$name.deb" | $sudo tar -xpf - -C "$2" --numeric-owner --no-xattrs --no-acls --keep-directory-symlink \
            --exclude='./usr/share/man/*' --exclude='./usr/share/info/*' --exclude='./usr/share/locale/*' \
            --exclude='./usr/share/lintian*' --exclude='./usr/share/bug*' \
            --exclude='./usr/share/doc/*/changelog*' --exclude='./usr/share/doc/*/NEWS*' --exclude='./usr/share/doc/*/examples*'
    done
}

root="$work/root"
debs="$work/debs"
mkdir -p "$root"
$sudo chown 0:0 "$root"
$sudo chmod 0755 "$root"
debian fetch --lock "$lock" --config "$here/debian.lock" --out "$debs"
# base-files first: its links are what the others are unpacked through.
echo base-files | unpack "$debs" "$root"
grep -vx base-files "$debs/order" | unpack "$debs" "$root"
# What is installed, as dpkg says it (dpkg -l, and what looks for known
# holes in an image).
while read -r name; do
    dpkg-deb -f "$debs/$name.deb" | sed 's/^Package: .*/&\nStatus: install ok installed/'
    echo
done < "$debs/order" | $sudo tee "$root/var/lib/dpkg/status" >/dev/null

# What the packages' install scripts make that something here needs, each
# with the package whose script it is.
set_up() { # <root>
    umask 022
    cd "$1"
    # base-passwd: the system's users and groups, none with a password.
    sed 's/^\([^:]*\):\*:/\1:x:/' usr/share/base-passwd/passwd.master > etc/passwd
    sed 's/^\([^:]*\):\*:/\1:x:/' usr/share/base-passwd/group.master > etc/group
    # Debian's name for the group is nogroup. Google's programs
    # (agy_acp_server) look nobody up as they start, whoever runs them, and
    # stop without it.
    echo "nobody:x:65534:" >> etc/group
    sed 's/^\([^:]*\):.*/\1:*:0:0:99999:7:::/' etc/passwd > etc/shadow
    chown 0:42 etc/shadow
    chmod 0640 etc/shadow
    # libc-bin, debianutils, tzdata.
    cp usr/share/libc-bin/nsswitch.conf etc/nsswitch.conf
    printf '/bin/sh\n/usr/bin/sh\n/bin/bash\n/usr/bin/bash\n/bin/dash\n/usr/bin/dash\n' > etc/shells
    ln -s /usr/share/zoneinfo/Etc/UTC etc/localtime
    ln -s ../proc/self/mounts etc/mtab
    # base-files: its folders, and a profile. Not its own, which sets PATH
    # anew: a login shell (what harnesses run commands with) would lose the
    # folders its harness is in.
    mkdir -p mnt srv opt media etc/opt var/opt var/mail usr/local/bin usr/local/sbin usr/local/lib usr/local/share
    rmdir var/run var/lock
    ln -s /run var/run
    ln -s /run/lock var/lock
    cat > etc/profile <<'PROFILE'
# Login shells. PATH is added to, never set anew: it holds the harness's own.
for dir in /usr/local/sbin /usr/local/bin /usr/sbin /usr/bin /sbin /bin; do
    case ":$PATH:" in *":$dir:"*) ;; *) PATH="${PATH:+$PATH:}$dir" ;; esac
done
export PATH
unset dir
if [ -n "${BASH_VERSION:-}" ] && [ -n "${PS1:-}" ] && [ -r /etc/bash.bashrc ]; then . /etc/bash.bashrc; fi
for script in /etc/profile.d/*.sh; do
    if [ -r "$script" ]; then . "$script"; fi
done
unset script
PROFILE
    # python3.13-minimal: where a package installed for every user goes.
    mkdir -p usr/local/lib/python3.13/dist-packages
    # update-alternatives, one choice each: gawk, debianutils, less, tar.
    ln -s gawk usr/bin/awk
    ln -s gawk usr/bin/nawk
    ln -s which.debianutils usr/bin/which
    ln -s less usr/bin/pager
    ln -s rmt-tar usr/sbin/rmt
    # Not a script's: busybox has it, and Debian gives it no name of its own.
    # The node's check of a VM (src/vm/check.rs) asks it whether names resolve.
    ln -s busybox usr/bin/nslookup
    # ca-certificates: every authority in one file, and each by its name's
    # hash, for the programs that look one up so.
    local crt hash n
    : > etc/ssl/certs/ca-certificates.crt
    for crt in usr/share/ca-certificates/mozilla/*.crt; do
        openssl x509 -in "$crt" >> etc/ssl/certs/ca-certificates.crt
        hash=$(openssl x509 -in "$crt" -noout -subject_hash)
        n=0
        while [ -L "etc/ssl/certs/$hash.$n" ]; do n=$((n + 1)); done
        ln -s "/$crt" "etc/ssl/certs/$hash.$n"
    done
}
$sudo env LC_ALL=C bash -euo pipefail -c "$(declare -f set_up); set_up \"\$1\"" set_up "$root"

# python3.13: its library compiled, or every run by a user, who cannot write
# there, compiles what it imports again. The same bytes for any architecture,
# so made by the build machine's own build of the same Python.
host_root="$root"
host_lib="$host-linux-gnu"
if [ "$arch" != "$host" ]; then
    host_root="$work/host"
    mkdir -p "$host_root"
    names="base-files libc6 libexpat1 libpython3.13-minimal libpython3.13-stdlib python3.13-minimal zlib1g"
    debian fetch --lock "$here/packages.lock.$host" --config "$here/debian.lock" --out "$work/host-debs" --only "$names"
    tr ' ' '\n' <<<"$names" | unpack "$work/host-debs" "$host_root"
fi
$sudo env PYTHONHOME="$host_root/usr" PYTHONHASHSEED=0 "$(ls "$host_root/usr/lib/$host_lib/"ld-linux-*.so.*)" \
    --library-path "$host_root/usr/lib/$host_lib" "$host_root/usr/bin/python3.13" -S -s -B -m compileall -q \
    --invalidation-mode unchecked-hash -s "$root" -p / "$root/usr/lib/python3.13" "$root/usr/lib/python3/dist-packages"

# Node.js, its makers' build: the program, npm and its license.
case "$arch" in x86_64) node_arch=x64 ;; aarch64) node_arch=arm64 ;; esac
node_name="node-v$NODE_VERSION-linux-$node_arch"
curl -fsSL --retry 4 --retry-all-errors "https://nodejs.org/dist/v$NODE_VERSION/$node_name.tar.xz" -o "$work/node.tar.xz"
want=$(eval echo "\$NODE_SHA256_$arch")
[ "$(sum "$work/node.tar.xz")" = "$want" ] || { echo "build.sh: $node_name.tar.xz does not match its pinned sum" >&2; exit 1; }
$sudo tar -xJf "$work/node.tar.xz" -C "$root/usr/local" --strip-components=1 --no-same-owner --no-xattrs --no-acls "$node_name/bin" "$node_name/lib"
$sudo mkdir -p "$root/usr/share/doc/nodejs"
$sudo tar -xJf "$work/node.tar.xz" -C "$root/usr/share/doc/nodejs" --strip-components=1 --no-same-owner --no-xattrs --no-acls "$node_name/LICENSE"
# What init runs, and what the harnesses are run with: a package that moved
# one of them stops the build, not a VM.
for path in bin/sh sbin/blkid sbin/mkfs.ext4 bin/mount sbin/ip sbin/udhcpc etc/udhcpc/default.script usr/bin/timeout usr/sbin/chroot \
    usr/bin/xargs usr/bin/sed usr/bin/python3 usr/bin/git usr/bin/rg usr/bin/fdfind usr/bin/nslookup usr/local/bin/node usr/local/bin/npm; do
    # Each link on the way is a relative one: it is the root's own file.
    $sudo test -e "$root/$path" || { echo "build.sh: the root has no /$path" >&2; exit 1; }
done
for path in "usr/lib/ld-musl-$arch.so.1" "$([ "$arch" = x86_64 ] && echo usr/lib64/ld-linux-x86-64.so.2 || echo usr/lib/ld-linux-aarch64.so.1)"; do
    $sudo test -e "$root/$path" || { echo "build.sh: the root has no loader /$path" >&2; exit 1; }
done
# Where each package's source is, as gpl-sources.sh mirrors it.
bash "$here/gpl-sources.sh" --arch "$arch" --plan --lock "$lock" --out "$work/plan"

# The guest agent, static.
target="$arch-unknown-linux-musl"
linker_var="CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_LINKER"
flags_var="CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_RUSTFLAGS"
if [ "$arch" != "$host" ]; then export "$linker_var=rust-lld"; fi
# No path of this machine in it: the checkout's (its own, and the link's it is
# built through), Cargo's and rustup's homes are named the same everywhere. A
# trailing / would keep a map from matching.
trim_slash() { local p="$1"; while [ "${#p}" -gt 1 ] && [ "${p%/}" != "$p" ]; do p="${p%/}"; done; printf '%s' "$p"; }
repo="$(cd "$node/../../.." && pwd -P)"
cargo_home="$(trim_slash "${CARGO_HOME:-$HOME/.cargo}")"
rustup_home="$(trim_slash "${RUSTUP_HOME:-$HOME/.rustup}")"
# std's files are /rustc/<commit>/... to rustc, but where they are on disk when
# the optional rust-src component is installed: named the first way again. Last
# of the maps, as rustc takes the last that matches and rustup's does too.
sysroot="$(rustc --print sysroot || true)"
sysroot="$(trim_slash "$sysroot")"
rustc_commit="$(rustc -vV | sed -n 's/^commit-hash: //p' || true)"
if [ -z "$sysroot" ] || [ -z "$rustc_commit" ]; then
    echo "build.sh: rustc does not say its sysroot ('$sysroot') and commit-hash ('$rustc_commit')" >&2
    exit 1
fi
export "$flags_var=--remap-path-prefix=$repo=/build --remap-path-prefix=$guest_src/repo=/build --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$rustup_home=/rustup --remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rustc/$rustc_commit -C codegen-units=1"
take_guest_src "$repo" || exit 1
guest_src_held=1
# RUSTFLAGS, if the machine sets it, would be used in place of the flags above.
env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_DIR="$work/cargo" CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_DEBUG=0 \
    cargo build --manifest-path "$guest_src/repo/pill/crates/node/Cargo.toml" -p pill-vm-guest --release --target "$target" --locked 9<&-
guest_src_held=0
release_guest_src
guest="$work/cargo/$target/release/pill-vm-guest"

$sudo install -m 0755 "$guest" "$root/usr/local/bin/pill-vm-guest"
$sudo install -m 0755 "$here/init" "$root/init"
# The root is read only in the VM: what init mounts on is made here.
$sudo mkdir -p "$root/mnt/overlay" "$root/mnt/root" "$root/proc" "$root/sys" "$root/dev" "$root/tmp"
# Commands run as a user, never root (the agent picks the working folder's
# owner, else pill, 1000), and nothing turns a user back into root: no
# setuid or setgid program, no su.
echo "pill:x:1000:1000:pill:/home/pill:/bin/bash" | $sudo tee -a "$root/etc/passwd" >/dev/null
echo "pill:x:1000:" | $sudo tee -a "$root/etc/group" >/dev/null
echo "pill:!::0:::::" | $sudo tee -a "$root/etc/shadow" >/dev/null
$sudo mkdir -p "$root/home/pill"
$sudo chown 1000:1000 "$root/home/pill"
$sudo find "$root" -xdev -type f -perm /6000 -exec chmod ug-s {} +
$sudo rm -f "$root/usr/bin/su" "$root/usr/bin/sudo"
printf '127.0.0.1\tlocalhost pill\n::1\tlocalhost pill\n' | $sudo tee "$root/etc/hosts" >/dev/null
: | $sudo tee "$root/etc/resolv.conf" >/dev/null
echo "pill" | $sudo tee "$root/etc/hostname" >/dev/null
# Every file's time is the commit's.
$sudo find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +

# The filesystem, made the same way every time: a fixed id and hash seed, and
# the commit's time for what mkfs stamps.
uuid=8e0d0a3c-5c1e-4c6b-9e2a-70696c6c726f
$sudo rm -f "$out/rootfs.img"
$sudo env E2FSPROGS_FAKE_TIME="$SOURCE_DATE_EPOCH" mkfs.ext4 -q -F -L pill-root -U "$uuid" \
    -E "hash_seed=$uuid,lazy_itable_init=0,lazy_journal_init=0,root_owner=0:0" -d "$root" "$out/rootfs.img" "${size_mb}M"
# mkfs copies each file's ctime, which is when this build made it and
# cannot be set from here: set again in the image, every one the commit's.
# Sorted: find lists a folder in its disk's own order, and debugfs counts the
# blocks it writes, more or fewer by the order, in the superblock
# (s_kbytes_written), so two machines' images differed there.
( cd "$root" && $sudo find . -printf '%P\n' ) | sort | while IFS= read -r path; do
    case "$path" in *'"'*) echo "build.sh: a path with a quote in the root: $path" >&2; exit 1 ;; esac
    printf 'sif "/%s" ctime @%s\n' "$path" "$SOURCE_DATE_EPOCH"
done > "$work/ctime.debugfs"
$sudo env E2FSPROGS_FAKE_TIME="$SOURCE_DATE_EPOCH" debugfs -w -f "$work/ctime.debugfs" "$out/rootfs.img" >/dev/null 2>"$work/ctime.err" || { cat "$work/ctime.err" >&2; exit 1; }
if grep -v '^debugfs ' "$work/ctime.err" | grep -q .; then cat "$work/ctime.err" >&2; exit 1; fi
$sudo chown "$(id -u):$(id -g)" "$out/rootfs.img"

# The kernel.
if [ -z "$kernel" ]; then
    kernel="$work/kernel"
    "$here/kernel/build-kernel.sh" --arch "$arch" --out "$kernel"
fi
install -m 0644 "$kernel/vmlinux" "$out/vmlinux"
rm -f "$out/bzImage"
kernels=(vmlinux)
bzimage_line=""
if [ "$arch" = x86_64 ]; then
    [ -f "$kernel/bzImage" ] || { echo "build.sh: $kernel has no bzImage (build-kernel.sh makes one for x86_64)" >&2; exit 1; }
    install -m 0644 "$kernel/bzImage" "$out/bzImage"
    kernels+=(bzImage)
    bzimage_line="
  \"bzimage_sha256\": \"$(sum "$out/bzImage")\","
fi
install -m 0644 "$kernel/kernel-source.json" "$out/kernel-source.json"
format=raw; [ "$arch" = x86_64 ] && format=elf

# Where every package's source is: Debian's source packages, at the versions
# the locked packages were built from (origins); the same gpl-sources.sh packs.
{
    echo "{"
    echo "  \"name\": \"debian-rootfs\","
    echo "  \"debian\": \"$(cat "$root/etc/debian_version")\","
    echo "  \"snapshot\": \"https://snapshot.debian.org/archive/debian/$DEBIAN_SNAPSHOT/\","
    echo "  \"security_snapshot\": \"https://snapshot.debian.org/archive/debian-security/$DEBIAN_SNAPSHOT/\","
    echo "  \"node\": {\"version\": \"$NODE_VERSION\", \"sha256\": \"$want\", \"source\": \"https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION.tar.xz\", \"source_sha256\": \"$NODE_SOURCE_SHA256\"},"
    printf '  "origins": '; sed '1!s/^/  /' "$work/plan/origins.json" | sed '$s/$/,/'
    echo "  \"packages\": ["
    grep -E '^[^#[:space:]]' "$lock" | sed 's/^\([^= ]*\)=\([^ ]*\) \([^ ]*\) .*$/    {"name": "\1", "version": "\2", "sha256": "\3"}/' | sed '$!s/$/,/'
    echo "  ],"
    echo "  \"added\": [\"pill-vm-guest (MIT, this repository)\", \"init (MIT, this repository)\"]"
    echo "}"
} > "$out/rootfs-source.json"

# --- overlay_template: begin (src/vm/pool.rs's tests run this)
# A VM's overlay, formatted here once: a machine with no mkfs.ext4 (Windows, a
# Mac) writes it for each new VM, which then need not format its own. As long
# as the node makes one (OVERLAY_BYTES in src/vm/image.rs; the two move
# together), and written nowhere but where it is not zeros, as the disk under
# it is: the guest's kernel has no inode table left to clear either. It never
# grows, so it has no resize_inode, whose blocks would be most of it.
# Packed as src/vm/pool.rs (unpack_overlay) reads it: every 4 KiB block that
# is not all zeros after its number, zlib, base64.
overlay_gb=16
overlay_uuid=5b0c1f0e-7a53-4d5e-8a63-70696c6c6f76
truncate -s "${overlay_gb}G" "$work/overlay.img"
env E2FSPROGS_FAKE_TIME="$SOURCE_DATE_EPOCH" mkfs.ext4 -q -F -b 4096 -L pill-overlay -U "$overlay_uuid" -O ^resize_inode \
    -E "hash_seed=$overlay_uuid,assume_storage_prezeroed=1,nodiscard,root_owner=0:0" "$work/overlay.img"
overlay_template="$(python3 -I -B - "$work/overlay.img" <<'PACK'
import base64, os, struct, sys, zlib

BLOCK = 4096
disk = os.open(sys.argv[1], os.O_RDONLY)
size = os.fstat(disk).st_size
packed = []
at = 0
while at < size:
    try:
        data = os.lseek(disk, at, os.SEEK_DATA)
    except OSError:  # no data past here
        break
    at = os.lseek(disk, data, os.SEEK_HOLE)
    for start in range(data - data % BLOCK, at, BLOCK):
        block = os.pread(disk, BLOCK, start)
        if block.count(0) != BLOCK:
            packed.append(struct.pack("<I", start // BLOCK) + block)
print(base64.b64encode(zlib.compress(b"".join(packed), 9)).decode())
PACK
)"
rm -f "$work/overlay.img"
# --- overlay_template: end

# agent_protocol: what the pill-vm-guest packed above speaks
# (REQUIRED_AGENT_PROTOCOL in src/vm/image.rs; the two move together).
cat > "$out/manifest.json" <<JSON
{
  "version": "$version",
  "kernel_sha256": "$(sum "$out/vmlinux")",$bzimage_line
  "rootfs_sha256": "$(sum "$out/rootfs.img")",
  "arch": "$arch",
  "agent_protocol": 2,
  "kernel_format": "$format",
  "overlay_template": "$overlay_template",
  "cmdline": "console=hvc0 root=/dev/vda ro rootfstype=ext4 init=/init quiet panic=-1 lockdown=confidentiality"
}
JSON

# Packed for a release: sparse (the old GNU sparse format, which pill-node's
# unpacker reads), sorted, the commit's time, no owners, gzip without a name
# or time.
archive="pill-vm-image-v${version#v}-linux-$arch.tar.gz"
tar --sort=name --format=gnu --sparse --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    -C "$out" -cf - manifest.json "${kernels[@]}" rootfs.img kernel-source.json rootfs-source.json \
    | gzip -n -9 > "$out/$archive"
# The sources, beside the image in the release.
{
    echo "{"
    echo "  \"image\": \"$archive\","
    echo "  \"image_sha256\": \"$(sum "$out/$archive")\","
    printf '  "kernel": '; sed '1!s/^/  /' "$out/kernel-source.json"; echo ","
    printf '  "rootfs": '; sed '1!s/^/  /' "$out/rootfs-source.json"
    echo "}"
} > "$out/pill-vm-source-v${version#v}-linux-$arch.json"
echo "build.sh: guest image $version for $arch in $out ($archive, $(du -h "$out/$archive" | cut -f1); rootfs.img $(du -h "$out/rootfs.img" | cut -f1) on disk of $((size_mb))M)"
