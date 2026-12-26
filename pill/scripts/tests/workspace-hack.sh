#!/usr/bin/env bash
# Tests of how pill-workspace-hack is wired (pill/.config/hakari.toml),
# offline: every member of pill/Cargo.toml has it as a dev-dependency and
# nothing else, the members hakari.toml excludes do not have it at all, and no
# other workspace's Cargo.lock names it. As a plain dependency (what `cargo
# hakari manage-deps` writes) it would put tests' features in shipped programs
# and its crates in pill-node's lock. With cargo-hakari installed it also
# checks that the generated list is current; without it, that is skipped.
#
#   bash pill/scripts/tests/workspace-hack.sh
set -uo pipefail
pill="$(cd "$(dirname "$0")/../.." && pwd)" || exit 1
root="$(cd "$pill/.." && pwd)" || exit 1
hack=pill-workspace-hack
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }

# The quoted strings of a TOML array, one a line, comments aside.
array() { # <key> <file>
  awk -v key="$1" '
    { sub(/#.*/, "") }
    !on && $0 ~ "^[[:space:]]*" key "[[:space:]]*=[[:space:]]*\\[" { on = 1; sub(/^[^[]*\[/, "") }
    on { line = $0; while (match(line, /"[^"]*"/)) { print substr(line, RSTART + 1, RLENGTH - 2); line = substr(line, RSTART + RLENGTH) } if ($0 ~ /\]/) exit }
  ' "$2"
}
# The tables of a manifest that name the hack crate, one a line.
tables() { # <Cargo.toml>
  awk -v hack="$hack" '
    { sub(/#.*/, "") }
    /^[[:space:]]*\[/ { t = $0; gsub(/^[[:space:]]*\[+|\]+[[:space:]]*$/, "", t); if (index(t, "." hack)) print t; next }
    index($0, hack) { print t }
  ' "$1"
}

members="$(array members "$pill/Cargo.toml")"
excluded="$(array workspace-members "$pill/.config/hakari.toml")"
[ "$(printf '%s\n' "$members" | grep -c .)" -gt 20 ] && ok "pill/Cargo.toml's members are read" || bad "pill/Cargo.toml's members are not read: $members"
[ -n "$excluded" ] && ok "hakari.toml's excluded members are read" || bad "hakari.toml's excluded members are not read"

names="" wrong=0
for m in $members; do
  name="$(awk -F'"' '/^name[[:space:]]*=/ { print $2; exit }' "$pill/$m/Cargo.toml")"
  names="$names $name "
  [ "$name" != "$hack" ] || continue
  in="$(tables "$pill/$m/Cargo.toml" | tr '\n' ' ')"
  if printf '%s\n' "$excluded" | grep -qxF "$name"; then
    [ -z "$in" ] || { wrong=1; bad "$m/Cargo.toml: hakari.toml excludes $name, so no $hack (in: $in)"; }
  elif [ "$in" != "dev-dependencies " ]; then
    wrong=1
    bad "$m/Cargo.toml: $hack = { path = \"../workspace-hack\" } goes in [dev-dependencies], once, and nowhere else (in: ${in:-no table})"
  fi
done
[ "$wrong" = 1 ] || ok "each member has it as a dev-dependency, or is excluded"
for e in $excluded; do
  case "$names" in *" $e "*) ;; *) bad "hakari.toml excludes $e, not a member of pill/Cargo.toml" ;; esac
done

for lock in Cargo.lock pill/crates/node/Cargo.lock pill/crates/node/vm/krun/Cargo.lock pill/crates/node/vm/krun/krunfw/Cargo.lock \
  pill/crates/pdf-wasm/Cargo.lock pill/desktop/Cargo.lock pill/tear-hosts/Cargo.lock; do
  if [ ! -f "$root/$lock" ]; then bad "$lock is not there"
  elif grep -qF "\"$hack\"" "$root/$lock"; then bad "$lock names $hack: a crate it links has it as a plain dependency"
  else ok "$lock does not name it"; fi
done

if command -v cargo-hakari >/dev/null 2>&1; then
  if out="$(cd "$pill" && cargo hakari generate --diff 2>&1 && cargo hakari verify 2>&1)"; then ok "the generated list is current"
  else bad "the generated list is not current (cd pill && cargo hakari generate): $out"; fi
else
  echo "skip the generated list is current: no cargo-hakari here"
fi

echo "workspace-hack.sh: $passed passed, $failed failed"
[ "$failed" = 0 ]
