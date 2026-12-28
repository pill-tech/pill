#!/usr/bin/env bash
# deploy-app-pages.py on the two sites a stable release publishes
# (app.pill.link, secrets.pill.link), its question to the live ones, and the
# workflow that runs it, .github/workflows/deploy-app-pages.yml, with its
# newest-release gate (pill/scripts/ci/app-pages-newest.sh). Offline: small
# stand-in builds under the repository's own _headers, a site served here, and
# a stand-in `gh`. The real builds are checked by client/app's
# static-host.test.mjs and secret-bundle.test.mjs. Needs python3 and jq.
#
#   bash pill/scripts/tests/deploy-app-pages.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
exec python3 -I "$here/deploy-app-pages-cases.py" -v
