# Audit: Lighthouse (`dev.pill.lighthouse`)

Audited 2026-12-18. The install and a full audit of a live page were run in a clean cloud sandbox.

| | |
|---|---|
| Program | Lighthouse, Google Chrome's page auditing tool |
| Upstream | https://github.com/GoogleChrome/lighthouse (not archived, pushed 2026-12-18) |
| License | `Apache-2.0` (the repository's `LICENSE` and the npm registry) |
| Pinned | `lighthouse` `13.9.0` from npm, the newest release. npm integrity `sha512-bMa67zk4q9L+ScKTtCtsIS4WyCkXgmN301fmzcnxajqSAQGhTXs6qvv3fEu2gfcHGqJxk6+NJsPdDxAJrYfiEA==`, published from GitHub Actions through npm trusted publishing |
| Install | `npm install --ignore-scripts --save-exact lighthouse@13.9.0` (73 packages). Its Chrome driver is `puppeteer-core`, which downloads no browser |
| Mode | `cli`, provenance `open_source_cli` |
| Levels | `read_only` only: it reads pages and writes reports, and changes nothing anywhere |

## Live run

Installed exactly as above, then run against `https://example.com/` with Google Chrome `151.0.7922.108`:

- `lighthouse --version`: `13.9.0`.
- One audit, with `--output=json` and the flags `runtime.args` pins: exit 0, `lighthouseVersion` `13.9.0`, no `runtimeError`, category scores performance `0.95`, accessibility `0.96`, best practices `1`, SEO `0.8`, agentic browsing `1`.
- Every spelling of a blocked option was run through the shipped parser (`cli/cli-flags.js` `getFlags`) after the pinned args. `--config-path-=x`, `--config--path=x`, `--config-_path=x`, `---config-path=x` and `--CONFIG-PATH=x` set `configPath`; `--chrome-flags-=`, `--chrome_flags-=` and `--no-chrome-flags` add to `chromeFlags`; `--plugins-=`, `--port-=`, `--hostname-=`, `--enable-error-reporting-=true`, `--enable_error-reporting=true`, `--view-`, `--chrome-ignore-default-flags-` and `--cli-flags-path-=` set their options. So do the same names behind one `_` after the dashes (`--_config-path=x`, `--_chrome-flags=`, `--_plugins-=`, `--_port-=`, `--_hostname-=`, `--_enable-error-reporting=true`, `--_view-`, `--no-_chrome-flags`). Each holds a refused substring. Single-dash spellings (`-config-path=`, `-port=`, `-chrome-flags=`, `-enable-error-reporting`), `--noEnableErrorReporting`, `--NO-chrome-flags`, `--no_chrome-flags` and `--no-enable-error-reporting=false` change none of them. `cli-flags.js` declares no `.env()`, `pkgConf` or `.strict()`.
- No connection to the error-reporting service during the run (the open sockets were watched once a second), and no saved consent file (`~/.config/configstore/lighthouse.json`) afterwards.

## Error reporting forced off

Lighthouse's only outbound reporting is opt-in error reporting to Sentry. `core/lib/sentry.js` starts it only when `enableErrorReporting` is true. When the flag is left unset on an interactive terminal, `cli/bin.js` asks once and saves the answer. Three things keep it off:

1. `runtime.args` pins `--no-enable-error-reporting` on every run.
2. A caller can't turn it back on in any spelling: `runtime.blocked_arg_substrings` refuses every word holding `--enable` or `--no-enable` (see [the guard](#the-guard)).
3. `env_overrides` sets `CI`, which makes the consent prompt answer no without asking (`cli/sentry-prompt.js`).

## Headless, and flags that would run code or reach another browser

`runtime.args` pins `--chrome-flags=--headless=new`, so audits never open a window on the member's screen. A caller may not set any of these:

| Option | Why |
|---|---|
| `--config-path`, `--plugins` | Load a JavaScript config or plugin modules (`cli/bin.js` imports any non-JSON config): code of the caller's choosing |
| `--cli-flags-path` | Reads flags from a file, past every rule on the command line (a yargs `config` option) |
| `--chrome-flags`, `--chrome-ignore-default-flags` | Would replace the pinned headless flag, or hand Chrome a real profile folder or a remote debugging address |
| `--port`, `--hostname` | Connect to a Chrome already running with remote debugging, such as the member's own signed-in browser |
| `--view` | Opens the report in the desktop's browser |
| `--enable-error-reporting` | Would undo the pinned `--no-enable-error-reporting` |

### The guard

Lighthouse parses with yargs-parser and doesn't run it in strict mode. yargs-parser camel-cases any hyphenated key a caller writes and sets whichever declared option that matches. So `--config-path-=x`, `--config--path=x`, `--config-_path=x`, `---config-path=x` and `--CONFIG-PATH=x` all set `configPath`, and the spellings never run out. A list of flag names can't hold it. Three rules do, on the caller's words only (never on the pinned `runtime.args`):

1. **`runtime.blocked_arg_substrings`**: `--config`, `--plugins`, `--chrome`, `--no-chrome`, `--port`, `--hostname`, `--view`, `--enable`, `--no-enable`, `--cli`, `--_` and `--no-_`, matched in any ASCII case anywhere in a word. Every spelling yargs-parser reads as one of the options above keeps that text after its leading dashes, or after one `_` right after them (yargs-parser 22 drops a leading `_` without capitalizing what follows, so `--_config-path=x` sets `configPath`), which `--_` and `--no-_` refuse. The negated `--no-chrome-flags` is refused too: the shipped parser appends `false` to Chrome's flags beside the pinned `--headless=new`, and nothing a caller says should reach that list. No option an audit needs holds any of them (`--output`, `--output-path`, `--only-categories`, `--preset`, `--form-factor`, `--throttling-method`, `--extra-headers` and the URL all pass).
2. **`blocked_flags`**: the options by their exact names and camel-case forms, the same refusal under a clearer message.
3. **`block_dotted_flags`**: yargs reads dotted names (`--plugins.0=x`) as nested options. The documented dotted settings (`--screenEmulation.disabled`, `--throttling.*`) are covered by `--preset` and `--throttling-method`.

None of these options has a one-letter alias (Lighthouse's only aliases are `-G` for `--gather-mode` and `-A` for `--audit-mode`, which read and write saved page data, not code). Each spelling above was run through the shipped parser, and the reached options are recorded under [Live run](#live-run).

## Where it runs

`execution_locality` is `any_node`, and it always runs on the machine it is installed on, like Playwright: Lighthouse starts Chrome and loads whatever page it is asked to audit. Like every connected integration, threads on other machines and in sandboxes may call it by default once their project has an access grant; the owner can turn that off with the "Other machines and sandboxes" switch in Settings. Google Chrome or Chromium must be installed there (`setup_note`). `permissions.network` is not given: the hosts it reaches are the pages audited, nothing of its own.

## Checks

- No telemetry beyond the opt-in error reporting above, no update check, no triggers, no listener, no webhooks.
- `install.no_auto_update` is true; a new version is a reviewed change to the pin.

## Re-audit

On a new release: re-read `cli/cli-flags.js` for options that load code, read flags from a file or reach a browser over the network, and `cli/bin.js`, `cli/sentry-prompt.js` and `core/lib/sentry.js` for how error reporting is decided; re-run one audit with the pinned flags.

## Temporary files (2026-12-26)

Chrome's profile goes in `TMPDIR`, and its `SingletonSocket` with it: under the profile's own folder that path was past the 107 bytes a Unix socket's holds on Linux, and Lighthouse waited for ever (`waiting for dynamic debugging port`). `TMPDIR` is now a short private folder of the profile's (`/var/tmp/pill-<uid>/<hash>/t`, `0700`).

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). In a signed-in desktop session, an audit of `https://example.com` with this manifest's arguments ended in about 10 seconds and left no Chrome running. Held in an AppContainer, the audit failed after about half a minute, still waiting for Chrome (`waiting for dynamic debugging port`): a call from another machine does not work there yet. Over SSH with nobody signed in, the report was written, but Windows refused the `taskkill` Lighthouse closes Chrome with, and the run did not end.
