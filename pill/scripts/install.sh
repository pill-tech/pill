#!/usr/bin/env bash
# Installs pill: https://pill.dev/install.sh, generated from pill/scripts/install.sh in git.
#
#   curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash
#
# At a terminal it asks what to install: the desktop app, an always-on hub,
# or this machine as a node of a hub elsewhere. Told which (an option below),
# or with no terminal to ask on, it never asks and never waits for a key.
#
# Before any downloaded byte runs, the release manifest's signature is checked
# against the release keys below (ssh-keygen -Y verify, or openssl for one
# made in a browser), then its channel, expiry, sequence and version, then
# the size and SHA-256 of what is downloaded (the tarball, or the desktop
# app's installer).
#
#   PILL_VERSION=1.2.3       a release, not the newest
#   PILL_SHA256=<hex>        the download's SHA-256, checked as well
#   PILL_INSTALL_DIR=<dir>   default ~/.local/bin
#   PILL_HOME=<dir>          default ${XDG_DATA_HOME:-~/.local/share}/pill
#   PILL_BASE_URL=<url>      a mirror, https:// or file:// (default https://releases.pill.dev)
#   --allow-downgrade        or PILL_ALLOW_DOWNGRADE=1: install an older release
#   --non-interactive        or PILL_NONINTERACTIVE=1: never ask; the programs
#                            alone, unless an option says more
#   --cli-only               the programs alone
#   --desktop                the desktop app
#   --hub                    or PILL_INSTALL_HUB=1: then run a hub as a service
#                            (systemd on Linux, launchd on macOS); --hub-only
#                            (PILL_HUB_ONLY=1) runs it with no node beside it
#   --node                   then run this machine as a node of a hub elsewhere
#   --help lists their options; --uninstall-hub and --uninstall-node undo them
set -euo pipefail
umask 022

# Everything below runs from main, called on the last line: a download cut
# short (curl | bash) defines a function at most and runs nothing. The body
# is not indented, so the keys block stays byte for byte what
# check-install-keys.sh writes.
main() {

die() { waited; echo "pill install: $*" >&2; exit 1; }

warn() { echo "pill install: $*" >&2; }

# Takes back the line said at a terminal while something takes its time
# (waiting, below).
waiting=0
waited() {
  [ "${waiting:-0}" = 1 ] || return 0
  waiting=0
  printf '\r\033[K' >/dev/tty
}

usage() {
cat <<'USAGE'
Installs pill: https://pill.dev/install.sh

  curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash
  curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --hub

At a terminal, with none of the options that say what to install, it asks.

What to install:
  --desktop                the desktop app: Pill.app on macOS; the .deb, .rpm
                           or .AppImage that fits on Linux
  --hub                    the programs, then a hub as a service: systemd on
                           Linux, launchd on macOS (PILL_INSTALL_HUB=1)
  --hub-only               as --hub, with no node on this machine. Another
                           machine can join it only once its service sets
                           PILL_HUB_NODES to an address that machine reaches:
                           how is said at the end (PILL_HUB_ONLY=1)
  --node                   the programs, then this machine as a node of a hub
                           elsewhere, as a service
  --cli-only               the programs alone: pill, pill-hub, pill-node
  --uninstall-hub          stop and remove the hub's service, keeping its data
  --uninstall-node         stop and remove the node's service, keeping its data
  --non-interactive        never ask (PILL_NONINTERACTIVE=1): --cli-only,
                           unless an option above says otherwise
  --allow-downgrade        install an older release (PILL_ALLOW_DOWNGRADE=1)

With --hub or --hub-only:
  --with-node              run a node beside a hub set up before with --hub-only
  --workspace <name>       a new hub's workspace (PILL_WORKSPACE, "My hive")
  --owner <name>           its first owner (PILL_OWNER, default your user)
  --data <dir>             the hub's data (PILL_HUB_DATA; root: /var/lib/pill-hub
                           or /Library/Application Support/Pill/hub, else
                           ~/.local/share/pill-hub)
  --clients <host:port>    where the hub listens (PILL_HUB_CLIENTS, 127.0.0.1:7420)

With --node:
  --hub-url <address>      the hub's address for nodes, ws:// or wss://
  --join-file <file>       the join token the hub gave, in a file only you can
                           read (mode 600)
  --join-stdin             or the token on standard input (not with curl | bash,
                           whose standard input is this script)
  --node-data <dir>        the node's data (PILL_NODE_DATA; root: /var/lib/pill-node
                           or /Library/Application Support/Pill/node, else
                           ~/.pill/node)

With --hub or --node:
  --service-user <user>    as root: run the service as this user (PILL_HUB_USER)

  PILL_VERSION=1.2.3       a release, not the newest
  PILL_SHA256=<hex>        the download's SHA-256, checked as well
  PILL_INSTALL_DIR=<dir>   default ~/.local/bin (/usr/local/bin for root with a service)
  PILL_HOME=<dir>          default ${XDG_DATA_HOME:-~/.local/share}/pill
  PILL_BASE_URL=<url>      a mirror, https:// or file:// (default https://releases.pill.dev)
  PILL_HUB_HEALTH_TIMEOUT  seconds to wait for the hub to say it is healthy (30)
  PILL_NODE_JOIN_TIMEOUT   seconds to wait for the hub to let the node in (60)
USAGE
}

allow_downgrade="${PILL_ALLOW_DOWNGRADE:-0}"
quiet="${PILL_NONINTERACTIVE:-0}"
# What to install: cli, desktop, hub, node, uninstall-hub or uninstall-node,
# and the option that said so. Empty: it is asked for, or cli.
mode=""
mode_opt=""
workspace="${PILL_WORKSPACE:-My hive}"
owner="${PILL_OWNER:-${USER:-}}"
hub_data="${PILL_HUB_DATA:-}"
clients="${PILL_HUB_CLIENTS:-}"
service_user="${PILL_HUB_USER:-}"
hub_mode="" # only (no node beside the hub) or node; empty: as it was set up
node_hub=""
node_data="${PILL_NODE_DATA:-}"
join_from=""
hub_only=""
node_only=""
either_only=""
set_mode() { # <mode>, asked for by $opt
  [ -z "$mode" ] || [ "$mode" = "$1" ] || die "$mode_opt and $opt do not go together"
  mode="$1"
  mode_opt="$opt"
}
while [ "$#" -gt 0 ]; do
  opt="$1"
  val=""
  case "$opt" in
    --workspace=* | --owner=* | --data=* | --clients=* | --service-user=* | --hub-url=* | --join-file=* | --node-data=*)
      val="${opt#*=}"
      opt="${opt%%=*}"
      [ -n "$val" ] || die "$opt needs a value"
      ;;
    --workspace | --owner | --data | --clients | --service-user | --hub-url | --join-file | --node-data)
      { [ "$#" -ge 2 ] && [ -n "$2" ] && [ "${2#-}" = "$2" ]; } || die "$opt needs a value"
      val="$2"
      shift
      ;;
  esac
  case "$opt" in
    --allow-downgrade) allow_downgrade=1 ;;
    --non-interactive) quiet=1 ;;
    --cli-only) set_mode cli ;;
    --desktop) set_mode desktop ;;
    --hub) set_mode hub ;;
    --hub-only)
      set_mode hub
      [ "$hub_mode" != node ] || die "--with-node and --hub-only do not go together"
      hub_mode=only
      ;;
    --with-node)
      [ "$hub_mode" != only ] || die "--hub-only and --with-node do not go together"
      hub_mode=node
      hub_only="$opt"
      ;;
    --node) set_mode node ;;
    --uninstall-hub) set_mode uninstall-hub ;;
    --uninstall-node) set_mode uninstall-node ;;
    --workspace) workspace="$val"; hub_only="$opt" ;;
    --owner) owner="$val"; hub_only="$opt" ;;
    --clients) clients="$val"; hub_only="$opt" ;;
    --service-user) service_user="$val"; either_only="$opt" ;;
    --data) hub_data="$val"; [ -n "$hub_only" ] || hub_only=--data ;;
    --hub-url) node_hub="$val"; node_only="$opt" ;;
    --node-data) node_data="$val"; [ -n "$node_only" ] || node_only=--node-data ;;
    --join-file | --join-stdin)
      [ -z "$join_from" ] || die "the join token comes from one place: --join-file or --join-stdin, once"
      join_from="${val:--}"
      node_only="$opt"
      ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $opt" ;;
  esac
  shift
done
if [ -z "$mode" ] && { [ "${PILL_INSTALL_HUB:-0}" = 1 ] || [ "${PILL_HUB_ONLY:-0}" = 1 ]; }; then mode=hub; fi
if [ "$mode" = hub ] && [ -z "$hub_mode" ] && [ "${PILL_HUB_ONLY:-0}" = 1 ]; then hub_mode=only; fi
if [ "$mode" != hub ] && [ -n "$hub_only" ]; then
  [ "$mode" = uninstall-hub ] && [ "$hub_only" = --data ] || die "$hub_only goes with --hub"
fi
if [ "$mode" != node ] && [ -n "$node_only" ]; then
  [ "$mode" = uninstall-node ] && [ "$node_only" = --node-data ] || die "$node_only goes with --node"
fi
if [ -n "$either_only" ]; then
  case "$mode" in hub | node) ;; *) die "$either_only goes with --hub or --node" ;; esac
fi
hub=0 uninstall_hub=0 node=0 uninstall_node=0 ask=0
case "$mode" in
  hub) hub=1 ;;
  uninstall-hub) uninstall_hub=1 ;;
  node) node=1 ;;
  uninstall-node) uninstall_node=1 ;;
  "")
    # Asked only of someone there to answer: a terminal this can open (as
    # curl | bash still can), with what it says shown on one. A run whose
    # output is captured (CI, cloud-init, an agent) is never kept waiting.
    if [ "$quiet" != 1 ] && { [ -t 1 ] || [ -t 2 ]; } && (exec 3<>/dev/tty) 2>/dev/null; then ask=1; else mode=cli; fi
    ;;
esac

base="${PILL_BASE_URL:-https://releases.pill.dev}"
base="${base%/}"
install_dir="${PILL_INSTALL_DIR:-$HOME/.local/bin}"
pill_home="${PILL_HOME:-${XDG_DATA_HOME:-$HOME/.local/share}/pill}"
github="https://github.com/pill-tech/pill/releases/download"
case "$base" in https://* | file://*) ;; *) die "PILL_BASE_URL must be https:// or file://" ;; esac
# Root installs for the whole machine whatever is set up there; the programs
# alone go where they always have.
root_install_dir() {
  [ "$mode" = cli ] || [ -n "${PILL_INSTALL_DIR:-}" ] || [ "$(id -u)" != 0 ] || install_dir=/usr/local/bin
}
root_install_dir

# The hub as a service (--hub, --uninstall-hub): pill-watchdog -- pill-hub
# run, under systemd (Linux) or launchd (macOS), for root system-wide or for
# the user alone. Set up only after the release is checked and in place; the
# workspace is made once (a record.db there is kept, never made again), the
# service written atomically, and started, or restarted when what it runs
# changed, or reloaded (SIGHUP: pill-watchdog drains the hub onto the new
# programs) when not. --uninstall-hub removes the service, never its data.

# Is $2, said as $1, one line?
hub_one_line() {
  case "$2" in *$'\n'* | *$'\r'*) die "$1 holds a newline or carriage return" ;; esac
}

# This system, for a service: hub_uid and hub_os.
hub_system() {
  hub_uid="$(id -u)"
  case "$(uname -s)" in
    Linux) hub_os=linux ;;
    Darwin) hub_os=macos ;;
    *) die "a ${svc:-hub} service needs Linux (systemd) or macOS (launchd), not $(uname -s)" ;;
  esac
}

# Checks the hub's options and works out where everything goes: hub_os,
# hub_uid, hub_unit (the unit or plist), hub_domain (launchd's), hub_data,
# hub_probe (the host:port /healthz is asked on), hub_wait. What a service
# set up before says (its data folder, address and user) stands unless
# given again: a bare --hub never moves a hub, and --uninstall-hub names the
# data it leaves. What its unit (and the unit's drop-ins) or plist does not
# say plainly is never guessed: --hub asks for --data, --clients or
# --service-user (all it needs in one refusal, every one read first), and
# --uninstall-hub names no data folder (hub_data left empty). Drop-ins
# outlive --hub (it rewrites the unit alone) and --uninstall-hub, so on
# Linux --hub refuses any that set the data folder, address or another
# user, whatever options it is given and with or without a unit there.
# hub_prev_clients is the address it was set up on, empty when it named
# none or did not say it plainly.
hub_check() {
  local host port re_port re_user unread=0 read_back=0 rc from="" ud=0 uc=0 uu=0 uw=0 what pass d k uv ed may held unit_user=""
  local may_env="(or may: an EnvironmentFile=, an UnsetEnvironment=, a clearing Environment= or a line not plain)"
  hub_system
  hub_where
  hub_prev_clients=""
  if [ -f "$hub_unit" ]; then
    from="$hub_unit"
    if [ "$hub_os" = linux ] && [ -d "$hub_unit.d" ]; then from="$hub_unit and its drop-ins in $hub_unit.d"; fi
    if [ -z "$hub_data" ]; then
      rc=0
      hub_data="$(hub_said PILL_HUB_DATA)" || rc=$?
      if [ "$rc" = 0 ]; then
        read_back=1
      else
        hub_data=""
        unread=1
        ud=1
      fi
    fi
    rc=0
    hub_prev_clients="$(hub_said PILL_HUB_CLIENTS)" || rc=$?
    if [ "$rc" != 0 ]; then
      hub_prev_clients=""
      if [ "$rc" = 2 ] && [ -z "$clients" ]; then uc=1; fi
    fi
    [ -n "$clients" ] || clients="$hub_prev_clients"
    if [ -z "$service_user" ]; then
      rc=0
      service_user="$(hub_said User)" || rc=$?
      if [ "$rc" != 0 ]; then
        service_user=""
        if [ "$rc" = 2 ]; then uu=1; fi
        # What a unit alone says, for its drop-ins below to be held to
        # (uw: not plainly, or it could not be read, so the drop-ins'
        # User= is not held to it). Read as hub_said reads it: a unit
        # that cannot be read is never taken as one naming no user.
        if [ "$rc" = 2 ] && [ "$hub_os" = linux ]; then
          rc=0
          if d="$(cat "$hub_unit" 2>/dev/null)"; then
            unit_user="$(printf '%s\n' "$d" | hub_sd_said User)" || rc=$?
          else
            rc=2
          fi
          if [ "$rc" != 0 ]; then unit_user=""; fi
          if [ "$rc" = 2 ]; then uw=1; fi
        fi
      fi
    fi
  fi
  # The drop-ins alone: what they say overrides the unit --hub writes, so
  # options given (or a unit gone) never make one that sets the data
  # folder, address or another user safe to take. Checked before what the
  # unit and its drop-ins together say, so that drop-ins that cause it are
  # named at once, never after an option that cannot help is asked for.
  if [ "$hub" = 1 ] && [ "$hub_os" = linux ] && [ -d "$hub_unit.d" ]; then
    d="$(hub_sd_dropins 2>/dev/null)" \
      || die "could not read the drop-ins in $hub_unit.d, which apply over the unit --hub writes: make them readable, or remove the ones done with"
    what="" may=0
    if [ -n "$d" ]; then
      # Each variable named; what may set one (when it was not said
      # plainly) follows the ones it is about, never another.
      for k in PILL_HUB_DATA PILL_HUB_CLIENTS; do
        rc=0
        printf '%s\n' "$d" | hub_sd_said "$k" >/dev/null || rc=$?
        if [ "$rc" = 1 ]; then continue; fi
        if [ "$may" = 1 ] && [ "$rc" != 2 ]; then what="$what $may_env"; may=0; fi
        what="${what:+$what, }$k"
        if [ "$rc" = 2 ]; then may=1; fi
      done
      if [ "$may" = 1 ]; then what="$what $may_env"; fi
      rc=0
      uv="$(printf '%s\n' "$d" | hub_sd_said User)" || rc=$?
      held="${service_user:-$unit_user}"
      if [ "$rc" = 2 ]; then what="${what:+$what, }the user it runs as (by a User= not plain, or more than one)"
      elif [ "$rc" = 0 ] && [ "$uw" = 0 ] && [ "$uv" != "$held" ]; then what="${what:+$what, }User=$uv${held:+ (not $held)}"; fi
    fi
    if [ -n "$what" ]; then
      if [ "$hub_uid" = 0 ]; then ed="systemctl edit pill-hub.service"; else ed="systemctl --user edit pill-hub.service"; fi
      die "the drop-ins in $hub_unit.d set $what, which would override the unit --hub writes: take that out of them ($ed, or remove the file), then pass --data, --clients or --service-user instead"
    fi
  fi
  # What the unit (with its drop-ins) did not say plainly: asked for.
  if [ -n "$from" ]; then
    if [ "$hub" = 1 ]; then
      case "$ud$uc$uu" in
        000) ;;
        100) die "could not read PILL_HUB_DATA plainly from $from, set up before: pass --data <its folder> so the hub stays on its workspace" ;;
        010) die "could not read PILL_HUB_CLIENTS plainly from $from, set up before: pass --clients <host:port> so the hub stays on its address" ;;
        001) die "could not read the user it runs as plainly from $from, set up before: pass --service-user <user>, or --uninstall-hub first to set it up afresh" ;;
        *)
          # More than one: each named, and every option it needs, at once.
          what="" pass=""
          if [ "$ud" = 1 ]; then what=PILL_HUB_DATA; pass="--data <its folder>"; fi
          if [ "$uc" = 1 ]; then what="${what:+$what, nor }PILL_HUB_CLIENTS"; pass="${pass:+$pass }--clients <host:port>"; fi
          if [ "$uu" = 1 ]; then what="$what, nor the user it runs as"; pass="$pass --service-user <user>"; fi
          case "$what" in
            *", nor "*) what="${what%%, nor *} plainly from $from, set up before, nor ${what#*, nor }" ;;
          esac
          if [ "$uu" = 1 ]; then die "could not read $what: pass $pass so the hub stays as it was set up, or --uninstall-hub first to set it up afresh"; fi
          die "could not read $what: pass $pass so the hub stays as it was set up"
          ;;
      esac
    fi
  fi
  if [ "$hub" = 1 ]; then
    hub_mode_check
    hub_nodes_check
  fi
  if [ -z "$hub_data" ] && [ "$unread" = 0 ]; then
    if [ "$hub_uid" = 0 ] && [ "$hub_os" = macos ]; then hub_data="/Library/Application Support/Pill/hub"
    elif [ "$hub_uid" = 0 ]; then hub_data=/var/lib/pill-hub
    else hub_data="${XDG_DATA_HOME:-$HOME/.local/share}/pill-hub"; fi
  fi
  [ -n "$clients" ] || clients=127.0.0.1:7420
  # A data folder read back that is no absolute path stops --hub below; it
  # is only not named by --uninstall-hub, which removes the service still.
  if [ "$read_back" = 1 ] && [ "$hub" = 0 ]; then
    case "$hub_data" in /*) ;; *) hub_data="" ;; esac
    case "/$hub_data/" in */../* | */./*) hub_data="" ;; esac
  fi
  if [ -n "$hub_data" ]; then
    hub_one_line "the hub's data folder" "$hub_data"
    case "$hub_data" in /*) ;; *) die "the hub's data folder must be an absolute path, not $hub_data" ;; esac
    case "/$hub_data/" in */../* | */./*) die "the hub's data folder must not hold . or .. ($hub_data)" ;; esac
  fi
  [ "$hub" = 1 ] || return 0
  [ -n "$owner" ] || owner="$(id -un 2>/dev/null || echo owner)"
  hub_one_line "the install folder" "$install_dir"
  hub_one_line "--clients" "$clients"
  hub_one_line "--workspace" "$workspace"
  hub_one_line "--owner" "$owner"
  hub_one_line "--service-user" "$service_user"
  [ -n "$workspace" ] && [ -n "$owner" ] || die "--workspace and --owner need a value"
  case "$install_dir" in /*) ;; *) die "a hub service needs an absolute install folder, not $install_dir" ;; esac
  host="${clients%:*}"
  port="${clients##*:}"
  re_port='^[0-9]{1,5}$'
  if ! { [ "$host" != "$clients" ] && hub_host "$host" && [[ "$port" =~ $re_port ]] && [ "$((10#$port))" -ge 1 ] && [ "$((10#$port))" -le 65535 ]; }; then
    die "--clients must be <host>:<port> (an IPv4 address, a host name or [IPv6], and a port 1 to 65535), not $clients"
  fi
  case "$host" in
    127.0.0.1 | localhost | "[::1]") ;;
    *) warn "--clients $clients can be reached from other machines: 127.0.0.1 with Tailscale Serve, a reverse proxy or the pill.link relay is safer" ;;
  esac
  case "$host" in 0.0.0.0) host=127.0.0.1 ;; "[::]") host="[::1]" ;; esac
  hub_probe="$host:$((10#$port))"
  if [ -n "$service_user" ]; then
    re_user='^[A-Za-z_][A-Za-z0-9_.-]*$'
    [[ "$service_user" =~ $re_user ]] || die "--service-user $service_user is not a user name"
    [ "$hub_uid" = 0 ] || die "--service-user needs root: a user's own service runs as that user"
    id "$service_user" >/dev/null 2>&1 || die "--service-user $service_user: no such user here"
  elif [ "$hub_uid" = 0 ]; then
    warn "the hub, its node and every agent will run as root: --service-user <user> runs them as a user of their own"
  fi
  hub_wait="${PILL_HUB_HEALTH_TIMEOUT:-30}"
  [[ "$hub_wait" =~ ^[0-9]+$ ]] || die "PILL_HUB_HEALTH_TIMEOUT must be a number of seconds, not $hub_wait"
  hub_wait=$((10#$hub_wait))
}

# Does the hub run a node beside it (hub_mode node, the default) or not
# (only: PILL_HUB_LOCAL_NODE=off)? Not told (a bare --hub), it stays as it
# was set up: what its unit or plist says, or on Linux the last drop-in that
# says it, which systemd applies over the unit. A drop-in that would undo
# the mode asked for is refused by its path, as is one not plain. Called
# once hub_check has found every drop-in readable, with no EnvironmentFile=
# or clearing Environment= in it.
hub_mode_check() {
  local f t v rc over="" over_in="" over_said=""
  hub_mode="${hub_mode:-}"
  if [ "$hub_os" = linux ]; then
    while IFS= read -r f; do
      [ -f "$f" ] || continue
      rc=0
      v="$(hub_sd_said PILL_HUB_LOCAL_NODE <"$f")" || rc=$?
      case "$rc" in
        0) over_in="$f"; over_said="$v"; if [ "$v" = off ]; then over=only; else over=node; fi ;;
        1) ;;
        *) die "the drop-in $f sets or unsets PILL_HUB_LOCAL_NODE in a way that cannot be read plainly, and applies over the unit --hub writes: take that out of it, then pass --hub-only or --with-node instead" ;;
      esac
    done <<<"$(hub_sd_files_in "$hub_unit.d")"
  fi
  if [ -z "$hub_mode" ]; then
    hub_mode="${over:-node}"
    if [ -z "$over" ] && [ -f "$hub_unit" ]; then
      rc=0
      if [ "$hub_os" = linux ]; then
        if t="$(cat "$hub_unit" 2>/dev/null)"; then v="$(printf '%s\n' "$t" | hub_sd_said PILL_HUB_LOCAL_NODE)" || rc=$?; else t=""; rc=2; fi
      else
        t=PILL_HUB_LOCAL_NODE
        v="$(hub_said PILL_HUB_LOCAL_NODE)" || rc=$?
      fi
      if [ "$rc" = 0 ] && [ "$v" = off ]; then hub_mode=only; fi
      if [ "$rc" = 2 ]; then
        case "$t" in
          *PILL_HUB_LOCAL_NODE*) die "could not read PILL_HUB_LOCAL_NODE plainly from $hub_unit, set up before: pass --hub-only (no node on this machine) or --with-node" ;;
          *) warn "$hub_unit may have set PILL_HUB_LOCAL_NODE somewhere it cannot be read from: setting the hub up with a node beside it (--hub-only for none)" ;;
        esac
      fi
    fi
  fi
  if [ -n "$over" ] && [ "$over" != "$hub_mode" ]; then
    if [ "$hub_mode" = only ]; then t="--hub-only"; else t="--with-node"; fi
    die "the drop-in $over_in sets PILL_HUB_LOCAL_NODE=$over_said, which would override $t: take that line out of $over_in (or remove the file), then run this again"
  fi
}

# Where the hub takes nodes on other machines (PILL_HUB_NODES), and the
# address they dial (PILL_HUB_NODES_URL), as its unit or plist says them: no
# option sets them, so --hub writes back what is there, or the next upgrade
# would cut every such node off. A drop-in's own stay in it. hub_nodes_on is
# 1 when either is set, whoever says it.
hub_nodes_check() {
  local k v rc rest unsure=""
  hub_nodes="" hub_nodes_url="" hub_nodes_on=0
  if [ "$hub_os" = linux ] && [ -d "$hub_unit.d" ]; then
    rc=0
    hub_sd_dropins 2>/dev/null | hub_sd_said PILL_HUB_NODES >/dev/null || rc=$?
    [ "$rc" = 1 ] || hub_nodes_on=1
  fi
  [ -f "$hub_unit" ] || return 0
  for k in PILL_HUB_NODES PILL_HUB_NODES_URL; do
    rc=0
    if [ "$hub_os" = linux ]; then v="$(hub_sd_said "$k" 2>/dev/null <"$hub_unit")" || rc=$?
    else v="$(hub_said "$k")" || rc=$?; fi
    if [ "$rc" = 1 ]; then continue; fi
    if [ "$rc" != 0 ]; then
      # Said, but not plainly: never dropped in silence. A file the unit
      # reads may say it too, which cannot be known.
      if [ "$hub_os" = linux ] && ! grep -q "$k=" "$hub_unit" 2>/dev/null; then
        unsure=1
        continue
      fi
      if [ "$hub_os" = linux ]; then
        # Plain but for a file systemd reads over it?
        rest="$(grep -v '^[[:space:]]*EnvironmentFile[[:space:]]*=' "$hub_unit" 2>/dev/null)" || rest=""
        if hub_sd_said "$k" <<<"$rest" >/dev/null; then
          die "$hub_unit sets $k, but its EnvironmentFile= may set another over it: take the EnvironmentFile= line out of $hub_unit, with $k there as it should be, then run this again"
        fi
      fi
      die "could not read $k plainly from $hub_unit, set up before, and writing it anew would cut off the nodes on other machines: write it there as one plain line of its own, then run this again"
    fi
    if [ "$k" = PILL_HUB_NODES ]; then hub_nodes="$v" hub_nodes_on=1; else hub_nodes_url="$v"; fi
  done
  [ -z "$unsure" ] || warn "$hub_unit may have set PILL_HUB_NODES somewhere it cannot be read from: if it did, set it again for nodes on other machines"
}

# Where PILL_HUB_NODES is set, for a hub no other machine can join yet: in a
# drop-in on Linux; launchd has none, and reads a plist only as it loads it.
hub_nodes_how() {
  local sc="systemctl --user" lc=launchctl
  if [ "$hub_uid" = 0 ]; then sc=systemctl lc="sudo launchctl"; fi
  echo "  nodes:   other machines cannot join yet. To let them, with an address of this one that they reach:"
  if [ "$hub_os" = linux ]; then
    echo "             $sc edit pill-hub.service, adding the two lines"
    echo "               [Service]"
    echo "               Environment=PILL_HUB_NODES=<address>:<port>"
    echo "             $sc restart pill-hub.service"
  else
    echo "             add PILL_HUB_NODES, <address>:<port>, to EnvironmentVariables in $hub_unit"
    echo "             $lc bootout $hub_domain/dev.pill.hub"
    echo "             $lc bootstrap $hub_domain $(printf %q "$hub_unit")"
  fi
}

# What the service already set up says of $1 (PILL_HUB_DATA,
# PILL_HUB_CLIENTS, User): read back from its unit (with its drop-ins,
# hub_sd_said) or plist, unescaped. Exits 0 with the value, 1 when it says
# none, 2 when what it says is not plain or could not be read at all (a
# unit, drop-in or plist unreadable; a plist that is binary or on one line
# with no plutil to write it out as XML, or not a plist).
hub_said() {
  local t n v r
  if [ "$hub_os" = linux ]; then
    t="$(hub_sd_files 2>/dev/null)" || return 2
    printf '%s\n' "$t" | hub_sd_said "$1"
    return
  fi
  [ "$1" != User ] || set -- UserName
  # plutil writes any plist (binary, as defaults write leaves it, or XML on
  # one line) out as XML, a key or value a line; without it (not macOS),
  # only an XML plist is read, never bytes that are not text.
  if command -v plutil >/dev/null 2>&1; then
    t="$(plutil -convert xml1 -o - "$hub_unit" 2>/dev/null)" || return 2
  else
    [ -r "$hub_unit" ] || return 2
    [ "$(LC_ALL=C head -c 6 "$hub_unit" 2>/dev/null | LC_ALL=C tr -d '\000')" != bplist ] || return 2
    LC_ALL=C tr -d '\000' <"$hub_unit" 2>/dev/null | cmp -s - "$hub_unit" || return 2
    t="$(cat "$hub_unit" 2>/dev/null)" || return 2
    case "$t" in *"<plist"*) ;; *) return 2 ;; esac
  fi
  case "$t" in *"<key>$1</key>"*) ;; *) return 1 ;; esac
  # Said: one <key> line for it, the next line one <string> holding text
  # (a value that is empty, no string, or said twice is not plain).
  n="$(printf '%s\n' "$t" | grep -cF "<key>$1</key>")" || n=0
  [ "$n" = 1 ] || return 2
  v="$(printf '%s\n' "$t" | sed -n "/^[[:blank:]]*<key>$1<\\/key>[[:blank:]]*\$/{n;s/^[[:blank:]]*<string>\\(.*\\)<\\/string>[[:blank:]]*\$/=\\1/p;}")" || return 2
  case "$v" in "" | "=" | *$'\n'*) return 2 ;; esac
  v="${v#=}"
  # No markup in it, and no & but the five entities plutil writes.
  # Each is put out of the way as an x, never dropped, so that what is
  # left around one (&am&lt;p;) cannot close up into another.
  r="${v//&lt;/x}"; r="${r//&gt;/x}"; r="${r//&quot;/x}"; r="${r//&apos;/x}"; r="${r//&amp;/x}"
  case "$r" in *"<"* | *"&"*) return 2 ;; esac
  v="$(printf '%s\n' "$v" | sed -e 's/&lt;/</g' -e 's/&gt;/>/g' -e 's/&quot;/"/g' -e "s/&apos;/'/g" -e 's/&amp;/\&/g')"
  [ -n "$v" ] || return 2
  printf '%s\n' "$v"
}

# The unit, then its drop-ins (hub_sd_dropins). Fails when any of them
# cannot be read: called as t="$(hub_sd_files)", set -e does not stop it,
# so each read is checked here.
hub_sd_files() {
  cat "$hub_unit" || return 1
  hub_sd_dropins
}

# The unit's drop-ins alone (pill-hub.service.d/*.conf, as systemctl edit
# writes them) in the order systemd applies them, each after an empty line.
# Fails when any of them (or their folder) cannot be read.
hub_sd_dropins() {
  local f
  if [ -d "$hub_unit.d" ]; then
    [ -r "$hub_unit.d" ] && [ -x "$hub_unit.d" ] || return 1
  fi
  while IFS= read -r f; do
    [ -f "$f" ] || continue
    echo
    cat "$f" || return 1
  done <<<"$(hub_sd_files_in "$hub_unit.d")"
}

# The drop-ins in the folder $1, a path a line, as systemd orders them: by
# their bytes, whatever this locale's order is. In a subshell, for the
# locale to end with it.
hub_sd_files_in() {
  (
    LC_ALL=C
    for f in "$1"/*.conf; do
      if [ -f "$f" ]; then printf '%s\n' "$f"; fi
    done
  )
}

# The value a unit (on stdin) gives $1, printed (exit 0) when one line
# alone sets it, and plainly: for User, User=name; else Environment="$1=value"
# as hub_systemd_unit writes it, or a bare Environment=$1=value (no space,
# quote or backslash). Spaces around a line's first = are dropped, as
# systemd drops them. Exits 1 when nothing sets it, and 2 when anything
# else might: a line setting more than one, an escape other than \\ or \",
# a % specifier, a second line (for User, one naming another user), a
# line cut with \, an empty value, any EnvironmentFile=, an
# UnsetEnvironment= naming $1 (or empty, or not plain: applied last, it can
# undo any Environment=), or an Environment= that clears the rest. What systemd
# would make of those is not guessed.
hub_sd_said() {
  local line k v kv q found=0 bad=0 out="" re_key='^[A-Za-z_][A-Za-z0-9_]*$'
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in *=*) ;; *) continue ;; esac
    k="${line%%=*}"
    v="${line#*=}"
    k="${k#"${k%%[![:space:]]*}"}"
    k="${k%"${k##*[![:space:]]}"}"
    v="${v#"${v%%[![:space:]]*}"}"
    v="${v%"${v##*[![:space:]]}"}"
    case "$k" in
      User) [ "$1" = User ] || continue ;;
      EnvironmentFile) [ "$1" = User ] || bad=1; continue ;;
      UnsetEnvironment)
        # One naming another variable alone leaves $1 as it was set.
        if [ "$1" != User ]; then
          case " $v " in
            "  " | *[\"\'\\%]* | *[[:space:]]"$1"[[:space:]]* | *[[:space:]]"$1="*) bad=1 ;;
          esac
        fi
        continue
        ;;
      Environment) [ "$1" != User ] || continue ;;
      *) continue ;;
    esac
    case "$v" in "" | *\\) bad=1; continue ;; esac
    if [ "$k" = User ]; then
      # The same user said again (the unit as --hub writes it, and a
      # drop-in it was read back from) is one answer; another is not.
      case "$v" in
        *[[:space:]\"\'%]*) bad=1 ;;
        *) if [ "$found" = 0 ] || [ "$v" != "$out" ]; then found=$((found + 1)); fi; out="$v" ;;
      esac
      continue
    fi
    case "$v" in
      \"*\") kv="${v:1:${#v}-2}"; q=1 ;;
      *[[:space:]\"\']*) kv=""; q=x ;;
      *) kv="$v"; q=0 ;;
    esac
    if [ "$q" != x ] && [ "${kv%%=*}" != "$kv" ] && [[ "${kv%%=*}" =~ $re_key ]] && hub_sd_unescape "${kv#*=}" "$q"; then
      [ "${kv%%=*}" = "$1" ] || continue
      found=$((found + 1))
      out="$hub_v"
    else
      case "$v" in *"$1="*) bad=1 ;; esac
    fi
  done
  [ "$bad" = 0 ] || return 2
  [ "$found" != 0 ] || return 1
  [ "$found" = 1 ] && [ -n "$out" ] || return 2
  printf '%s\n' "$out"
}

# $1, a value from a unit, unescaped into hub_v: %% is a %, and in quotes
# ($2 = 1) \\ and \" are a \ and a "; anything else, a lone " or %, or a
# backslash out of quotes, fails.
hub_sd_unescape() {
  local s="$1" i=0 c
  hub_v=""
  while [ "$i" -lt "${#s}" ]; do
    c="${s:i:1}"
    case "$c" in
      \\)
        [ "$2" = 1 ] || return 1
        i=$((i + 1))
        c="${s:i:1}"
        case "$c" in \\ | \") ;; *) return 1 ;; esac
        ;;
      \") return 1 ;;
      %)
        i=$((i + 1))
        [ "${s:i:1}" = % ] || return 1
        ;;
    esac
    hub_v="$hub_v$c"
    i=$((i + 1))
  done
}

# $1, a --clients, as where it is asked: 0.0.0.0 and localhost on
# 127.0.0.1, [::] on [::1], the port without leading zeros.
hub_addr() {
  local host="${1%:*}" port="${1##*:}"
  case "$host" in 0.0.0.0 | localhost) host=127.0.0.1 ;; "[::]") host="[::1]" ;; esac
  case "$port" in "" | *[!0-9]*) echo "$1" ;; *) echo "$host:$((10#$port))" ;; esac
}

# Does --clients move a service set up before to another address? One that
# named none had no clients' address of its own: any is a move.
hub_moved() {
  [ -z "${hub_prev_clients:-}" ] || [ "$(hub_addr "$clients")" != "$(hub_addr "$hub_prev_clients")" ]
}

# Is $1 an IPv4 address?
hub_ipv4() {
  local re='^[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}$' rest="$1." octet
  [[ "$1" =~ $re ]] || return 1
  while [ -n "$rest" ]; do
    octet="${rest%%.*}"
    rest="${rest#*.}"
    [ "$((10#$octet))" -le 255 ] || return 1
  done
}

# Is $1 (no brackets) an IPv6 address: at most eight groups of 1 to 4 hex
# digits (the last two may be an IPv4 address), one :: at most for the rest?
hub_ipv6() {
  local rest="$1:" group groups=0 gap=0 re='^[0-9A-Fa-f]{1,4}$'
  case "$1" in *:*) ;; *) return 1 ;; esac
  case "$1" in *:::* | *::*::*) return 1 ;; *::*) gap=1 ;; esac
  case "$1" in :[!:]* | *[!:]:) return 1 ;; esac
  while [ -n "$rest" ]; do
    group="${rest%%:*}"
    rest="${rest#*:}"
    [ -n "$group" ] || continue
    groups=$((groups + 1))
    [[ "$group" =~ $re ]] && continue
    [ -z "$rest" ] && hub_ipv4 "$group" || return 1
    groups=$((groups + 1))
  done
  if [ "$gap" = 1 ]; then [ "$groups" -le 7 ]; else [ "$groups" = 8 ]; fi
}

# Is $1 the host of --clients: an IPv4 address, [IPv6] or a host name?
hub_host() {
  local re_name='^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$' re_digits='^[0-9.]+$'
  case "$1" in
    "["*"]") hub_ipv6 "${1:1:${#1}-2}" ;;
    *) if [[ "$1" =~ $re_digits ]]; then hub_ipv4 "$1"; else [[ "$1" =~ $re_name ]]; fi ;;
  esac
}

# Where the service goes: a system one for root, else the user's own.
hub_where() {
  hub_domain=""
  if [ "$hub_os" = linux ] && [ "$hub_uid" = 0 ]; then hub_unit=/etc/systemd/system/pill-hub.service
  elif [ "$hub_os" = linux ]; then hub_unit="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/pill-hub.service"
  elif [ "$hub_uid" = 0 ]; then hub_unit=/Library/LaunchDaemons/dev.pill.hub.plist; hub_domain=system
  else hub_unit="$HOME/Library/LaunchAgents/dev.pill.hub.plist"; hub_domain="gui/$hub_uid"; fi
}

# Runs a command as the service's user (as root with --service-user), else
# as this one.
hub_as() {
  if [ -z "$service_user" ]; then "$@"
  elif command -v runuser >/dev/null 2>&1; then runuser -u "$service_user" -- "$@"
  elif command -v sudo >/dev/null 2>&1; then sudo -u "$service_user" -- "$@"
  else die "running as $service_user needs runuser or sudo"; fi
}

# The service's environment, a KEY=value a line: the folders and programs
# only when they are there (a PILL_HUB_HARNESSES naming no folder stops the
# hub; left out, it uses the harnesses built into it).
hub_env() {
  local node="" # the node's program, here
  echo "PILL_HUB_DATA=$hub_data"
  echo "PILL_HUB_CLIENTS=$clients"
  if [ -n "${hub_nodes:-}" ]; then echo "PILL_HUB_NODES=$hub_nodes"; fi
  if [ -n "${hub_nodes_url:-}" ]; then echo "PILL_HUB_NODES_URL=$hub_nodes_url"; fi
  if [ -d "$share/app" ]; then echo "PILL_HUB_APP=$share/app"; fi
  if [ -d "$share/plugins" ]; then echo "PILL_HUB_PLUGINS=$share/plugins"; fi
  if [ -d "$share/harnesses" ]; then echo "PILL_HUB_HARNESSES=$share/harnesses"; fi
  if [ "$hub_os" = macos ] && [ -x "$share/PillNode.app/Contents/MacOS/pill-node" ]; then node="$share/PillNode.app/Contents/MacOS/pill-node"
  elif [ -x "$install_dir/pill-node" ]; then node="$install_dir/pill-node"; fi
  if [ "${hub_mode:-}" = only ]; then echo "PILL_HUB_LOCAL_NODE=off"
  elif [ -n "$node" ]; then echo "PILL_HUB_LOCAL_NODE=$node"; fi
  if [ -x "$install_dir/pill-gateway" ]; then echo "PILL_HUB_GATEWAY=$install_dir/pill-gateway"; fi
  echo "PATH=$install_dir:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
}

# A value inside a unit's double quotes: \ and " escaped, % doubled (no
# specifier expands).
hub_sd_quote() {
  printf '%s\n' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/%/%%/g'
}

# A value inside a plist's <string>.
hub_xml() {
  printf '%s\n' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's/"/\&quot;/g' -e "s/'/\\&apos;/g"
}

hub_systemd_unit() {
  local kv
  # After Tailscale, where it is: PILL_HUB_NODES may be its address. `pill`
  # writes this unit too, the same byte for byte.
  printf '%s\n' "[Unit]" "Description=Pill Hub" "After=network-online.target tailscaled.service" "Wants=network-online.target" "" "[Service]" "Type=simple"
  if [ -n "$service_user" ]; then echo "User=$service_user"; fi
  # ExecStart= expands $NAME as well: $$ is a $.
  printf 'ExecStart="%s" -- pill-hub run\n' "$(hub_sd_quote "$install_dir/pill-watchdog" | sed 's/\$/$$/g')"
  echo 'ExecReload=/bin/kill -HUP $MAINPID'
  printf '%s\n' "Restart=on-failure" "RestartSec=2" "KillMode=mixed" "TimeoutStopSec=30"
  if [ "$hub_uid" = 0 ]; then echo "LimitNOFILE=65536"; fi
  hub_env | while IFS= read -r kv; do printf 'Environment="%s"\n' "$(hub_sd_quote "$kv")"; done
  echo
  echo "[Install]"
  if [ "$hub_uid" = 0 ]; then echo "WantedBy=multi-user.target"; else echo "WantedBy=default.target"; fi
}

hub_launchd_plist() {
  hub_plist dev.pill.hub "$hub_data/logs/pill-hub" hub_env "<true/>" "$install_dir/pill-watchdog" "--" "pill-hub" "run"
}

# <label> <logs, less .out.log> <environment function> <KeepAlive> <program and arguments...>
hub_plist() {
  local kv label="$1" logs="$2" env_of="$3" keep="$4"
  shift 4
  cat <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
PLIST
  printf '  <string>%s</string>\n  <key>ProgramArguments</key>\n  <array>\n' "$label"
  while [ "$#" -gt 0 ]; do
    printf '    <string>%s</string>\n' "$(hub_xml "$1")"
    shift
  done
  echo "  </array>"
  echo "  <key>EnvironmentVariables</key>"
  echo "  <dict>"
  "$env_of" | while IFS= read -r kv; do
    printf '    <key>%s</key>\n    <string>%s</string>\n' "${kv%%=*}" "$(hub_xml "${kv#*=}")"
  done
  echo "  </dict>"
  if [ -n "$service_user" ]; then printf '  <key>UserName</key>\n  <string>%s</string>\n' "$(hub_xml "$service_user")"; fi
  printf '  <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  %s\n' "$keep"
  printf '  <key>StandardOutPath</key>\n  <string>%s</string>\n' "$(hub_xml "$logs.out.log")"
  printf '  <key>StandardErrorPath</key>\n  <string>%s</string>\n' "$(hub_xml "$logs.err.log")"
  printf '</dict>\n</plist>\n'
}

# <file> <render function>: what it prints, renamed over the file;
# hub_changed is 1 when that changed it, 0 when it was the same already.
hub_put() {
  local dir new
  dir="$(dirname "$1")"
  new="$dir/.$(basename "$1").new.$$"
  mkdir -p "$dir" || die "could not make $dir"
  "$2" >"$new" || { rm -f "$new"; die "could not write $1"; }
  if [ -f "$1" ] && cmp -s "$new" "$1"; then
    rm -f "$new"
    hub_changed=0
    return 0
  fi
  chmod 644 "$new"
  mv -f "$new" "$1" || { rm -f "$new"; die "could not put $1 in place"; }
  hub_changed=1
}

# Is folder $1 safe for root to make a folder in that it then gives to the
# service's user: a folder, not a link, root's own, and no one else may
# write in it (so no one can swap what is made there for a link)? A folder
# further up ($2 = above) others may write is taken when it is sticky (as
# /tmp is): there only the owner of what is in it can move or remove it.
hub_safe_parent() {
  local mode owner real suggest="/var/lib/pill-${svc:-hub}"
  [ "$hub_os" != macos ] || suggest="/Library/Application Support/Pill/${svc:-hub}"
  if [ -L "$1" ]; then
    real="$(CDPATH='' cd -P -- "$1" 2>/dev/null && pwd -P)" || real=""
    [ -z "$real" ] || die "$1 is a symbolic link (to $real): refusing to make the ${svc:-hub}'s data folder through it; pass ${svc_opt:---data} under $real instead"
    die "$1 is a symbolic link: refusing to make the ${svc:-hub}'s data folder in it"
  fi
  [ -d "$1" ] || die "$1 is not a folder"
  owner="$(stat -c '%u' "$1" 2>/dev/null || stat -f '%u' "$1" 2>/dev/null)" || owner=""
  # -O: owned by this user. --service-user runs as root alone, so there it
  # is root's own as well; it lets the tests run this as their own user.
  if [ "$owner" != 0 ] && [ ! -O "$1" ]; then
    die "$1 is not root's own: refusing to make the ${svc:-hub}'s data folder for --service-user in it. Make $hub_data as $service_user first (sudo -u $service_user mkdir -m 700 -p $(printf %q "$hub_data")), or pass ${svc_opt:---data} under a folder root owns (e.g. $suggest)"
  fi
  mode="$(stat -c '%a' "$1" 2>/dev/null || stat -f '%Lp' "$1" 2>/dev/null)" || mode=""
  [[ "$mode" =~ ^[0-7]+$ ]] || die "could not read the mode of $1"
  [ "$((8#$mode & 8#022))" = 0 ] || { [ "${2:-}" = above ] && [ -n "$(find "$1" -prune -perm -1000 2>/dev/null)" ]; } \
    || die "$1 can be written by others (mode $mode): refusing to make the ${svc:-hub}'s data folder for --service-user in it"
}

# The data folder hub_data (the hub's, or as svc says the node's). As root
# with --service-user, it is made (never through a link) and given to that
# user, and nothing in it is ever written as root again: logs/, and the
# hub's workspace, are made as that user.
hub_make_data() {
  local parent up logf
  if [ -n "$service_user" ] && [ -L "$hub_data" ]; then die "$hub_data is a symbolic link: refusing it as the ${svc:-hub}'s data folder for --service-user"; fi
  if [ ! -d "$hub_data" ]; then
    parent="$(dirname "$hub_data")"
    if [ -n "$service_user" ]; then
      up="$parent"
      while [ ! -e "$up" ] && [ ! -L "$up" ]; do up="$(dirname "$up")"; done
      hub_safe_parent "$up"
      while [ "$up" != / ]; do
        up="$(dirname "$up")"
        hub_safe_parent "$up" above
      done
    fi
    mkdir -p "$parent" || die "could not make $parent"
    if [ -n "$service_user" ]; then hub_safe_parent "$parent"; fi
    mkdir -m 700 "$hub_data" || die "could not make $hub_data"
    if [ -n "$service_user" ]; then chown -h "$service_user" "$hub_data" || die "could not give $hub_data to $service_user"; fi
  elif [ -n "$service_user" ]; then
    hub_as test -r "$hub_data" -a -w "$hub_data" -a -x "$hub_data" \
      || die "$hub_data is there, but $service_user cannot read and write it: give it to $service_user (chown -R $service_user) or pass another ${svc_opt:---data}"
  fi
  if [ "$hub_os" = macos ]; then
    if [ -n "$service_user" ] && [ -L "$hub_data/logs" ]; then die "$hub_data/logs is a symbolic link: refusing it for --service-user"; fi
    if [ ! -d "$hub_data/logs" ]; then hub_as mkdir -p "$hub_data/logs" || die "could not make $hub_data/logs"
    elif [ -n "$service_user" ]; then
      # launchd writes StandardOutPath and StandardErrorPath there as it.
      hub_as test -w "$hub_data/logs" -a -x "$hub_data/logs" \
        || die "$hub_data/logs is there, but $service_user cannot write in it: give it to $service_user (chown -R $service_user) or pass another ${svc_opt:---data}"
      # And into the logs there already, never through a link.
      for logf in "$hub_data/logs/pill-${svc:-hub}.out.log" "$hub_data/logs/pill-${svc:-hub}.err.log"; do
        if [ -L "$logf" ]; then die "$logf is a symbolic link: refusing it for --service-user"; fi
        if [ -e "$logf" ]; then
          hub_as test -w "$logf" \
            || die "$logf is there, but $service_user cannot write it: give it to $service_user (chown -R $service_user) or pass another ${svc_opt:---data}"
        fi
      done
    fi
  fi
}

# The hub's data folder, and the workspace in it unless there is one already.
hub_init() {
  hub_make_data
  if [ -f "$hub_data/record.db" ]; then
    echo "pill hub: keeping the workspace in $hub_data"
    return 0
  fi
  hub_as env "PILL_HUB_DATA=$hub_data" "$install_dir/pill-hub" init "--workspace=$workspace" "--owner=$owner" >/dev/null \
    || die "pill-hub init could not make a workspace in $hub_data"
  echo "pill hub: made the workspace $workspace in $hub_data"
}

# No service manager to run it: the command that runs it by hand, and exit 1.
hub_manual() {
  warn "$1: no service was set up. Run the hub yourself with:"
  printf '  PILL_HUB_DATA=%q PILL_HUB_CLIENTS=%q %s%q -- pill-hub run\n' "$hub_data" "$clients" "$([ "${hub_mode:-}" != only ] || echo 'PILL_HUB_LOCAL_NODE=off ')" "$install_dir/pill-watchdog" >&2
  exit 1
}

hub_sc() {
  if [ "$hub_uid" = 0 ]; then systemctl "$@"; else systemctl --user "$@"; fi
}

# Is systemd here and answering (for a user, the user's own manager)?
hub_systemd_up() {
  command -v systemctl >/dev/null 2>&1 && hub_sc show-environment >/dev/null 2>&1
}

hub_systemd() {
  local active=0
  if ! hub_systemd_up; then
    if [ "$hub_uid" = 0 ]; then hub_manual "systemd is not running here"; fi
    hub_manual "systemd's user manager does not answer (systemctl --user; is this a login session with XDG_RUNTIME_DIR set?)"
  fi
  if hub_sc is-active --quiet pill-hub.service; then active=1; fi
  if [ "$active" = 0 ] || hub_moved; then hub_port_free "$active"; fi
  hub_put "$hub_unit" hub_systemd_unit
  hub_sc daemon-reload || die "systemctl daemon-reload failed"
  if hub_sc is-active --quiet pill-hub.service; then
    if [ "$hub_changed" = 1 ]; then
      hub_sc restart pill-hub.service || die "could not restart pill-hub.service"
      echo "pill hub: restarted pill-hub.service (its unit changed)"
    else
      hub_sc reload pill-hub.service || die "could not reload pill-hub.service"
      echo "pill hub: reloaded pill-hub.service onto the new programs"
    fi
  else
    hub_sc enable --now pill-hub.service || die "could not start pill-hub.service"
    echo "pill hub: started pill-hub.service"
  fi
  hub_linger
}

# A user's own service ends as they log out, unless they linger.
hub_linger() {
  local linger
  if [ "$hub_uid" != 0 ] && command -v loginctl >/dev/null 2>&1; then
    linger="$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" || linger=""
    [ "$linger" = yes ] || echo "pill ${svc:-hub}: to keep it running after you log out: loginctl enable-linger $(id -un)"
  fi
}

# Loads the plist $1 into hub_domain. A job just booted out can take a
# moment to be gone.
hub_bootstrap() {
  local n=0
  until launchctl bootstrap "$hub_domain" "$1" 2>/dev/null; do
    n=$((n + 1))
    if [ "$n" -ge 5 ]; then
      launchctl bootstrap "$hub_domain" "$1" || die "could not load $1 into $hub_domain (a user's own ${svc:-hub} needs a desktop login; as root it runs system-wide)"
      break
    fi
    sleep 1
  done
}

hub_launchd() {
  local job="$hub_domain/dev.pill.hub" loaded=0
  command -v launchctl >/dev/null 2>&1 || hub_manual "launchctl is not here"
  if launchctl print "$job" >/dev/null 2>&1; then loaded=1; fi
  if [ "$loaded" = 0 ] || hub_moved; then hub_port_free "$loaded"; fi
  hub_put "$hub_unit" hub_launchd_plist
  if [ "$loaded" = 1 ] && [ "$hub_changed" = 0 ]; then
    if launchctl kill SIGHUP "$job" >/dev/null 2>&1; then
      echo "pill hub: reloaded $job onto the new programs"
      return 0
    fi
    launchctl kickstart "$job" >/dev/null 2>&1 || die "could not start $job"
    echo "pill hub: started $job"
    return 0
  fi
  if [ "$loaded" = 1 ]; then launchctl bootout "$job" >/dev/null 2>&1 || true; fi
  launchctl enable "$job" >/dev/null 2>&1 || true
  hub_bootstrap "$hub_unit"
  launchctl kickstart "$job" >/dev/null 2>&1 || true
  if [ "$loaded" = 1 ]; then echo "pill hub: restarted $job (its plist changed)"; else echo "pill hub: started $job"; fi
}

# What /healthz answers on hub_probe, in hub_answer: fails unless 200.
hub_get() {
  hub_answer="$(curl -g --proto '=http' --noproxy '*' -fsS --max-time 2 "http://$hub_probe/healthz" 2>/dev/null)"
}

# The release a hub's built version names, as release::release_version
# reads it: build metadata (+...) dropped, and the commit a plain release
# carries (1.2.3-1a2b3c4d5e6f, 12 or more hex digits) as well; a
# pre-release (1.2.3-rc.1) is kept.
hub_release_of() {
  local v="${1#v}" re_core='^[0-9]+\.[0-9]+\.[0-9]+$' re_commit='^[0-9a-f]{12,}$'
  v="${v%%+*}"
  case "$version" in
    *-*) ;;
    *) case "$v" in *-*) [[ "${v%%-*}" =~ $re_core && "${v#*-}" =~ $re_commit ]] && v="${v%%-*}" ;; esac ;;
  esac
  echo "$v"
}

# /healthz says healthy, and the release just installed.
hub_healthy() {
  local said
  hub_get || return 1
  case "$hub_answer" in *'"phase":"healthy"'* | *'"phase": "healthy"'*) ;; *) return 1 ;; esac
  said="$(printf '%s\n' "$hub_answer" | sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' | head -n 1)"
  [ -n "$said" ] && [ "$(hub_release_of "$said")" = "$version" ]
}

# Starting a hub where something answers /healthz already (another hub,
# the desktop app's) would pass the health check on that one's account.
# With the service running ($1 = 1) on an address it did not say plainly
# (hub_prev_clients empty), what answers may be that service itself: how
# to stop it is said as well.
hub_port_free() {
  local stop
  hub_get || return 0
  if [ "${1:-0}" = 1 ] && [ -z "${hub_prev_clients:-}" ]; then
    if [ "$hub_os" = macos ] && [ "$hub_uid" = 0 ]; then stop="stop dev.pill.hub first (sudo launchctl bootout $hub_domain/dev.pill.hub)"
    elif [ "$hub_os" = macos ]; then stop="stop dev.pill.hub first (launchctl bootout $hub_domain/dev.pill.hub)"
    elif [ "$hub_uid" = 0 ]; then stop="stop pill-hub.service first (systemctl stop pill-hub.service)"
    else stop="stop pill-hub.service first (systemctl --user stop pill-hub.service)"; fi
    die "something already answers on http://$hub_probe/ (another hub, or this one: where it listens now is not known from $hub_unit): $stop, or pass --clients <host:port> with a free port"
  fi
  die "something already answers on http://$hub_probe/ (another hub?): stop it, or pass --clients <host:port> with a free port"
}

hub_logs() {
  if [ "$hub_os" = macos ]; then echo "$hub_data/logs/pill-hub.err.log"
  elif [ "$hub_uid" = 0 ]; then echo "journalctl -u pill-hub.service -n 100"
  else echo "journalctl --user -u pill-hub.service -n 100"; fi
}

hub_wait_healthy() {
  local from
  hub_answer=""
  # By SECONDS, as in node_join.
  from=$SECONDS
  until hub_healthy; do
    if [ "$((SECONDS - from))" -ge "$hub_wait" ]; then
      case "$hub_answer" in
        *healthy*) die "the hub at http://$clients/ is healthy but is not $version, just installed (put back by pill-watchdog?): see $(hub_logs)" ;;
      esac
      die "the hub at http://$clients/ did not say it was healthy within ${hub_wait}s: see $(hub_logs)"
    fi
    sleep 1
  done
}

hub_status() {
  if [ "$hub_os" = macos ] && [ "$hub_uid" = 0 ]; then echo "sudo launchctl print $hub_domain/dev.pill.hub"
  elif [ "$hub_os" = macos ]; then echo "launchctl print $hub_domain/dev.pill.hub"
  elif [ "$hub_uid" = 0 ]; then echo "systemctl status pill-hub.service"
  else echo "systemctl --user status pill-hub.service"; fi
}

# What the hub's list of devices (stdin, as `pill-hub get rows` prints it)
# says: exits 0 when one is paired, 1 when none is, 2 when it cannot be told.
# None is only ever said by a whole answer, one JSON object read to its last
# byte: "ok" true, "has_more" false (a hub from before it answered by the
# page says none, and gives every row), and "revoked" true in every row. One
# cut short, of another shape or longer than any likely list is not told.
hub_devices_said() {
  od -An -v -tu1 | LC_ALL=C awk '
    { for (i = 1; i <= NF; i++) if (n <= 1048576) b[++n] = $i + 0 }
    END { exit said() }

    function said() {
      if (n == 0 || n > 1048576) return 2
      p = 1; rows = -1
      space()
      if (b[p] != 123 || !object("answer", 1)) return 2
      space()
      if (p != n + 1 || ok != "true" || rows < 0) return 2
      if (paired) return 0
      if (odd || (more != "" && more != "false")) return 2
      return 1
    }

    function space() { while (p <= n && (b[p] == 32 || b[p] == 9 || b[p] == 10 || b[p] == 13)) p++ }

    # Any value at p, its kind left in kind.
    function value(where, depth,   c) {
      if (depth > 64) return 0
      space()
      if (p > n) return 0
      c = b[p]
      if (c == 34) { if (!string()) return 0; kind = "string"; return 1 }
      if (c == 123) { if (!object(where, depth)) return 0; kind = "object"; return 1 }
      if (c == 91) { if (!list(where, depth)) return 0; kind = "list"; return 1 }
      kind = ""
      while (p <= n && ((b[p] >= 97 && b[p] <= 122) || (b[p] >= 48 && b[p] <= 57) || b[p] == 43 || b[p] == 45 || b[p] == 46 || b[p] == 69)) {
        if (length(kind) > 32) return 0
        kind = kind sprintf("%c", b[p++])
      }
      return kind == "true" || kind == "false" || kind == "null" || kind ~ /^-?(0|[1-9][0-9]*)([.][0-9]+)?([eE][-+]?[0-9]+)?$/
    }

    # The members of the answer, of a device and of the row in it are looked
    # at; of anything deeper, none is.
    function object(where, depth,   name, into) {
      p++; space()
      if (b[p] == 125) { p++; return 1 }
      while (1) {
        space()
        if (!string()) return 0
        name = str
        space()
        if (b[p++] != 58) return 0
        space()
        into = ""
        if (where == "answer" && name == "result") { if (rows >= 0 || b[p] != 91) return 0; into = "devices" }
        if (where == "device" && name == "row") into = "row"
        if (!value(into, depth + 1)) return 0
        if (where == "answer" && name == "ok") { if (ok != "") return 0; ok = kind }
        if (where == "answer" && name == "has_more") { if (more != "") return 0; more = kind }
        if ((where == "device" || where == "row") && name == "revoked") { if (revoked != "") return 0; revoked = kind }
        space()
        if (b[p] == 44) { p++; continue }
        return b[p++] == 125
      }
    }

    function list(where, depth) {
      if (where == "devices") rows = 0
      p++; space()
      if (b[p] == 93) { p++; return 1 }
      while (1) {
        revoked = where == "devices" ? "" : revoked
        if (!value(where == "devices" ? "device" : "", depth + 1)) return 0
        if (where == "devices") {
          rows++
          if (kind != "object" || (revoked != "true" && revoked != "false")) odd = 1
          else if (revoked == "false") paired = 1
        }
        space()
        if (b[p] == 44) { p++; continue }
        return b[p++] == 93
      }
    }

    # Read as it is written, an escape left as one: no name looked for has any.
    function string(   c) {
      str = ""
      if (p > n || b[p++] != 34) return 0
      while (p <= n) {
        c = b[p++]
        if (c == 34) return 1
        if (c < 32) return 0
        if (c == 92) { if (p > n || b[p] < 32) return 0; p++; str = str "?" }
        else if (length(str) < 64) str = str (c < 127 ? sprintf("%c", c) : "?")
      }
      return 0
    }'
}

# Has the hub a device paired (0), none (1), or could it not be told (2)?
# Asked before a pairing link is: a hub may make one whoever is paired, and
# an upgrade must not leave a link that lets a device in where its output is
# kept (cloud-init, CI).
hub_paired() {
  local said
  said="$(hub_as env "PILL_HUB_DATA=$hub_data" "$install_dir/pill-hub" get rows '{"kind":"device","limit":5000}' 2>/dev/null)" || return 2
  printf '%s\n' "$said" | hub_devices_said
}

hub_provision() {
  local said="" link="" paired=0
  hub_init
  if [ "$hub_os" = linux ]; then hub_systemd; else hub_launchd; fi
  hub_wait_healthy
  echo "pill hub $version is running at http://$clients/"
  if [ "${hub_mode:-}" = only ]; then
    echo "  mode:    hub only, no node on this machine (--hub --with-node adds one)"
    if [ "${hub_nodes_on:-0}" = 0 ]; then hub_nodes_how; fi
  fi
  echo "  data:    $hub_data (back it up: record.db, and master.key when the hub keeps its key there)"
  echo "  status:  $(hub_status)"
  hub_paired || paired=$?
  if [ "$paired" = 1 ]; then
    said="$(hub_as env "PILL_HUB_DATA=$hub_data" "$install_dir/pill-hub" cmd device.pair_link '{}' 2>/dev/null)" || :
    link="$(printf '%s\n' "$said" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p' | head -n 1)"
  fi
  if [ -n "$link" ]; then
    echo "  pair:    $link (once, for a little while)"
    # The device that opens it waits to be let in, at a terminal here.
    if "$install_dir/pill" pair --help </dev/null >/dev/null 2>&1; then echo "  approve: run 'pill' on this machine once you open the link"; fi
  elif [ "$paired" = 0 ] || [[ "$said" == *"already paired"* ]]; then
    # The first device is paired from here; the next from Pill, or by pill pair where there is one.
    if "$install_dir/pill" pair --help </dev/null >/dev/null 2>&1; then echo "  pair:    a device is paired already: add another with pill pair, or in Pill, Settings, Devices"
    else echo "  pair:    a device is paired already: add another in Pill, Settings, Devices"; fi
  else
    printf '  pair:    PILL_HUB_DATA=%q %q cmd device.pair_link %q\n' "$hub_data" "$install_dir/pill-hub" '{}'
  fi
  echo "  remote:  tailscale serve --bg http://$hub_probe (or turn on the pill.link relay in the app)"
  # Never installed here (no silent sudo): the hub fetches a verified
  # build itself when dictation first needs one.
  if ! command -v ffmpeg >/dev/null 2>&1; then
    echo "  ffmpeg:  not on this machine; the hub installs a verified build itself when voice notes need it (or install it: apt install ffmpeg / brew install ffmpeg)"
  fi
  if [ -n "$service_user" ] && ! hub_as test -w "$install_dir"; then
    echo "  updates: re-run this installer as root (in-app self-update needs a service-user-writable install dir)"
  fi
}

hub_uninstall() {
  local found=0 said="" kind=unit
  [ "$hub_os" = linux ] || kind=plist
  if [ -f "$hub_unit" ] && [ -z "$hub_data" ]; then
    if [ "$hub_os" = linux ]; then said="$({ hub_sd_files 2>/dev/null || :; } | grep -E 'PILL_HUB_DATA|^[[:space:]]*(EnvironmentFile|UnsetEnvironment)[[:space:]]*=')" || said=""
    else
      # A binary plist is written out as XML first, where plutil is.
      if command -v plutil >/dev/null 2>&1; then said="$(plutil -convert xml1 -o - "$hub_unit" 2>/dev/null | grep -A 1 '<key>PILL_HUB_DATA</key>')" || said=""; fi
      [ -n "$said" ] || said="$(grep -A 1 '<key>PILL_HUB_DATA</key>' "$hub_unit" 2>/dev/null)" || said=""
    fi
  fi
  if [ -f "$hub_unit" ]; then found=1; fi
  if [ "$hub_os" = linux ]; then
    if hub_systemd_up; then
      if hub_sc cat pill-hub.service >/dev/null 2>&1; then found=1; hub_sc disable --now pill-hub.service >/dev/null 2>&1 || true; fi
      rm -f "$hub_unit" || die "could not remove $hub_unit"
      hub_sc daemon-reload >/dev/null 2>&1 || true
      hub_sc reset-failed pill-hub.service >/dev/null 2>&1 || true
    else
      rm -f "$hub_unit" || die "could not remove $hub_unit"
    fi
  else
    if command -v launchctl >/dev/null 2>&1 && launchctl print "$hub_domain/dev.pill.hub" >/dev/null 2>&1; then
      found=1
      launchctl bootout "$hub_domain/dev.pill.hub" >/dev/null 2>&1 || true
    fi
    rm -f "$hub_unit" || die "could not remove $hub_unit"
  fi
  if [ "$found" = 1 ]; then echo "pill hub: the service is stopped and removed ($hub_unit)"; else echo "pill hub: no hub service was set up here ($hub_unit)"; fi
  if [ -n "$hub_data" ]; then
    echo "pill hub: its data is kept in $hub_data (record.db, master.key): remove that folder yourself to delete the workspace"
  else
    echo "pill hub: its data folder was left untouched: $hub_unit did not name it plainly, so it is wherever that $kind's PILL_HUB_DATA pointed"
    if [ -n "$said" ]; then printf '%s\n' "$said" | sed 's/^/  as it said: /'; fi
  fi
  if [ "$hub_os" = linux ] && [ -d "$hub_unit.d" ]; then
    echo "pill hub: its drop-ins in $hub_unit.d are left in place (they apply again to a hub set up later): remove them yourself if they are done with"
  fi
}

# This machine as a node of a hub elsewhere, as a service (--node,
# --uninstall-node): pill-node run, set up as the hub's is, with the hub_*
# functions above (hub_unit and the rest then name the node's: node_as_svc).
# It joins first, by hand, with the token on its standard input alone; its
# key is then kept in its data folder, and the service is written only once
# the hub has let it in, with no token in it, in its arguments or on disk.

# Runs a hub_* function on the node's service.
node_as_svc() {
  local svc=node svc_opt=--node-data hub_unit="$node_unit" hub_data="$node_data"
  "$@"
}

# Where the node's service goes, beside where the hub's would.
node_where() {
  local svc=node
  hub_system
  hub_where
  if [ "$hub_os" = linux ]; then node_unit="$(dirname "$hub_unit")/pill-node.service"; else node_unit="$(dirname "$hub_unit")/dev.pill.node.plist"; fi
}

# Was the node's service set up some other way than --node writes it? It is
# written over or removed only when it was: another may hold the node's key,
# or say where it is, and that node would be lost. --node's own runs
# pill-node run and nothing else (nor by another program, as op run --
# pill-node run), sets no PILL_ variable but its two, and
# has systemd read nothing from a file for it.
node_foreign() {
  local t all vars
  if [ "$hub_os" = linux ]; then
    t="$(cat "$node_unit" 2>/dev/null)" || die "could not read $node_unit, set up before: make it readable, then run this again"
    all="$(node_as_svc hub_sd_files 2>/dev/null)" || all="$t"
    # No pipe into grep -q: it ends at its first match, and pipefail would
    # then take what still writes to it, ended by SIGPIPE, for no match.
    if grep -Eq '^[[:space:]]*(EnvironmentFile|PassEnvironment|LoadCredential|LoadCredentialEncrypted|SetCredential|SetCredentialEncrypted|ImportCredential)[[:space:]]*=' <<<"$t"; then return 0; fi
    [ "$(printf '%s\n' "$t" | grep -Ec '^[[:space:]]*Exec[A-Za-z]*[[:space:]]*=')" = 1 ] && grep -Eq '^ExecStart="([^"\\]|\\.)*/pill-node" run$' <<<"$t" || return 0
    vars="$(printf '%s\n' "$t" | grep -Eo 'PILL_[A-Z0-9_]+=')" || vars=""
  else
    if command -v plutil >/dev/null 2>&1; then t="$(plutil -convert xml1 -o - "$node_unit" 2>/dev/null)" || t=""; else t="$(cat "$node_unit" 2>/dev/null)" || t=""; fi
    all="$t"
    case "$t" in *"<key>Program</key>"*) return 0 ;; esac
    printf '%s\n' "$(printf '%s\n' "$t" | tr -d ' \t\n')" | grep -Eq '<key>ProgramArguments</key><array><string>[^<]*/pill-node</string><string>run</string></array>' || return 0
    vars="$(printf '%s\n' "$t" | grep -Eo '<key>PILL_[A-Z0-9_]+</key>' | sed -e 's/^<key>//' -e 's/<.*/=/')" || vars=""
  fi
  case "$all" in *PILL_NODE_KEY* | *PILL_NODE_ID* | *PILL_NODE_JOIN*) return 0 ;; esac
  # What is left once its own two are taken out.
  [ -n "$(printf '%s\n' "$vars" | sed -e '/^PILL_HUB=$/d' -e '/^PILL_NODE_DATA=$/d')" ]
}

# Is $1 a hub's address for nodes: ws:// or wss://, a host name, IPv4 address
# or [IPv6], a port 1 to 65535 if any, and a path if any? With no user in
# it, and nothing a unit or a terminal would read otherwise.
node_hub_ok() {
  local host port="" re='^wss?://(\[[0-9A-Fa-f:.]+\]|[A-Za-z0-9._-]+)(:([0-9]{1,5}))?(/[^[:space:][:cntrl:]"\<>]*)?$' re_name='^[A-Za-z0-9]([A-Za-z0-9._-]*[A-Za-z0-9])?$'
  [[ "$1" =~ $re ]] || return 1
  host="${BASH_REMATCH[1]}" port="${BASH_REMATCH[3]}"
  if [ -n "$port" ]; then [ "$((10#$port))" -ge 1 ] && [ "$((10#$port))" -le 65535 ] || return 1; fi
  case "$host" in
    "["* | *[!0-9.]*) if [ "${host#"["}" != "$host" ]; then hub_host "$host"; else [[ "$host" =~ $re_name ]]; fi ;;
    *) hub_ipv4 "$host" ;;
  esac
}

# Checks --node's options (and --uninstall-node's), before anything is
# downloaded: node_unit, node_hub, node_data, service_user and node_token.
# As with the hub, what the service set up before says stands unless given
# again, is asked for when it is not said plainly, and no drop-in may undo it.
node_check() {
  local f k v rc want="" dropins="" now="" re_user='^[A-Za-z_][A-Za-z0-9_.-]*$'
  node_where
  node_had=0
  if [ -f "$node_unit" ]; then
    node_had=1
    if node_foreign; then die "$node_unit was not set up by this installer, or was changed since (it may hold the node's own key, id or join token, or say where they are): it is left alone. Keep what it holds and remove it yourself to set the node up from here"; fi
  fi
  if [ "$node" = 1 ] && [ "$hub_os" = linux ] && [ -d "$node_unit.d" ]; then
    node_as_svc hub_sd_dropins >/dev/null 2>&1 \
      || die "could not read the drop-ins in $node_unit.d, which apply over the unit --node writes: make them readable, or remove the ones done with"
    dropins="$(hub_sd_files_in "$node_unit.d")"
    while IFS= read -r f; do
      [ -f "$f" ] || continue
      for k in PILL_HUB PILL_NODE_DATA; do
        rc=0
        hub_sd_said "$k" <"$f" >/dev/null || rc=$?
        [ "$rc" = 1 ] || die "the drop-in $f sets (or may set) $k, which would override the unit --node writes: take that out of it, then pass --hub-url or --node-data instead"
      done
    done <<<"$dropins"
  fi
  if [ "$node_had" = 1 ]; then
    now="$(node_as_svc hub_said PILL_HUB)" || now=""
    if [ -z "$node_hub" ]; then
      rc=0
      node_hub="$(node_as_svc hub_said PILL_HUB)" || rc=$?
      if [ "$rc" != 0 ]; then node_hub="" want="--hub-url <address>"; fi
    fi
    if [ -z "$node_data" ]; then
      rc=0
      node_data="$(node_as_svc hub_said PILL_NODE_DATA)" || rc=$?
      if [ "$rc" != 0 ]; then node_data="" want="${want:+$want }--node-data <its folder>"; fi
    fi
    if [ -z "$service_user" ]; then
      # The unit's own alone: a drop-in's is held to it below.
      rc=0
      if [ "$hub_os" = linux ] && [ -r "$node_unit" ]; then service_user="$(hub_sd_said User <"$node_unit")" || rc=$?
      else service_user="$(node_as_svc hub_said User)" || rc=$?; fi
      if [ "$rc" != 0 ]; then service_user=""; fi
      if [ "$rc" = 2 ]; then want="${want:+$want }--service-user <user>"; fi
    fi
    if [ "$node" = 1 ] && [ -n "$want" ]; then die "could not read all of $node_unit, set up before, plainly: pass $want so the node stays as it was set up"; fi
  elif [ -z "$node_data" ]; then
    if [ "$hub_uid" = 0 ] && [ "$hub_os" = macos ]; then node_data="/Library/Application Support/Pill/node"
    elif [ "$hub_uid" = 0 ]; then node_data=/var/lib/pill-node
    else node_data="$HOME/.pill/node"; fi
  fi
  [ "$node" = 1 ] || return 0
  if [ -n "$dropins" ]; then
    while IFS= read -r f; do
      [ -f "$f" ] || continue
      rc=0
      v="$(hub_sd_said User <"$f")" || rc=$?
      [ "$rc" = 1 ] || { [ "$rc" = 0 ] && [ "$v" = "$service_user" ]; } || die "the drop-in $f sets the user the node runs as, which would override the unit --node writes: take that out of it, then pass --service-user instead"
    done <<<"$dropins"
  fi
  hub_one_line "the install folder" "$install_dir"
  hub_one_line "--hub-url" "$node_hub"
  hub_one_line "the node's data folder" "$node_data"
  hub_one_line "--service-user" "$service_user"
  case "$install_dir" in /*) ;; *) die "a node service needs an absolute install folder, not $install_dir" ;; esac
  case "$node_data" in /*) ;; *) die "the node's data folder must be an absolute path, not $node_data" ;; esac
  case "/$node_data/" in */../* | */./*) die "the node's data folder must not hold . or .. ($node_data)" ;; esac
  [ -n "$node_hub" ] || die "--node needs the hub's address for nodes: --hub-url <ws://host:port or wss://...>, with a join token (--join-file or --join-stdin)"
  node_hub_ok "$node_hub" || die "--hub-url must be a ws:// or wss:// address (a host, a port 1 to 65535 and a path, with no user in it), not $(printf '%s' "$node_hub" | LC_ALL=C tr -d '\000-\037\177')"
  if [ -n "$service_user" ]; then
    [[ "$service_user" =~ $re_user ]] || die "--service-user $service_user is not a user name"
    [ "$hub_uid" = 0 ] || die "--service-user needs root: a user's own service runs as that user"
    id "$service_user" >/dev/null 2>&1 || die "--service-user $service_user: no such user here"
  elif [ "$hub_uid" = 0 ]; then
    warn "the node and every agent it runs will run as root: --service-user <user> runs them as a user of their own"
  fi
  if [ -n "$now" ] && [ "$now" != "$node_hub" ]; then
    # Written by hand, it may hold a password: only a plain address is shown.
    if node_hub_ok "$now"; then now="the hub at $now"; else now="another hub"; fi
    warn "this machine is a node of $now now: moving it to $node_hub"
  fi
  node_wait="${PILL_NODE_JOIN_TIMEOUT:-60}"
  [[ "$node_wait" =~ ^[0-9]+$ ]] || die "PILL_NODE_JOIN_TIMEOUT must be a number of seconds, not $node_wait"
  node_wait=$((10#$node_wait))
  node_read_token
  # Joined before: its key is in its data folder, and it needs no token.
  [ -n "$node_token" ] || [ "$node_had" = 1 ] || [ -f "$node_data/node.sqlite3" ] \
    || die "--node needs the join token the hub gave: --join-file <file> (mode 600) or --join-stdin"
}

# The join token, into node_token, unless one was put there already: from
# --join-file, held to what pill-node asks of one, or --join-stdin.
node_read_token() {
  local mode
  node_token="${node_token:-}"
  case "$join_from" in
    "") [ -n "$node_token" ] || return 0 ;;
    -)
      [ ! -t 0 ] || die "--join-stdin takes the token from a pipe: printf '%s' '<token>' | bash install.sh --node --join-stdin ..."
      IFS= read -r node_token || :
      [ -n "$node_token" ] || die "no join token on standard input (with curl | bash it is this script: use --join-file)"
      ;;
    *)
      [ ! -L "$join_from" ] || die "--join-file $join_from is a symbolic link: pass the file itself"
      [ -f "$join_from" ] && [ -r "$join_from" ] || die "--join-file $join_from is not a file that can be read"
      mode="$(stat -c '%a' "$join_from" 2>/dev/null || stat -f '%Lp' "$join_from" 2>/dev/null)" || mode=""
      [[ "$mode" =~ ^[0-7]+$ ]] && [ "$((8#$mode & 8#077))" = 0 ] || die "--join-file $join_from can be read by others: chmod 600 it first"
      IFS= read -r node_token <"$join_from" || :
      [ -n "$node_token" ] || die "--join-file $join_from holds no token on its first line"
      ;;
  esac
  node_token="${node_token#"${node_token%%[![:space:]]*}"}"
  node_token="${node_token%"${node_token##*[![:space:]]}"}"
  case "$node_token" in "" | *[[:space:]]*) die "the join token must be one word, as the hub gave it" ;; esac
}

# The node's program: PillNode.app's on macOS, where the release has it.
node_program() {
  if [ "$hub_os" = macos ] && [ -x "$share/PillNode.app/Contents/MacOS/pill-node" ]; then echo "$share/PillNode.app/Contents/MacOS/pill-node"
  else echo "$install_dir/pill-node"; fi
}

node_env() {
  echo "PILL_HUB=$node_hub"
  echo "PILL_NODE_DATA=$node_data"
  echo "PATH=$install_dir:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
}

node_systemd_unit() {
  local kv
  printf '%s\n' "[Unit]" "Description=Pill Node" "After=network-online.target" "Wants=network-online.target" "" "[Service]" "Type=simple"
  if [ -n "$service_user" ]; then echo "User=$service_user"; fi
  printf 'ExecStart="%s" run\n' "$(hub_sd_quote "$(node_program)" | sed 's/\$/$$/g')"
  printf '%s\n' "Restart=on-failure" "RestartSec=5" "KillMode=mixed" "TimeoutStopSec=30"
  if [ "$hub_uid" = 0 ]; then echo "LimitNOFILE=65536"; fi
  node_env | while IFS= read -r kv; do printf 'Environment="%s"\n' "$(hub_sd_quote "$kv")"; done
  echo
  echo "[Install]"
  if [ "$hub_uid" = 0 ]; then echo "WantedBy=multi-user.target"; else echo "WantedBy=default.target"; fi
}

# Kept alive after a failure alone: an update of the node's ends it cleanly
# and has launchd start it again itself.
node_launchd_plist() {
  hub_plist dev.pill.node "$node_data/logs/pill-node" node_env "<dict><key>SuccessfulExit</key><false/></dict>" "$(node_program)" run
}

# Is the service there for its manager to run: running, or waiting to be
# started again after it failed?
node_up() {
  if [ "$hub_os" = macos ]; then launchctl print "$hub_domain/dev.pill.node" >/dev/null 2>&1; return; fi
  case "$(hub_sc is-active pill-node.service 2>/dev/null)" in active | activating | reloading) ;; *) return 1 ;; esac
}

# The process it runs as now, printed; fails when there is none. launchctl
# print and systemctl answer as well for one that keeps failing.
node_pid() {
  local pid
  if [ "$hub_os" = macos ]; then pid="$(launchctl print "$hub_domain/dev.pill.node" 2>/dev/null | sed -n 's/^[[:space:]]*pid = \([0-9][0-9]*\)$/\1/p' | head -n 1)" || pid=""
  else
    hub_sc is-active --quiet pill-node.service || return 1
    pid="$(hub_sc show -p MainPID pill-node.service 2>/dev/null | sed -n 's/^MainPID=\([0-9][0-9]*\)$/\1/p')" || pid=""
  fi
  [ "${pid:-0}" != 0 ] && echo "$pid"
}

# Does it stay up once started: one process, the same for 4 s, within 20 s?
node_stays() {
  local pid was="" same=0 n=0
  while [ "$n" -lt 20 ]; do
    pid="$(node_pid)" || pid=""
    if [ -n "$pid" ] && [ "$pid" = "$was" ]; then same=$((same + 1)); else same=0; fi
    [ "$same" -lt 4 ] || return 0
    # One that ended and was started again has failed already.
    if [ -n "$was" ] && [ "$pid" != "$was" ]; then return 1; fi
    was="$pid"
    n=$((n + 1))
    sleep 1
  done
  return 1
}

node_logs() {
  if [ "$hub_os" = macos ]; then echo "$node_data/logs/pill-node.err.log"
  elif [ "$hub_uid" = 0 ]; then echo "journalctl -u pill-node.service -n 100"
  else echo "journalctl --user -u pill-node.service -n 100"; fi
}

# Starts the service as its unit or plist now says, stopping it first when
# it runs.
node_start() {
  if [ "$hub_os" = linux ]; then
    hub_sc daemon-reload || die "systemctl daemon-reload failed"
    hub_sc enable pill-node.service >/dev/null 2>&1 || die "could not enable pill-node.service"
    hub_sc restart pill-node.service || die "could not start pill-node.service: see $(node_logs)"
  else
    if node_up; then launchctl bootout "$hub_domain/dev.pill.node" >/dev/null 2>&1 || true; fi
    launchctl enable "$hub_domain/dev.pill.node" >/dev/null 2>&1 || true
    node_as_svc hub_bootstrap "$node_unit"
    launchctl kickstart "$hub_domain/dev.pill.node" >/dev/null 2>&1 || true
  fi
}

# ": " and the last line pill-node wrote to $1, less the time and module it is
# stamped with, and any control character: part of it may be the hub's own
# words. Not one on whether this machine can run a VM, which is no reason a
# hub was not joined; with no other, nothing.
node_last() {
  local said
  said="$(LC_ALL=C grep -v -e 'KVM device' -e 'the Isolated VM' "$1" | tail -n 1 | LC_ALL=C tr -d '\000-\037\177' | sed 's/^.* pill_node[A-Za-z0-9_:]*: //')" || :
  if [ -n "$said" ]; then printf ': %s\n' "$said"; fi
}

# Joins the hub with node_token: pill-node join, until the hub has let it
# in, then stopped for the service to take over. The token goes in on its
# standard input, from the shell itself: in no process's arguments or
# environment, and in no file. Fails with why in node_why.
node_join() {
  local from log="$tmp/join.log" as=""
  node_why=""
  if [ -n "$service_user" ]; then
    if command -v runuser >/dev/null 2>&1; then as="runuser -u $service_user --"
    elif command -v sudo >/dev/null 2>&1; then as="sudo -u $service_user --"
    else die "running as $service_user needs runuser or sudo"; fi
  fi
  : >"$log"
  joining=1
  # $as is split into its words; a user name has no space or pattern in it.
  # shellcheck disable=SC2086
  printf '%s\n' "$node_token" | $as env "PILL_NODE_DATA=$node_data" RUST_LOG=info NO_COLOR=1 ${service_user:+"HOME=$node_data"} \
    "$(node_program)" join --join-stdin --hub "$node_hub" >"$log" 2>&1 &
  join_pid=$!
  joining=0
  # By SECONDS, not $(date): bash can lose a Ctrl-C that comes as it runs a
  # $(...), and this would wait on.
  from=$SECONDS
  while :; do
    if grep -q 'hub: connected' "$log"; then break; fi
    if grep -q 'join token was refused' "$log"; then node_why="the hub refused the join token (used, expired or not its own): ask it for a new one"; break; fi
    if ! kill -0 "$join_pid" 2>/dev/null; then
      if grep -q 'hub: connected' "$log"; then break; fi
      node_why="pill-node ended before the hub let it in$(node_last "$log")"
      break
    fi
    if [ "$((SECONDS - from))" -ge "$node_wait" ]; then node_why="$node_hub did not let this machine in within ${node_wait}s$(node_last "$log")"; break; fi
    sleep 1
  done
  if ! node_join_end 30; then node_why="the pill-node that joined would not end, and still holds $node_data: end it, then run this again${node_why:+ ($node_why)}"; fi
  [ -z "$node_why" ]
}

# The processes under $1, a pid a line, that run pill-node: runuser and sudo
# run it as a child of theirs, which outlives them when they are killed.
node_kin() {
  ps -ax -o pid= -o ppid= -o command= 2>/dev/null | awk -v top="$1" '
    { pid[NR] = $1; up[$1] = $2; if (index($0, "pill-node")) runs[$1] = 1 }
    END {
      for (i = 1; i <= NR; i++) {
        at = pid[i]
        for (n = 0; n < 64 && at in up && at != top; n++) at = up[at]
        if (at == top && pid[i] != top && pid[i] in runs) print pid[i]
      }
    }' || :
}

# Ends pill-node join and every pill-node under it, by force after $1 s;
# fails when one is still there. One node at a time holds the data folder,
# so the service is never started beside it.
node_join_end() {
  local kin pid left n=0
  # Interrupted between its start and join_pid being set: the last started.
  # With none started $! is unset, which bash 3.2 has no default for.
  if [ -z "$join_pid" ] && [ "${joining:-0}" = 1 ]; then set +u; join_pid=$!; set -u; fi
  [ -n "$join_pid" ] || return 0
  kin="$(node_kin "$join_pid")"
  # $kin is pids alone, here and below.
  # shellcheck disable=SC2086
  kill "$join_pid" $kin 2>/dev/null || true
  while :; do
    left=""
    for pid in $join_pid $kin; do
      if kill -0 "$pid" 2>/dev/null; then left="$left $pid"; fi
    done
    [ -n "$left" ] || break
    n=$((n + 1))
    if [ "$n" -gt "$(($1 + 10))" ]; then break; fi
    # $left is pids alone.
    # shellcheck disable=SC2086
    if [ "$n" -gt "$1" ]; then kill -9 $left 2>/dev/null || true; fi
    sleep 1
  done
  if [ -z "$left" ]; then wait "$join_pid" 2>/dev/null || true; fi
  join_pid=""
  [ -z "$left" ]
}

# Starts again the service this stopped to join, if it has not been since:
# the join failed, or this was interrupted (cleanup). In a subshell, so that
# a start that fails is said and ends nothing else.
node_back() {
  local rc=0
  [ "${node_stopped:-0}" = 1 ] || return 0
  # Started, or not to be, only once this is done: interrupted before,
  # cleanup tries again.
  (node_start) || rc=$?
  node_stopped=0
  if [ "$rc" = 0 ]; then warn "the node runs again as it was set up before"
  else warn "the node was stopped, and could not be started again: see $(node_logs)"; fi
}

node_provision() {
  local why="" was=0
  if [ "$hub_os" = linux ]; then
    if ! hub_systemd_up; then
      if [ "$hub_uid" = 0 ]; then why="systemd is not running here"; else why="systemd's user manager does not answer (systemctl --user; is this a login session with XDG_RUNTIME_DIR set?)"; fi
    fi
  elif ! command -v launchctl >/dev/null 2>&1; then why="launchctl is not here"; fi
  if [ -n "$why" ]; then
    # Nothing is joined: a token used once would be spent on nothing.
    warn "$why: no service was set up, and the join token was not used. Run the node yourself with:"
    printf '  PILL_NODE_DATA=%q %q join --join-file <file with the token> --hub %q\n' "$node_data" "$(node_program)" "$node_hub" >&2
    exit 1
  fi
  [ -x "$(node_program)" ] || die "release $version has no pill-node for this system"
  if node_up; then was=1; fi
  node_as_svc hub_make_data
  if [ -n "$node_token" ]; then
    # One node at a time holds the folder.
    if [ "$was" = 1 ]; then
      node_stopped=1
      if [ "$hub_os" = linux ]; then hub_sc stop pill-node.service || die "could not stop pill-node.service"
      else launchctl bootout "$hub_domain/dev.pill.node" >/dev/null 2>&1 || true; fi
    fi
    echo "pill node: joining $node_hub"
    if ! node_join; then
      node_back
      die "$node_why"
    fi
    node_token=""
  fi
  if [ "$hub_os" = linux ]; then hub_put "$node_unit" node_systemd_unit; else hub_put "$node_unit" node_launchd_plist; fi
  if [ "$hub_changed" = 0 ] && [ "$node_program_was" = "$(sha256 "$(node_program)")" ] && node_pid >/dev/null; then
    echo "pill node: already running $version"
  else
    node_stopped="$was"
    node_start
    node_stopped=0
    node_stays || die "the node did not stay up: see $(node_logs)"
    if [ "$was" = 1 ]; then echo "pill node: restarted on $version"; else echo "pill node: started"; fi
  fi
  echo "pill node $version runs as a service, for the hub at $node_hub"
  echo "  data:    $node_data (its key is there)"
  echo "  logs:    $(node_logs)"
  if [ "$hub_os" = linux ]; then node_as_svc hub_linger; fi
}

node_uninstall() {
  local found=0
  if [ -f "$node_unit" ]; then found=1; fi
  if [ "$hub_os" = linux ]; then
    if hub_systemd_up; then
      if hub_sc cat pill-node.service >/dev/null 2>&1; then found=1; hub_sc disable --now pill-node.service >/dev/null 2>&1 || true; fi
      rm -f "$node_unit" || die "could not remove $node_unit"
      hub_sc daemon-reload >/dev/null 2>&1 || true
      hub_sc reset-failed pill-node.service >/dev/null 2>&1 || true
    else
      rm -f "$node_unit" || die "could not remove $node_unit"
    fi
  else
    if command -v launchctl >/dev/null 2>&1 && node_up; then
      found=1
      launchctl bootout "$hub_domain/dev.pill.node" >/dev/null 2>&1 || true
    fi
    rm -f "$node_unit" || die "could not remove $node_unit"
  fi
  if [ "$found" = 1 ]; then echo "pill node: the service is stopped and removed ($node_unit)"; else echo "pill node: no node service was set up here ($node_unit)"; fi
  if [ -n "$node_data" ]; then echo "pill node: its data is kept in $node_data, with the key its hub knows it by: --node runs it again with no new token"
  else echo "pill node: its data folder was left untouched: $node_unit did not name it plainly"; fi
  if [ "$hub_os" = linux ] && [ -d "$node_unit.d" ]; then
    echo "pill node: its drop-ins in $node_unit.d are left in place: remove them yourself if they are done with"
  fi
}

if [ "$hub" = 1 ] || [ "$uninstall_hub" = 1 ]; then hub_check; fi
if [ "$uninstall_hub" = 1 ]; then
  hub_uninstall
  exit 0
fi
if [ "$node" = 1 ] || [ "$uninstall_node" = 1 ]; then node_check; fi
if [ "$uninstall_node" = 1 ]; then
  node_uninstall
  exit 0
fi

fetch() { # url file; the caller says what failed, in one line
  case "$1" in
    https://*) curl --proto '=https' --tlsv1.2 -fsSL --retry 2 -o "$2" "$1" 2>/dev/null ;;
    file://*) [ "${base#file://}" != "$base" ] || return 1; curl --proto '=file' -fsSL -o "$2" "$1" 2>/dev/null ;;
    *) return 1 ;;
  esac
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else die "no sha256sum or shasum found"; fi
}

# Is $1 older than $2? MAJOR.MINOR.PATCH[-pre], ordered as semver orders them.
older() {
  local a="${1%%+*}" b="${2%%+*}" x y i
  local ac="${a%%-*}" bc="${b%%-*}" ap="" bp=""
  [ "$a" != "$ac" ] && ap="${a#*-}"
  [ "$b" != "$bc" ] && bp="${b#*-}"
  IFS=. read -r -a x <<<"$ac"; IFS=. read -r -a y <<<"$bc"
  for i in 0 1 2; do
    [ "$((10#${x[i]}))" -lt "$((10#${y[i]}))" ] && return 0
    [ "$((10#${x[i]}))" -gt "$((10#${y[i]}))" ] && return 1
  done
  [ -z "$ap" ] && return 1
  [ -z "$bp" ] && return 0
  IFS=. read -r -a x <<<"$ap"; IFS=. read -r -a y <<<"$bp"
  for ((i = 0; i < ${#x[@]} && i < ${#y[@]}; i++)); do
    [ "${x[i]}" = "${y[i]}" ] && continue
    if [[ "${x[i]}" =~ ^[0-9]+$ && "${y[i]}" =~ ^[0-9]+$ ]]; then [ "$((10#${x[i]}))" -lt "$((10#${y[i]}))" ]; return; fi
    [[ "${x[i]}" =~ ^[0-9]+$ ]] && return 0
    [[ "${y[i]}" =~ ^[0-9]+$ ]] && return 1
    [[ "${x[i]}" < "${y[i]}" ]]; return
  done
  [ "${#x[@]}" -lt "${#y[@]}" ]
}

command -v curl >/dev/null 2>&1 || die "curl is needed"

tmp="$(mktemp -d)"
# A relative TMPDIR: apt and dnf would take what is in it for a package's name.
case "$tmp" in /*) ;; *) tmp="$PWD/$tmp" ;; esac
mounted="" # the disk image mounted, while it is
join_pid="" # pill-node join, while it runs
joining=0 # 1 as it is started, until join_pid says it is
node_stopped=0 # 1 while the node's service is stopped for that
unmount() {
  [ -n "$mounted" ] || return 0
  hdiutil detach "$mounted" -quiet >/dev/null 2>&1 || hdiutil detach "$mounted" -force -quiet >/dev/null 2>&1 || true
  mounted=""
}
cleanup() {
  # This shell's to do alone: a Ctrl-C as bash forks for a $(...) can have the
  # child run this as well, and start the node again beside it.
  [ "$BASH_SUBSHELL" = 0 ] || return 0
  # Seen through: a second Ctrl-C would leave the node stopped.
  trap '' INT TERM HUP
  node_join_end 5 || warn "a pill-node this started to join still runs, and holds $node_data"
  node_back
  unmount
  rm -rf "$tmp"
}
trap cleanup EXIT
# Ignored from the first on: Ctrl-C reaches what bash waits for as well, and
# bash then raises it again, which would end cleanup before it is done.
interrupted() { trap '' HUP INT TERM; exit "$1"; }
# The ) on a line of its own is for bash 5.2: a signal that waits as it comes
# to a $(...) has its trap read as what is in there, up to a ). With none
# that is a syntax error, and the signal is lost or this exits 2. Read as any
# other trap, the first line exits before the second is looked at.
interrupts() {
  trap 'interrupted 129
)' HUP
  trap 'interrupted 130
)' INT
  trap 'interrupted 143
)' TERM
}
interrupts

# Did the YubiKey that made the release signature have its PIN given? The
# release keys are YubiKeys made with -O verify-required, but ssh-keygen -Y
# verify takes a YubiKey signature whatever its FIDO flags say (neither touch
# nor PIN), and its allowed signers have no option to ask for them. So they
# are read from what ssh-keygen -vv says of the signature it has just
# verified (the flags are signed with the rest): it must say it was touched
# (0x01) and its PIN given (0x04). A plain Ed25519 key's (the test keys') has
# no flags. OpenSSH prints them from 8.2 on (checked above); output without
# them fails closed.
pin_given() { # ssh-keygen -vv -Y verify's output
  local flags
  if grep -q '^Good "pill-release" signature for pill-release with ED25519 key SHA256:' "$1"; then return 0; fi
  grep -q '^Good "pill-release" signature for pill-release with ED25519-SK key SHA256:' "$1" || return 1
  # Its log lines end in \r\n.
  flags="$(tr -d '\r' <"$1" | sed -n 's/^debug[0-9]: [A-Za-z_]*: signature details: counter = [0-9]*, flags = 0x\([0-9a-f][0-9a-f]\)$/\1/p')"
  [ "$(printf '%s\n' "$flags" | grep -c .)" = 1 ] && [ $((0x$flags & 5)) = 5 ]
}

# Can the ssh-keygen here check a release signature?
ssh_ready() {
  local ssh_v major minor
  command -v ssh-keygen >/dev/null 2>&1 || die "ssh-keygen (OpenSSH 8.2 or later) is needed to check the release signature"
  ssh_v="$(ssh -V 2>&1 | sed -n 's/^OpenSSH_\([0-9]*\)\.\([0-9]*\).*/\1 \2/p')" || ssh_v=""
  if [ -n "$ssh_v" ]; then
    read -r major minor <<<"$ssh_v"
    [ "$major" -gt 8 ] || { [ "$major" -eq 8 ] && [ "$minor" -ge 2 ]; } || die "OpenSSH $major.$minor is too old to check the release signature; 8.2 or later is needed"
  fi
}

# A signature may also be a YubiKey's made in a browser (WebAuthn, ES256):
# lines naming the key and holding, in base64url, what the YubiKey signed.
# webauthn_ok checks one with openssl, awk and od alone. The text the browser
# writes (clientDataJSON) is read by a whole JSON reader, never by looking
# for a string in it, so nothing inside another value passes for a member.

# Decodes $1, base64url with no padding, on to stdout. Only the one way of
# writing the bytes is taken.
webauthn_bytes() {
  local octal
  case "$1" in *[!A-Za-z0-9_-]*) return 1 ;; esac
  octal="$(LC_ALL=C awk -v s="$1" '
    BEGIN {
      abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
      n = length(s)
      if (n == 0 || n % 4 == 1) exit 1
      v = 0; bits = 0
      for (i = 1; i <= n; i++) {
        k = index(abc, substr(s, i, 1)) - 1
        if (k < 0) exit 1
        v = v * 64 + k; bits += 6
        if (bits >= 8) {
          bits -= 8; low = bits == 4 ? 16 : bits == 2 ? 4 : 1; byte = int(v / low); v -= byte * low
          printf "\\%03o", byte
        }
      }
      exit v != 0
    }')" || return 1
  # \ooo escapes alone: no % to read.
  # shellcheck disable=SC2059
  printf "$octal"
}

# The bytes of stdin, in hex.
webauthn_hex() { od -An -v -tx1 | tr -d ' \t\n'; }

# Is stdin (clientDataJSON) one JSON object that says "type" webauthn.get,
# "challenge" $1 and "origin" $2, each once, and "crossOrigin" false if at
# all? Every byte is read: any that is no part of the object fails it, as
# does text that is not UTF-8. Strings are held with whatever is not plain
# ASCII written \N;, so an escaped name is the name it stands for.
webauthn_client() {
  od -An -v -tu1 | LC_ALL=C awk -v challenge="$1" -v origin="$2" '
    { for (i = 1; i <= NF; i++) b[++n] = $i + 0 }
    END { exit !client() }

    function client(   name, text, said) {
      want["type"] = "webauthn.get"; want["challenge"] = challenge; want["origin"] = origin
      for (i = 97; i <= 122; i++) code[sprintf("%c", i)] = i
      if (n == 0 || n > 4096 || !utf8()) return 0
      p = 1
      space()
      if (b[p++] != 123) return 0
      space()
      if (b[p] == 125) return 0
      while (1) {
        space()
        if (!string()) return 0
        name = str
        space()
        if (b[p++] != 58) return 0
        str = ""
        if (!value(1)) return 0
        text = str
        if (name in want || name == "crossOrigin") {
          if (name in said) return 0
          said[name] = 1
          if (name == "crossOrigin") { if (kind != "false") return 0 }
          else if (kind != "string" || text "" != want[name] "") return 0
        }
        space()
        if (b[p] == 44) { p++; continue }
        if (b[p++] != 125) return 0
        break
      }
      space()
      return p == n + 1 && ("type" in said) && ("challenge" in said) && ("origin" in said)
    }

    function space() { while (p <= n && (b[p] == 32 || b[p] == 9 || b[p] == 10 || b[p] == 13)) p++ }

    # Any value at p, its kind left in kind (and the text of a string in str).
    function value(depth,   c) {
      if (depth > 64) return 0
      space()
      if (p > n) return 0
      c = b[p]
      if (c == 34) { if (!string()) return 0; kind = "string"; return 1 }
      if (c == 123 || c == 91) { if (!nest(depth, c == 123)) return 0; kind = "nest"; return 1 }
      if (c == 116) { kind = "true"; return word("true") }
      if (c == 102) { kind = "false"; return word("false") }
      if (c == 110) { kind = "null"; return word("null") }
      kind = "number"
      return number()
    }

    function word(w,   j) {
      for (j = 1; j <= length(w); j++) if (p > n || b[p++] != code[substr(w, j, 1)]) return 0
      return 1
    }

    function nest(depth, object,   close_) {
      close_ = object ? 125 : 93
      p++; space()
      if (b[p] == close_) { p++; return 1 }
      while (1) {
        if (object) { space(); if (!string()) return 0; space(); if (b[p++] != 58) return 0 }
        if (!value(depth + 1)) return 0
        space()
        if (b[p] == 44) { p++; continue }
        return b[p++] == close_
      }
    }

    function digits(   from) { from = p; while (p <= n && b[p] >= 48 && b[p] <= 57) p++; return p > from }

    function number() {
      if (b[p] == 45) p++
      if (b[p] == 48) p++
      else if (!digits()) return 0
      if (b[p] == 46) { p++; if (!digits()) return 0 }
      if (b[p] == 101 || b[p] == 69) { p++; if (b[p] == 43 || b[p] == 45) p++; if (!digits()) return 0 }
      return 1
    }

    function hex4(   j, c, v) {
      v = 0
      for (j = 0; j < 4; j++) {
        if (p > n) return -1
        c = b[p++]
        if (c >= 48 && c <= 57) c -= 48
        else if (c >= 65 && c <= 70) c -= 55
        else if (c >= 97 && c <= 102) c -= 87
        else return -1
        v = v * 16 + c
      }
      return v
    }

    function string(   c, v, w) {
      str = ""
      if (p > n || b[p++] != 34) return 0
      while (p <= n) {
        c = b[p++]
        if (c == 34) return 1
        if (c < 32) return 0
        v = c
        if (c == 92) {
          if (p > n) return 0
          c = b[p++]
          if (c == 34 || c == 92 || c == 47) v = c
          else if (c == 98) v = 8
          else if (c == 102) v = 12
          else if (c == 110) v = 10
          else if (c == 114) v = 13
          else if (c == 116) v = 9
          else if (c == 117) {
            v = hex4()
            if (v < 0 || (v >= 56320 && v <= 57343)) return 0
            if (v >= 55296 && v <= 56319) {
              if (b[p] != 92 || b[p + 1] != 117) return 0
              p += 2; w = hex4()
              if (w < 56320 || w > 57343) return 0
            }
          } else return 0
        }
        str = str (v >= 32 && v <= 126 && v != 92 ? sprintf("%c", v) : "\\" v ";")
      }
      return 0
    }

    function utf8(   j, c, more, low, high) {
      for (j = 1; j <= n; j++) {
        c = b[j]
        if (c < 128) continue
        low = 128; high = 191
        if (c >= 194 && c <= 223) more = 1
        else if (c >= 224 && c <= 239) { more = 2; if (c == 224) low = 160; if (c == 237) high = 159 }
        else if (c >= 240 && c <= 244) { more = 3; if (c == 240) low = 144; if (c == 244) high = 143 }
        else return 0
        while (more-- > 0) {
          j++
          if (j > n || b[j] < low || b[j] > high) return 0
          low = 128; high = 191
        }
      }
      return 1
    }'
}

# Is $2 a WebAuthn signature over the file $1, by one of the keys in $3
# (`<id> <rp_id> <PIN required: 1 or 0> <key>` a line)? Works in the folder
# $4. Answers 0 when it is; 2 when the YubiKey was not touched or its PIN not
# given; 1 for anything else. Run as a condition, where set -e does not
# hold: every step says for itself that it failed.
webauthn_ok() {
  local file="$1" sig="$2" keys="$3" d="$4" rp pub auth client made id krp kuv kpub more uv="" hex rp_hash challenge flags
  local -x LC_ALL=C
  mkdir -p "$d" || return 1
  [ "$(wc -c <"$sig" | tr -d ' ')" -le 17408 ] || return 1
  rp="$(sed -n '5s/^rp=//p' "$sig" | tr -d '\000')" || return 1
  pub="$(sed -n '6s/^pub=//p' "$sig" | tr -d '\000')" || return 1
  auth="$(sed -n '7s/^auth=//p' "$sig" | tr -d '\000')" || return 1
  client="$(sed -n '8s/^client=//p' "$sig" | tr -d '\000')" || return 1
  made="$(sed -n '9s/^sig=//p' "$sig" | tr -d '\000')" || return 1
  # Written out again it must be the same file, byte for byte: so there is
  # no other line, order, namespace or ending in it.
  printf '%s\n' "-----BEGIN PILL WEBAUTHN SIGNATURE-----" v=1 alg=ES256 ns=pill-release "rp=$rp" "pub=$pub" "auth=$auth" "client=$client" "sig=$made" \
    "-----END PILL WEBAUTHN SIGNATURE-----" >"$d/again" || return 1
  cmp -s "$d/again" "$sig" || return 1

  # The key it names is one of ours.
  while read -r id krp kuv kpub more; do
    case "$id" in "" | "#"*) continue ;; esac
    if [ "$krp" = "$rp" ] && [ "$kpub" = "$pub" ] && [ -z "$more" ]; then uv="$kuv"; break; fi
  done <"$keys"
  case "$uv" in 0 | 1) ;; *) return 1 ;; esac

  webauthn_bytes "$auth" >"$d/auth" || return 1
  webauthn_bytes "$client" >"$d/client" || return 1
  webauthn_bytes "$made" >"$d/sig" || return 1

  # A P-256 signature in DER is at most 72 bytes and says its own length.
  # openssl refuses one not in DER, but reads no more than 72 bytes of the
  # file and says nothing of any after them.
  hex="$(webauthn_hex <"$d/sig")" || return 1
  [ "${#hex}" -ge 16 ] && [ "${#hex}" -le 144 ] && [ "${hex:0:2}" = 30 ] && [ $((0x${hex:2:2})) = $((${#hex} / 2 - 2)) ] || return 1

  # What the YubiKey says: the site it signed for, and its flags.
  hex="$(webauthn_hex <"$d/auth")" || return 1
  rp_hash="$(printf '%s' "$rp" | openssl dgst -sha256 -binary 2>/dev/null | webauthn_hex)" || return 1
  [ "${#hex}" -ge 74 ] && [ "${#hex}" -le 8192 ] && [ "${#rp_hash}" = 64 ] && [ "${hex:0:64}" = "$rp_hash" ] || return 1

  # What the browser says: made on that site, for this very file.
  openssl dgst -sha256 -binary <"$file" >"$d/digest" 2>/dev/null || return 1
  [ "$(wc -c <"$d/digest" | tr -d ' ')" = 32 ] || return 1
  challenge="$({ printf 'pill-webauthn-v1\000pill-release\000' && cat "$d/digest"; } | openssl dgst -sha256 -binary 2>/dev/null | openssl enc -base64 2>/dev/null | tr '+/' '-_' | tr -d '=\n')" || return 1
  [ "${#challenge}" = 43 ] || return 1
  webauthn_client "$challenge" "https://$rp" <"$d/client" || return 1

  # The signature over both.
  { cat "$d/auth" && openssl dgst -sha256 -binary <"$d/client" 2>/dev/null; } >"$d/signed" || return 1
  [ "$(wc -c <"$d/signed" | tr -d ' ')" = $((${#hex} / 2 + 32)) ] || return 1
  { echo "-----BEGIN PUBLIC KEY-----" && printf '%s\n' "$pub" | fold -w 64 && echo "-----END PUBLIC KEY-----"; } >"$d/key" || return 1
  openssl dgst -sha256 -verify "$d/key" -signature "$d/sig" "$d/signed" >/dev/null 2>&1 || return 1

  # Now that they are known to be the YubiKey's own words, the flags: it was
  # touched (0x01), and where the key asks for it its PIN given (0x04).
  flags=$((0x${hex:64:2}))
  [ $((flags & 1)) = 1 ] || return 2
  [ "$uv" = 0 ] || [ $((flags & 4)) = 4 ] || return 2
}

cat >"$tmp/allowed_signers" <<'KEYS'
# BEGIN PILL RELEASE KEYS
pill-release namespaces="pill-release" sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIA/+AVc5HgGCHbEVeMJMPMsvSHaN5eXCtIxKR0ENsOgEAAAAEHNzaDpwaWxsLXJlbGVhc2U=
pill-release namespaces="pill-release" sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAAIOyWJ9Uz2syL8uvpa9tbe+oIfc/k0fwHFmGIQ8Ytd/mdAAAAEHNzaDpwaWxsLXJlbGVhc2U=
# END PILL RELEASE KEYS
KEYS
# <id> <rp_id> <PIN required: 1 or 0> <key>: `pill-release webauthn-keys`.
cat >"$tmp/webauthn_keys" <<'KEYS'
# BEGIN PILL WEBAUTHN KEYS
yubikey-web-primary release-sign.pill.dev 1 MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEr1gJz48a01mX4JzKNo36MR2nHX1Btc773q72vVGuimd8z9KIKBKcgB7iinVlL7SgUytt57Ttnpb3ZGr5SdOowQ==
yubikey-web-backup release-sign.pill.dev 1 MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEo1uz2Wnt/0aRrd499yJ2o5X1p3Q5pc7vx71VQPXALh+0DoWuwCZaVZKZRBSCxMAQm8Ds1VzmZQOmhNUtIE2Duw==
# END PILL WEBAUTHN KEYS
KEYS

# How this looks at a terminal (design/headless-tui/setup): bold, dim and
# reversed, with colour alone where there is some, and no sign the terminal's
# locale cannot show. The capsule is three rows of half cells, orange over
# cream, for the header to stand beside: none where it cannot be drawn. Its
# orange is Pill's own where the terminal has every colour, else the nearest
# of 256. The default row is turned round with NO_COLOR too: that is none. The
# terminal's own background is left as it is: this does not know it.
tty_looks() {
  local orange="5;202" cream="5;253" esc=$'\033['
  bold="" dim="" back="" unback="" green="" off="" tick="*" dot="," capsule=("" "" "")
  case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in *[Uu][Tt][Ff]*8*) tick=$'\342\234\223' dot=$' \302\267' ;; esac
  [ "${TERM:-dumb}" != dumb ] || return 0
  back="${esc}1;7m" unback="${esc}0m"
  [ -z "${NO_COLOR:-}" ] || return 0
  bold="${esc}1m" dim="${esc}2m" green="${esc}32m" off="${esc}0m"
  [ "$dot" != , ] || return 0
  case "${COLORTERM:-}" in truecolor | 24bit) orange="2;255;64;25" cream="2;218;213;200" ;; esac
  capsule=(
    "${esc}38;${orange}m"$'\342\226\204'"${esc}48;${orange}m  ${esc}49m"$'\342\226\204'"$off  "
    "${esc}38;${orange}m${esc}48;${cream}m"$'\342\226\200\342\226\200\342\226\200\342\226\200'"$off  "
    "${esc}38;${cream}m"$'\342\226\200'"${esc}48;${cream}m  ${esc}49m"$'\342\226\200'"$off  "
  )
}

# What is being done, said at a terminal until it is done (waited): on a
# line of its own where it cannot be taken back.
wait_for() {
  if [ -n "$off" ]; then
    waiting=1
    printf '  %s%s%s' "$dim" "$1" "$off" >/dev/tty
  else printf '  %s\n' "$1" >/dev/tty; fi
}

# A step done, said at a terminal: <what> <with what>.
step() { printf '  %s%s%s  %-25s%s%s%s\n' "$green" "$tick" "$off" "$1" "$dim" "$2" "$off" >/dev/tty; }

# 1. The manifest and its signature, checked before a field is read.
if [ -n "${PILL_VERSION:-}" ]; then
  want="${PILL_VERSION#v}"
  [[ "$want" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || die "PILL_VERSION $PILL_VERSION is not a version"
  where="$base/v$want/manifest.json"
else
  want=""
  where="$base/channels/stable.json"
fi
m="$tmp/manifest.json"
if [ "$ask" = 1 ]; then
  tty_looks
  wait_for "Checking the release"
fi
fetch "$where" "$m" || die "could not download $where"
fetch "$where.sig" "$m.sig" || die "could not download $where.sig"
unsigned="the release signature does not verify: refusing to install"
no_pin="the release signature does not say the YubiKey was touched and its PIN given: refusing to install"
case "$(head -n 1 "$m.sig" | tr -d '\r\000')" in
  "-----BEGIN SSH SIGNATURE-----")
    ssh_ready
    ssh-keygen -vv -Y verify -f "$tmp/allowed_signers" -I pill-release -n pill-release -s "$m.sig" <"$m" >"$tmp/verify.log" 2>&1 || die "$unsigned"
    pin_given "$tmp/verify.log" || die "$no_pin"
    ;;
  "-----BEGIN PILL WEBAUTHN SIGNATURE-----")
    command -v openssl >/dev/null 2>&1 || die "openssl is needed to check the release signature"
    signed=0
    webauthn_ok "$m" "$m.sig" "$tmp/webauthn_keys" "$tmp/webauthn" || signed=$?
    [ "$signed" != 2 ] || die "$no_pin"
    [ "$signed" = 0 ] || die "$unsigned"
    ;;
  *) die "$unsigned" ;;
esac

# 2. Its fields, in the manifest's fixed one-field-a-line layout.
field() { sed -n "s/^  \"$1\": \(.*\),\$/\1/p" "$m" | head -n 1; }
channel="$(field channel | tr -d '"')"
version="$(field version | tr -d '"')"
seq="$(field manifest_seq)"
expires="$(field expires_at)"
[ "$channel" = stable ] || die "the manifest is for the '$channel' channel, not stable"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || die "the manifest's version is unreadable"
[[ "$seq" =~ ^[0-9]+$ && "$expires" =~ ^[0-9]+$ ]] || die "the manifest is unreadable"
[ -z "$want" ] || [ "$version" = "$want" ] || die "asked for $want, the manifest is for $version"
[ "$(date +%s)" -lt "$expires" ] || die "the manifest expired at $expires: the mirror is stale"
msha="$(sha256 "$m")"
if [ -f "$pill_home/manifest_seq" ]; then
  read -r seen_seq seen_sha <"$pill_home/manifest_seq" || true
  if [[ "${seen_seq:-}" =~ ^[0-9]+$ ]]; then
    [ "$seq" -ge "$seen_seq" ] || die "the manifest's sequence $seq is older than $seen_seq, already installed: refusing a replay"
    [ "$seq" -gt "$seen_seq" ] || [ "$msha" = "${seen_sha:-}" ] || die "a different manifest under sequence $seq, already installed: refusing it"
  fi
fi
case "$(uname -s)" in Linux) os=linux ;; Darwin) os=macos ;; *) die "no build for $(uname -s); see https://pill.dev/download" ;; esac
case "$(uname -m)" in x86_64 | amd64) arch=x86_64 ;; aarch64 | arm64) arch=aarch64 ;; *) die "no build for $(uname -m)" ;; esac
remember_manifest() {
  mkdir -p "$pill_home"
  echo "$seq $msha" >"$pill_home/.manifest_seq.$$"
  mv -f "$pill_home/.manifest_seq.$$" "$pill_home/manifest_seq"
}

# An app, put in place whole in a folder: PillNode.app (a macOS tarball's;
# pill/packaging/macos-node) in share/pill, where its launchd job runs
# Contents/MacOS/pill-node (the node's own app, which macOS charges what the
# node does on screen to, listed in System Settings as Pill Node), and the
# desktop's Pill.app. Copied with cp -Rp beside its place (links stay links,
# modes and times kept: its signature seals every file, so nothing in it is
# changed), then the old one renamed aside, the new one renamed in, the old
# one removed. Put back when the new one cannot go in.
place_app() { # <the app> <the folder it goes in>
  local from="$1" to="$2" app new old
  app="$(basename "$from")"
  new="$to/.$app.new.$$"
  old="$to/.$app.old.$$"
  [ -d "$from/Contents" ] || die "$from is not an app"
  mkdir -p "$to"
  rm -rf "$new" "$old"
  cp -Rp "$from" "$new" || { rm -rf "$new"; die "could not copy $app into $to"; }
  if [ -e "$to/$app" ] || [ -L "$to/$app" ]; then
    mv "$to/$app" "$old" || { rm -rf "$new"; die "could not move the installed $app aside"; }
  fi
  if ! mv "$new" "$to/$app"; then
    if [ -e "$old" ] || [ -L "$old" ]; then mv "$old" "$to/$app" || true; fi
    rm -rf "$new"
    die "could not put $app in place in $to"
  fi
  rm -rf "$old"
}

# The desktop app (--desktop). Its installer is one of the release's own
# files, named in the signed manifest (kind installer) and held to its size
# and SHA-256 there before it is opened, mounted or handed to a package
# manager.

# Which installers fit this system, best first, into desktop_kinds. On Linux
# the one its package manager takes, else (or when the release has none) the
# AppImage; a system whose /usr is an image (rpm-ostree) takes no package.
desktop_kinds_here() {
  desktop_kinds=AppImage
  if [ "$os" = macos ]; then desktop_kinds=dmg
  elif [ -e /run/ostree-booted ]; then :
  elif command -v dpkg >/dev/null 2>&1 && command -v apt-get >/dev/null 2>&1; then desktop_kinds="deb AppImage"
  elif command -v rpm >/dev/null 2>&1 && { command -v dnf || command -v zypper || command -v yum; } >/dev/null 2>&1; then desktop_kinds="rpm AppImage"
  elif command -v dpkg >/dev/null 2>&1; then desktop_kinds="deb AppImage"
  elif command -v rpm >/dev/null 2>&1; then desktop_kinds="rpm AppImage"; fi
}

# This release's installer for this system: desktop_kind, and its line in the
# manifest. Fails when it has none.
desktop_pick() {
  desktop_kinds_here
  for desktop_kind in $desktop_kinds; do
    if artifact installer ".$desktop_kind"; then return 0; fi
  done
  return 1
}

# Where the app goes (desktop_at), and the version there now (desktop_now,
# empty when there is none or it cannot be told).
desktop_find() {
  desktop_now=""
  case "$desktop_kind" in
    dmg)
      desktop_at=/Applications/Pill.app
      if [ ! -w /Applications ] || { [ -e "$desktop_at" ] && [ ! -w "$desktop_at" ]; }; then desktop_at="$HOME/Applications/Pill.app"; fi
      if [ -f "$desktop_at/Contents/Info.plist" ]; then
        desktop_now="$(hub_os=macos hub_unit="$desktop_at/Contents/Info.plist"; hub_said CFBundleShortVersionString)" || desktop_now=""
      fi
      ;;
    deb) desktop_at=/usr/bin/pill-desktop; desktop_now="$(dpkg-query -W -f '${db:Status-Status} ${Version}' pill 2>/dev/null | sed -n 's/^installed //p')" || desktop_now="" ;;
    rpm) desktop_at=/usr/bin/pill-desktop; desktop_now="$(rpm -q --qf '%{VERSION}' pill 2>/dev/null)" || desktop_now="" ;;
    AppImage)
      desktop_at="$install_dir/Pill.AppImage"
      desktop_apps="${XDG_DATA_HOME:-$HOME/.local/share}"
      [ "$(id -u)" != 0 ] || desktop_apps=/usr/local/share
      [ ! -f "$desktop_at" ] || desktop_now="$(sed -n 's/^X-AppImage-Version=//p' "$desktop_apps/applications/dev.pill.app.desktop" 2>/dev/null | head -n 1)" || desktop_now=""
      ;;
  esac
  [[ "$desktop_now" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || desktop_now=""
}

# Before anything is downloaded: an older release is refused unless asked
# for (desktop_back), and so is Pill.app while it runs, its programs being
# inside the folder this replaces.
desktop_check() {
  desktop_back=0
  if [ -n "$desktop_now" ] && older "$version" "$desktop_now"; then
    [ "$allow_downgrade" = 1 ] || die "$version is older than Pill $desktop_now, installed; pass --allow-downgrade to go back"
    desktop_back=1
  fi
  case "$desktop_kind" in
    dmg)
      if [ -e /Applications/Pill.app ] && [ "$desktop_at" != /Applications/Pill.app ]; then warn "/Applications/Pill.app cannot be replaced by this user: installing in $HOME/Applications"; fi
      if ps -axo command= 2>/dev/null | PILL_AT="$desktop_at/Contents/" awk 'index($0, ENVIRON["PILL_AT"]) == 1 { on = 1 } END { exit !on }'; then
        die "Pill is running from $desktop_at: quit it, then run this again"
      fi
      ;;
    AppImage)
      hub_one_line "the install folder" "$install_dir"
      case "$install_dir" in /*) ;; *) die "the desktop app needs an absolute install folder, not $install_dir" ;; esac
      ;;
  esac
}

# The disk image $1, mounted read-only out of sight, its Pill.app copied
# whole into place, and unmounted again whatever happens (cleanup).
desktop_dmg() {
  local dir
  dir="$(dirname "$desktop_at")"
  command -v hdiutil >/dev/null 2>&1 || die "hdiutil is needed to open $(basename "$1")"
  mkdir -p "$tmp/mnt" "$dir" || die "could not make $dir"
  mounted="$tmp/mnt"
  hdiutil attach -nobrowse -readonly -quiet -mountpoint "$mounted" "$1" </dev/null >/dev/null || die "could not mount $(basename "$1")"
  [ -d "$mounted/Pill.app/Contents" ] && [ ! -L "$mounted/Pill.app" ] || die "$(basename "$1") holds no Pill.app"
  place_app "$mounted/Pill.app" "$dir"
  unmount
}

# The package $1, by the system's own package manager, as root: with sudo
# asking for a password only of someone this asked already. When it cannot,
# the checked package is kept, and how to install it said.
desktop_package() {
  local as="" kept
  local -a cmd again
  again=()
  if [ "$desktop_kind" = deb ]; then
    if command -v apt-get >/dev/null 2>&1; then
      cmd=(apt-get install -y)
      if [ "$ask" = 0 ]; then cmd=(env DEBIAN_FRONTEND=noninteractive apt-get install -y)
      elif command -v apt >/dev/null 2>&1; then cmd=(apt install -y); fi
      if [ "$desktop_back" = 1 ]; then cmd+=(--allow-downgrades); fi
      again=(apt-get update)
    else cmd=(dpkg -i); fi
  elif command -v dnf >/dev/null 2>&1; then cmd=(dnf install -y); if [ "$desktop_back" = 1 ]; then cmd=(dnf downgrade -y); fi
  elif command -v zypper >/dev/null 2>&1; then
    # Its signature is the manifest's, checked above; rpm's own it has none
    # of. This lets that one file by, as it is named here, and nothing it
    # brings with it or any repository (--no-gpg-checks would).
    cmd=(zypper --non-interactive install --allow-unsigned-rpm)
    if [ "$desktop_back" = 1 ]; then cmd+=(--oldpackage); fi
  elif command -v yum >/dev/null 2>&1; then cmd=(yum install -y); if [ "$desktop_back" = 1 ]; then cmd=(yum downgrade -y); fi
  else cmd=(rpm -U); if [ "$desktop_back" = 1 ]; then cmd+=(--oldpackage); fi; fi
  if [ "$(id -u)" != 0 ]; then
    if [ "$ask" = 1 ] && command -v sudo >/dev/null 2>&1; then
      as=sudo
    elif command -v sudo >/dev/null 2>&1 && sudo -n true </dev/null >/dev/null 2>&1; then as="sudo -n"
    else
      kept="$pill_home/downloads"
      # Never through a link there: put in place by its name.
      mkdir -p "$kept" && rm -f "$kept/.new.$$" "$kept/$(basename "$1")" && cp "$1" "$kept/.new.$$" && mv -f "$kept/.new.$$" "$kept/$(basename "$1")" \
        || die "could not keep $(basename "$1") in $kept"
      warn "installing $(basename "$1") needs root, and sudo would ask for a password. It is checked, and kept. Install it with:"
      printf '  sudo %s %q\n' "${cmd[*]}" "$kept/$(basename "$1")" >&2
      exit 1
    fi
  fi
  if [ "$ask" = 1 ]; then printf '\n  %s%s %q\n\n' "${as:+$as }" "${cmd[*]}" "$1" >/dev/tty; fi
  desktop_as_root "${cmd[@]}" "$1" && return 0
  # A machine that has never updated its package lists knows none of what
  # the .deb needs: updated once, then tried again.
  if [ "${#again[@]}" != 0 ] && desktop_as_root "${again[@]}" && desktop_as_root "${cmd[@]}" "$1"; then return 0; fi
  die "${cmd[*]} could not install $(basename "$1")"
}

# Runs a command of desktop_package's as root, by its $as: one or two plain
# words, or none. It may ask on the terminal only when this did.
desktop_as_root() {
  # shellcheck disable=SC2086
  if [ "$ask" = 1 ]; then $as "$@" </dev/tty; else $as "$@" </dev/null; fi
}

# The AppImage $1, beside the programs, with an entry in the desktop's menu.
desktop_appimage() {
  local entry="$desktop_apps/applications/dev.pill.app.desktop" icon="$desktop_apps/icons/dev.pill.app.png" new exec_at from=""
  new="$install_dir/.Pill.AppImage.new.$$"
  mkdir -p "$install_dir" "$(dirname "$entry")" "$(dirname "$icon")" || die "could not make $install_dir"
  cp "$1" "$new" || { rm -f "$new"; die "could not copy $(basename "$1") into $install_dir"; }
  chmod 755 "$new"
  mv -f "$new" "$desktop_at" || { rm -f "$new"; die "could not put Pill.AppImage in place in $install_dir"; }
  # Its icon, when it can be taken out of it; the entry does without one.
  mkdir -p "$tmp/icon"
  if (cd "$tmp/icon" && "$desktop_at" --appimage-extract 'usr/share/icons/*' </dev/null >/dev/null 2>&1); then
    from="$(find "$tmp/icon" -type f -name '*.png' -path '*128x128/*' 2>/dev/null | head -n 1)" || from=""
    [ -n "$from" ] || from="$(find "$tmp/icon" -type f -name '*.png' 2>/dev/null | head -n 1)" || from=""
  fi
  if [ -n "$from" ]; then cp "$from" "$icon" && chmod 644 "$icon" || from=""; fi
  # Exec= is quoted twice over: once as an argument, once as a string; a %
  # stands for itself doubled.
  exec_at="$(printf '%s\n' "$desktop_at" | sed -e 's/["`$\\]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')"
  new="$(dirname "$entry")/.dev.pill.app.desktop.new.$$"
  {
    printf '%s\n' "[Desktop Entry]" "Type=Application" "Name=Pill"
    printf 'Exec="%s"\n' "$exec_at"
    if [ -n "$from" ]; then printf 'Icon=%s\n' "$(printf '%s\n' "$icon" | sed 's/\\/\\\\/g')"; fi
    printf '%s\n' "Terminal=false" "Categories=Development;" "StartupWMClass=pill-desktop" "X-AppImage-Version=$version"
  } >"$new" || { rm -f "$new"; die "could not write $entry"; }
  chmod 644 "$new"
  mv -f "$new" "$entry" || { rm -f "$new"; die "could not put $entry in place"; }
  # The menu reads the folder itself where this is not here.
  update-desktop-database "$desktop_apps/applications" >/dev/null 2>&1 || true
}

# Opens the app installed; on Linux, apart from this terminal, so that it
# stays open when the terminal closes.
desktop_open() {
  if [ "$desktop_kind" = dmg ]; then open "$desktop_at" || warn "could not open $desktop_at"
  else (trap '' HUP; exec "$desktop_at" </dev/null >/dev/null 2>&1) & fi
}

desktop_install() {
  local answer=""
  case "$desktop_kind" in
    dmg) desktop_dmg "$1" ;;
    deb | rpm) desktop_package "$1" ;;
    AppImage) desktop_appimage "$1" ;;
  esac
  remember_manifest
  if [ "$ask" = 1 ]; then
    step Installed "$desktop_at"
    # Only where it has a desktop to open on, and never as root on Linux.
    if [ "$desktop_kind" = dmg ] || { [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] && [ "$(id -u)" != 0 ]; }; then
      printf '\n  Open Pill now? [Y/n] ' >/dev/tty
      IFS= read -r answer </dev/tty || answer=n
      case "$answer" in "" | [Yy]*) desktop_open ;; esac
    fi
  elif [ "$desktop_kind" = dmg ]; then
    echo "Pill $version installed in $desktop_at"
    printf 'Open it with: open %q\n' "$desktop_at"
  elif [ "$desktop_kind" = AppImage ]; then echo "Pill $version installed in $desktop_at: open Pill from your applications"
  else echo "Pill $version installed: open Pill from your applications"; fi
}

# A row of the menu: <number> <name> <what it is, or what is there already>
# <the default's number>. The default's is turned round, over its number and
# its name alone. An empty third is left out, for a narrow terminal.
choice() {
  local on="" out=""
  if [ "$1" = "$4" ]; then on="$back" out="$unback"; fi
  if [ -z "$3" ]; then printf '  %s %s  %-22s%s\n' "$on" "$1" "$2" "$out" >/dev/tty
  else printf '  %s %s  %-22s%s  %s%s%s\n' "$on" "$1" "$2" "$out" "$dim" "$3" "$off" >/dev/tty; fi
}

# Asked at a terminal, once the release is known to be good: what to install,
# into mode. The default is what is set up here already, which is then
# updated as its own option would; else the desktop app where there is a
# desktop, and the hub on a server or over SSH. The numbers never move.
choose() {
  local pick said best="" app hub_row="Always on, opened from your phone or browser" node_row="Lets your hub run agents on this machine" had="" wide="" default others hub_had=0 node_had_unit=0
  app="Pill in its own window on this computer"
  if [ "$os" = macos ]; then app="Pill in its own window on this Mac"; fi
  if [ -x "$install_dir/pill" ]; then had="$("$install_dir/pill" --version 2>/dev/null | sed -n 's/^pill \([^ ]*\).*/\1/p' | head -n 1)" || had=""; fi
  had="${had:+$dot v$had}"
  if desktop_pick; then
    desktop_find
    if [ -n "$desktop_now" ]; then app="Installed$dot v$desktop_now"; best=1; fi
  fi
  node_where
  if [ -f "$hub_unit" ]; then hub_had=1; hub_row="Installed$had"; best="${best:-2}"; fi
  if [ -f "$node_unit" ]; then node_had_unit=1; node_row="Installed$had"; best="${best:-3}"; fi
  if [ -z "$best" ]; then
    best=2
    if [ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ] && { [ "$os" = macos ] || [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; }; then best=1; fi
  fi
  waited
  # The capsule's own row has nothing beside it, and goes with it.
  echo >/dev/tty
  if [ -n "${capsule[0]}" ]; then printf '  %s\n' "${capsule[0]%  }" >/dev/tty; fi
  printf '  %s%spill.dev%s\n' "${capsule[1]}" "$bold" "$off" >/dev/tty
  printf '  %s%sv%s%s Signature verified%s\n\n' "${capsule[2]}" "$dim" "$version" "$dot" "$off" >/dev/tty
  # Its rows and columns; 0 where a terminal does not say.
  wide="$(stty size </dev/tty 2>/dev/null)" || wide=""
  wide="${wide##* }"
  if [[ "$wide" =~ ^[1-9][0-9]*$ ]] && [ "$wide" -lt 76 ]; then app="" hub_row="" node_row=""; fi
  choice 1 "Desktop app" "$app" "$best"
  choice 2 "Server" "$hub_row" "$best"
  choice 3 "Join an existing hub" "$node_row" "$best"
  case "$best" in
    1) default="Desktop app" others="2 or 3" ;;
    2) default="Server" others="1 or 3" ;;
    *) default="Join an existing hub" others="1 or 2" ;;
  esac
  echo >/dev/tty
  # Its ) as in interrupts.
  trap 'printf "\n  Nothing was installed.\n" >/dev/tty; exit 130
)' INT
  while :; do
    printf '  Press Enter for %s, or type %s: ' "$default" "$others" >/dev/tty
    if ! IFS= read -r said </dev/tty; then
      printf '\n  Nothing was installed.\n' >/dev/tty
      exit 130
    fi
    if join_line "$said"; then mode=node; node=1; break; fi
    # The other commands the app gives to paste after this script's line.
    case "$said" in "pill-hub move-in "* | "pill-hub run"*) mode=cli; break ;; esac
    pick="${said//[[:space:]]/}"
    case "${pick:-$best}" in
      1) mode=desktop; break ;;
      2) mode=headless; break ;;
      3) mode="join"; break ;;
    esac
    echo "  Type 1, 2 or 3" >/dev/tty
  done
  interrupts
  echo >/dev/tty
  if [ "$mode" = headless ] && [ "$hub_had" = 1 ]; then mode=hub; hub=1; hub_check; fi
  if [ "$mode" = join ] && [ "$node_had_unit" = 1 ]; then mode=node; node=1; fi
  if [ "$mode" = node ]; then node_check; fi
  if [ "$mode" = cli ]; then echo "  Installing the programs that command needs: paste it again once they are in place." >/dev/tty; fi
}

# Is $1 the command the app gives under Add machine, which its hub from
# before --cli-only gives after this script's own bare line, so that the
# menu gets it as an answer? Then the hub's address and token in it, into
# node_hub and node_token. Read as text and held to its one shape, never run.
join_line() {
  local re="^[[:space:]]*printf '%s' '(p[jm]_[A-Za-z0-9_-]+)' [|] pill-node join --join-stdin --hub ([^[:space:]]+)[[:space:]]*\$"
  [[ "$1" =~ $re ]] || return 1
  node_hub_ok "${BASH_REMATCH[2]}" || return 1
  [[ "$1" =~ $re ]] || return 1
  node_token="${BASH_REMATCH[1]}" node_hub="${BASH_REMATCH[2]}"
}

# Hands the terminal to the installed pill, `pill setup` or `pill join`, in
# this script's place. Comes back (1) when that release has no such command:
# one that does answers --help with exit 0.
hand_off() {
  "$install_dir/pill" "$1" --help </dev/null >/dev/null 2>&1 || return 1
  # exec runs no EXIT trap, and hands on what is ignored.
  cleanup
  trap - EXIT INT TERM HUP
  exec "$install_dir/pill" "$1" --from-installer </dev/tty
}

# Joining from here, for a release with no `pill join`: the hub's address and
# token asked for (or the app's whole join command), then as --node.
join_here() {
  local said
  printf '  Hub address (ws:// or wss://), or the join command: ' >/dev/tty
  IFS= read -r said </dev/tty || said=""
  if join_line "$said"; then echo >/dev/tty
  else
    node_hub="${said//[[:space:]]/}"
    printf '  Join token (not shown): ' >/dev/tty
    IFS= read -r -s node_token </dev/tty || node_token=""
    printf '\n\n' >/dev/tty
  fi
  [ -n "$node_hub" ] && [ -n "$node_token" ] || die "joining needs the hub's address and a join token (in Pill, add a machine to get both): the programs are installed, so run this again when you have them"
  node=1
  node_check
  node_provision
}

line=""
# The manifest's line for this system's artifact of kind $1, whose name ends
# in $2, into line: its own arch's, or on macOS the universal one. Fails when
# there is none.
artifact() {
  local a
  for a in "$arch" universal; do
    [ "$a" = "$arch" ] || [ "$os" = macos ] || continue
    line="$(grep -F "\"os\":\"$os\",\"arch\":\"$a\",\"kind\":\"$1\"" "$m" | grep -F "$2\"" | head -n 1)" || true
    [ -z "$line" ] || return 0
  done
  return 1
}

# Downloads line's artifact to $tmp/$name, held to the manifest's size and
# SHA-256 (and PILL_SHA256). $1 is what its name must look like.
get_artifact() {
  local want_sha want_size got_sha mb
  name="$(sed -n 's/.*"name":"\([^"]*\)".*/\1/p' <<<"$line")"
  want_sha="$(sed -n 's/.*"sha256":"\([0-9a-f]*\)".*/\1/p' <<<"$line")"
  want_size="$(sed -n 's/.*"size":\([0-9]*\).*/\1/p' <<<"$line")"
  [[ "$name" =~ $1 && ${#want_sha} -eq 64 && -n "$want_size" ]] || die "the manifest's entry for $os $arch is unreadable"
  mb=$(((want_size + 999999) / 1000000))
  if [ "$ask" = 1 ]; then wait_for "Downloading Pill $version$dot $mb MB"; fi
  fetch "$base/v$version/$name" "$tmp/$name" || { [ "$base" = https://releases.pill.dev ] && fetch "$github/v$version/$name" "$tmp/$name"; } \
    || die "could not download $name"
  [ "$(wc -c <"$tmp/$name" | tr -d ' ')" = "$want_size" ] || die "$name is not the size the manifest says: refusing to install"
  got_sha="$(sha256 "$tmp/$name")"
  [ "$got_sha" = "$want_sha" ] || die "$name does not match the manifest's SHA-256: refusing to install"
  [ -z "${PILL_SHA256:-}" ] || [ "$got_sha" = "$(tr 'A-F' 'a-f' <<<"$PILL_SHA256")" ] || die "$name does not match PILL_SHA256: refusing to install"
  if [ "$ask" = 1 ]; then
    waited
    step Downloaded "Pill $version$dot $mb MB"
    step Verified "Signature and checksum"
  fi
}

if [ "$ask" = 1 ]; then choose; fi

# The desktop app is all there is to it: none of the programs below.
if [ "$mode" = desktop ]; then
  desktop_pick || die "release $version has no desktop app for $os $arch"
  desktop_find
  desktop_check
  [ "$ask" = 1 ] || echo "Downloading Pill $version for $os $arch"
  get_artifact '^Pill-v[0-9A-Za-z.-]+-(linux|macos)-(x86_64|aarch64|universal)\.(dmg|deb|rpm|AppImage)$'
  desktop_install "$tmp/$name"
  exit 0
fi

if [ -x "$install_dir/pill" ]; then
  current="$("$install_dir/pill" --version 2>/dev/null | sed -n 's/^pill \([^ ]*\).*/\1/p' | head -n 1)" || current=""
  if [[ "$current" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] && older "$version" "$current" && [ "$allow_downgrade" != 1 ]; then
    die "$version is older than $current, installed; pass --allow-downgrade to go back"
  fi
fi

# 3. This system's tarball, checked against the manifest (and PILL_SHA256).
artifact cli .tar.gz || die "release $version has no build for $os $arch"
get_artifact '^pill-v[0-9A-Za-z.-]+-(linux|macos)-(x86_64|aarch64|universal)\.tar\.gz$'

# The programs, in $install_dir: the CLI, the hub, the node and their
# helpers; the Isolated VM's: pill-vm-krun with
# libkrun in lib/ beside it (where its rpath, @executable_path/lib or
# $ORIGIN/lib, finds it), pill-vm-darwin and pill-vm-net, with their
# licences and notices (0644). Each one the tarball has is copied beside its
# place and renamed over it, so a program is never half written; anything
# else in $install_dir or its lib/ is left as it is.
place_bins() { # <unpacked release> <install dir>
  local from="$1" to="$2" f mode new
  for f in pill pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph \
    lib/libkrun.1.dylib lib/libkrun.so.1 lib/LICENSE-libkrun lib/NOTICE-libkrun pill-vm-krun pill-vm-darwin pill-vm-net LICENSES-pill-vm-net.txt; do
    [ -f "$from/$f" ] || continue
    case "$f" in *LICENSE* | *NOTICE*) mode=644 ;; *) mode=755 ;; esac
    mkdir -p "$(dirname "$to/$f")" || die "could not make $(dirname "$to/$f")"
    new="$(dirname "$to/$f")/.$(basename "$f").new.$$"
    cp "$from/$f" "$new" || { rm -f "$new"; die "could not copy $f into $to"; }
    chmod "$mode" "$new"
    mv -f "$new" "$to/$f" || { rm -f "$new"; die "could not put $f in place in $to"; }
  done
}

# Everything in the tarball is under its one folder, and stays there once it
# is unpacked: no name with `..`, no link to a whole path or up (nothing is
# then written or read through one outside), and nothing but files, folders
# and links. What tar says of each entry (`-v`) starts with its kind, and
# names a link's target after ` -> ` (a hard link's after ` link to `).
safe_tarball() { # <tarball> <its folder's name>
  local name entry target
  name="$(basename "$1")"
  tar -tzf "$1" | while IFS= read -r entry; do
    case "$entry" in "$2" | "$2"/*) case "$entry" in *..*) die "$name holds an unsafe path" ;; esac ;; *) die "$name holds a path outside $2/" ;; esac
  done || return 1
  LC_ALL=C tar -tvzf "$1" | while IFS= read -r entry; do
    case "$entry" in
      -* | d*) ;;
      l*)
        target="${entry#* -> }"
        [ "$target" != "$entry" ] || die "$name holds a link that says no target"
        # Two arrows: which one names the target cannot be told.
        case "$target" in "" | /* | *..* | *\\* | *" -> "*) die "$name holds a link that leads out of it" ;; esac
        ;;
      h*)
        target="${entry#* link to }"
        case "$target" in *..* | *" link to "*) die "$name holds a link that leads out of it" ;; "$2"/*) ;; *) die "$name holds a link that leads out of it" ;; esac
        ;;
      *) die "$name holds something that is no file, folder or link" ;;
    esac
  done || return 1
}

# 4. Only now unpacked, checked, and moved into place.
top="${name%.tar.gz}"
safe_tarball "$tmp/$name" "$top" || exit 1
mkdir -p "$tmp/x"
tar -xzf "$tmp/$name" -C "$tmp/x"
src="$tmp/x/$top"
[ -f "$src/pill" ] || die "$name has no pill program"
[ "$("$src/pill" --version 2>/dev/null | head -n 1)" = "pill $version" ] || die "the downloaded pill does not say it is $version"
mkdir -p "$install_dir" "$pill_home"
share="$(dirname "$install_dir")/share/pill"
node_program_was=""
if [ "$node" = 1 ] && [ -x "$(node_program)" ]; then node_program_was="$(sha256 "$(node_program)")"; fi
place_bins "$src" "$install_dir"
# cua/ is Cua Driver (bundled from trycua/cua, MIT): Pill's own copy, in
# share/pill/cua/ where pill-node looks (../share/pill/cua/ from it), never
# in $install_dir, where a person's own cua-driver may be on PATH.
for dir in app harnesses plugins cua; do
  [ -d "$src/$dir" ] || continue
  mkdir -p "$share"
  rm -rf "$share/.$dir.new.$$" "$share/.$dir.old.$$"
  cp -R "$src/$dir" "$share/.$dir.new.$$"
  if [ "$dir" = cua ]; then
    # cua-cursor-theme: only a release with a cua-driver before 0.87.0 has it.
    for b in cua-driver cua-cursor-theme; do [ ! -f "$share/.cua.new.$$/$b" ] || chmod 755 "$share/.cua.new.$$/$b"; done
  fi
  [ ! -e "$share/$dir" ] || mv "$share/$dir" "$share/.$dir.old.$$"
  mv "$share/.$dir.new.$$" "$share/$dir"
  rm -rf "$share/.$dir.old.$$"
done
# pill-node stays in $install_dir as well, for the CLI and a launchd job that
# still names it (pill-deploy macos-node --app moves a job into the app).
if [ "$os" = macos ] && [ -d "$src/PillNode.app" ]; then
  place_app "$src/PillNode.app" "$share"
fi
[ "$("$install_dir/pill" --version 2>/dev/null | head -n 1)" = "pill $version" ] || die "the installed pill does not say it is $version"
remember_manifest
case "$mode" in headless | join) ;; *) echo "pill $version installed in $install_dir" ;; esac
case ":$PATH:" in *":$install_dir:"*) ;; *) echo "Add $install_dir to your PATH to run pill." ;; esac
# Asked for at the terminal: the installed pill takes it from here, or this
# script does when that release has no setup of its own.
if [ "$mode" = headless ] && ! hand_off setup; then
  hub=1
  hub_check
fi
if [ "$mode" = join ] && ! hand_off join; then join_here; fi
if [ "$node" = 1 ] && [ "$mode" = node ]; then node_provision; fi
if [ "$hub" = 1 ]; then hub_provision; fi
}

main "$@"
