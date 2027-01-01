#!/usr/bin/env bash
# The mobile checks on a fresh Linux build sandbox (boat.dev's Ubuntu image: Node, Docker and a JDK 11, nothing else):
# fetches what is missing into ~/.cache/pill-mobile (the Android command-line tools, and a JDK 21 unless apt has one;
# Swift runs in the official `swift:6.1` image), then runs the parts asked for, in order. Run from the repository root:
#
#   bash pill/mobile/scripts/boat-mobile-check.sh            every part
#   bash pill/mobile/scripts/boat-mobile-check.sh web swift  only these (tools, web, swift, android, contract)
#
#   tools     only what `android` fetches: the JDK (~/.cache/pill-mobile/jdk21) and the Android SDK (beside it, android-sdk)
#   web       pill/client/app: npm ci, npm run build, the platform tests (links, the widget snapshot, and the web client in an
#             app older than it)
#   swift     pill/mobile/ios/PillCore: swift test (Swift 6.1, Linux)
#   android   pill/mobile: npm ci, sync:android (needs the web build: `web` first), then both flavors, play and foss: Gradle's JVM
#             tests on the release build, assembleDebug, assembleRelease (R8-minified, unsigned), each release dex checked
#             for what is only reached by reflection (scripts/check-release-dex.sh: WorkDatabase_Impl, Startup, Glance's
#             SessionWorker, the widgets), foss for Google's code (scripts/check-foss-apk.sh), and play for the notices inside
#             Google's libraries, the same in both its builds (scripts/check-play-notices.sh)
#   contract  the brand icon gate (pill/scripts/check-brand-icons.mjs: the widget and share assets current, and the rest),
#             the native bridge as both apps and the web client have it (pill/scripts/check-mobile-ota-compat.mjs), what of a
#             change needs a new app (pill/scripts/tests/classify-mobile-release.test.mjs), and pill/mobile: the
#             native-i18n, store-hardening, sandboxed-frames, widgets-contract, ota-contract and ota-compat-guard tests
#
# Each part prints `== <part>: ok` or stops the run with its failure.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
PILL="$ROOT/pill"
CACHE="${PILL_MOBILE_CACHE:-$HOME/.cache/pill-mobile}"
mkdir -p "$CACHE"
parts=("$@")
[[ ${#parts[@]} -gt 0 ]] || parts=(web swift android contract)
want() { local p; for p in "${parts[@]}"; do [[ "$p" == "$1" ]] && return 0; done; return 1; }
step() { echo; echo "== $*"; }

web_built=0
build_web() {
  [[ $web_built == 1 ]] && return
  step "web: npm ci (client/sync, client/app), npm run build"
  (cd "$PILL/client/sync" && npm ci --no-audit --no-fund --loglevel=error)
  (cd "$PILL/client/app" && npm ci --no-audit --no-fund --loglevel=error && npm run build)
  web_built=1
}

if want web; then
  build_web
  step "web: platform tests"
  (cd "$PILL/client/app" && node --test --test-reporter=spec src/platform/platform.test.mjs src/platform/otaCompat.test.mjs test/widget-snapshot.test.mjs)
  echo "== web: ok"
fi

if want swift; then
  step "swift: PillCore swift test (swift:6.1)"
  docker_cmd=(docker)
  docker info >/dev/null 2>&1 || docker_cmd=(sudo docker)
  "${docker_cmd[@]}" run --rm -v "$PILL:/pill" -w /pill/mobile/ios/PillCore swift:6.1 \
    bash -lc 'swift test 2>&1 | tail -n 120; exit ${PIPESTATUS[0]}'
  echo "== swift: ok"
fi

if want tools || want android; then
  step "android: JDK 21 and the Android SDK"
  # The distribution's own JDK 21 where it has one, else one exact build of Amazon's Corretto 21, checked by SHA-256. Not
  # Adoptium's download API: it answers the build sandboxes with 403.
  JDK="$CACHE/jdk21"
  if [[ ! -x "$JDK/bin/javac" ]]; then
    system="/usr/lib/jvm/java-21-openjdk-$(dpkg --print-architecture 2>/dev/null || echo amd64)"
    if [[ ! -x "$system/bin/javac" ]]; then
      root=(); [[ $(id -u) == 0 ]] || root=(sudo -n)
      if ! { "${root[@]}" apt-get update -qq && "${root[@]}" apt-get install -y -qq openjdk-21-jdk-headless; } >"$CACHE/apt.log" 2>&1; then
        echo "boat-mobile-check: apt-get could not install openjdk-21-jdk-headless, so Corretto 21 is used. It said:" >&2
        tail -n 5 "$CACHE/apt.log" >&2
      fi
    fi
    if [[ -x "$system/bin/javac" ]]; then
      rm -rf "$JDK" && ln -s "$system" "$JDK"
    else
      corretto=21.0.13.1.2
      case "$(uname -m)" in
        x86_64) arch=x64 sha=2aaa2a9a43143b20ff0b28c8d0da27407b97dc40b160d9a2f60a26965815e948 ;;
        aarch64 | arm64) arch=aarch64 sha=55751c47c7e3be3b33af43ccdcf3a6f4814d308390b7400477594d421bd16a53 ;;
        *) echo "boat-mobile-check: no JDK 21 to fetch for $(uname -m): install one with apt" >&2; exit 1 ;;
      esac
      curl -fsSL -o "$CACHE/jdk21.tar.gz" "https://corretto.aws/downloads/resources/$corretto/amazon-corretto-$corretto-linux-$arch.tar.gz"
      echo "$sha  $CACHE/jdk21.tar.gz" | sha256sum -c - >/dev/null || { echo "boat-mobile-check: Corretto $corretto for $arch is not the file expected (SHA-256)" >&2; exit 1; }
      rm -rf "$JDK" && mkdir -p "$JDK" && tar -xzf "$CACHE/jdk21.tar.gz" -C "$JDK" --strip-components=1
      rm "$CACHE/jdk21.tar.gz"
    fi
  fi
  export JAVA_HOME="$JDK" PATH="$JDK/bin:$PATH"
  SDK="$CACHE/android-sdk"
  if [[ ! -x "$SDK/cmdline-tools/latest/bin/sdkmanager" ]]; then
    mkdir -p "$SDK/cmdline-tools"
    curl -fsSL -o "$CACHE/clt.zip" "https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip"
    rm -rf "$SDK/cmdline-tools/latest" "$CACHE/clt" && unzip -q "$CACHE/clt.zip" -d "$CACHE/clt" && mv "$CACHE/clt/cmdline-tools" "$SDK/cmdline-tools/latest"
  fi
  export ANDROID_HOME="$SDK" ANDROID_SDK_ROOT="$SDK"
  yes | "$SDK/cmdline-tools/latest/bin/sdkmanager" --licenses >/dev/null 2>&1 || true
  "$SDK/cmdline-tools/latest/bin/sdkmanager" "platform-tools" >/dev/null
  echo "sdk.dir=$SDK" > "$PILL/mobile/android/local.properties"
fi

if want android; then
  build_web
  step "android: npm ci, sync:android"
  (cd "$PILL/mobile" && npm ci --no-audit --no-fund --loglevel=error && npm run sync:android)
  step "android: gradle unit tests, assembleDebug assembleRelease (play and foss)"
  # A run for each: with a google-services.json, one that builds both is refused (android/build.gradle.kts).
  for flavor in Play Foss; do
    (cd "$PILL/mobile/android" && ./gradlew --no-daemon --console=plain -Dorg.gradle.jvmargs=-Xmx6g "test${flavor}ReleaseUnitTest" "assemble${flavor}Debug" "assemble${flavor}Release")
  done
  apks="$PILL/mobile/android/app/build/outputs/apk"
  for flavor in Play Foss; do
    # The JVM tests' own counts, from the JUnit reports.
    python3 - "$PILL/mobile/android/app/build/test-results/test${flavor}ReleaseUnitTest" "$flavor" <<'PY'
import glob, sys, xml.etree.ElementTree as ET
t = f = e = s = 0
for p in glob.glob(sys.argv[1] + "/*.xml"):
    r = ET.parse(p).getroot()
    t += int(r.get("tests", 0)); f += int(r.get("failures", 0)); e += int(r.get("errors", 0)); s += int(r.get("skipped", 0))
print(f"android unit tests ({sys.argv[2]}): {t} run, {f} failed, {e} errors, {s} skipped")
PY
  done
  ls -l "$apks"/*/debug/ "$apks"/*/release/
  step "android: release dex keeps what is reached by reflection; foss has nothing of Google's"
  bash "$PILL/mobile/scripts/check-release-dex.sh" "$apks/play/release/app-play-release-unsigned.apk"
  bash "$PILL/mobile/scripts/check-release-dex.sh" "$apks/foss/release/app-foss-release-unsigned.apk"
  bash "$PILL/mobile/scripts/check-foss-apk.sh" "$apks/foss/release/app-foss-release-unsigned.apk"
  # Not minified: here the updater's classes would still have their names.
  bash "$PILL/mobile/scripts/check-foss-apk.sh" "$apks/foss/debug/app-foss-debug.apk"
  bash "$PILL/mobile/scripts/check-ota-channel.sh" "$apks/play/release/app-play-release-unsigned.apk" stable
  bash "$PILL/mobile/scripts/check-play-notices.sh" "$apks/play/debug/app-play-debug.apk" "$apks/play/release/app-play-release-unsigned.apk"
  echo "== android: ok"
fi

if want contract; then
  step "contract: brand icons, the native bridge, native-i18n, store-hardening, sandboxed-frames, widgets-contract, ota-contract, ota-compat-guard"
  node "$PILL/scripts/check-brand-icons.mjs"
  node "$PILL/scripts/check-mobile-ota-compat.mjs"
  node --test --test-reporter=spec "$PILL/scripts/tests/classify-mobile-release.test.mjs"
  # The tests read Capacitor's own sources, which `android` installs too.
  [[ -d "$PILL/mobile/node_modules/@capacitor/ios" ]] || (cd "$PILL/mobile" && npm ci --no-audit --no-fund --loglevel=error)
  (cd "$PILL/mobile" && node --test --test-reporter=spec scripts/native-i18n.test.mjs scripts/store-hardening.test.mjs scripts/sandboxed-frames.test.mjs scripts/widgets-contract.test.mjs scripts/ota-contract.test.mjs scripts/ota-compat-guard.test.mjs)
  echo "== contract: ok"
fi
