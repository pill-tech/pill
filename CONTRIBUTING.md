# Contributing to pill.dev

Thanks for helping. Bug reports, fixes, docs and new channel or sandbox plugins are all welcome.

For anything bigger than a fix, open an issue first and say what you want to change and why, so
nobody builds the same thing twice. Security problems go to security@pill.dev, not an issue (see
[`SECURITY.md`](SECURITY.md)). For setup or plugin questions before opening an issue, ask in the
[Pill Discord](https://pill.dev/discord).

Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## The layout

- `pill/`: pill.dev itself. The hub, record, gateway, sync and plugin crates are one Cargo
  workspace (`pill/Cargo.toml`); the node is a workspace of its own (`pill/crates/node`) because it
  links the engine. The web client is `pill/client/app`, its sync engine `pill/client/sync`, and the
  end-to-end lanes `pill/e2e`.
- `crates/`: the engine crates, derived from [Zeron](https://github.com/zeronsh/zeron) (see
  [`NOTICE`](NOTICE)). Prefer a change in `pill/`. When a change to `crates/` can't be avoided, say
  in the pull request which upstream files it changes and why: the maintainers keep the list of
  upstream patches.
- `pill/docs/`: the architecture, the plugin guides and how to verify a release. Read
  `pill/docs/architecture.md` before a change that crosses crates.

## Set up

You need rustup (`rust-toolchain.toml` pins the Rust release CI builds with) and Node.js 22.4 or newer. The browser tests
also need a headless Chrome, Chromium or `chrome-headless-shell`; point `CHROME` at it.

```bash
git clone https://github.com/pill-tech/pill.git
cd pill
```

## Build and test

Run these from the repository root. The suites are large; run them on a machine with room to spare.
Cargo runs for pill.dev's crates go from `pill/` (or below it, for the node), as in CI, so
`pill/.cargo/config.toml` applies: the bundled SQLite's flags and the fast link. With
`--manifest-path` from the repository root, cargo never reads that file.

```bash
# Hub, record, gateway, sync, plugins (build the node and gateway first: the hub tests start them)
(cd pill/crates/node && cargo build --locked)
(cd pill && cargo build --locked -p pill-gateway)
(cd pill && PILL_NODE_BIN="$PWD/crates/node/target/debug/pill-node" \
  cargo test --locked --workspace -- --include-ignored)

# The node
(cd pill/crates/node && cargo test --locked)

# The engine crates
cargo test --locked --workspace

# The client's sync engine
(cd pill/client/sync && npm ci && npm test)

# The web client, then its layout lint
(cd pill/client/app && npm ci && CHROME=/path/to/chrome npm test)
CHROME=/path/to/chrome node pill/client/app/test/layout-lint.mjs --build

# The end-to-end lanes' own tests
(cd pill/e2e && npm test)
```

The hub tests that need a node are skipped when `PILL_NODE_BIN` is unset, so a run without it can
pass while it checks less. Set it. CI runs them with `pill/scripts/ci/real-node-tests.sh`, which
builds the node itself; mark a new one `#[ignore = "needs the node's program: set PILL_NODE_BIN"]` and
that script finds it.

## Your branch

1. Fork the repository on GitHub and clone your fork.
2. Branch from an up-to-date `main`: `git switch -c fix/short-description`.
3. Make the change with its tests, and run the suites for what you touched (above).
4. Rebase on `main` before you open the pull request, and keep the history readable: one commit
   per logical step.
5. Open the pull request against `main` and fill in the template. CI runs the same suites; a
   maintainer reviews it once CI is green.

## Pull requests

- Keep each one to one change, small enough to review in one sitting. Split refactors from
  behaviour changes.
- Add or update the tests that prove the change, and say in the description which suites you ran.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org/):
  `type(scope): subject`, such as `fix(hub): keep held replies in order`. Types: `feat`, `fix`,
  `docs`, `refactor`, `test`, `chore`, `build`, `ci`, `perf`, `style`.
- `cargo fmt` and `cargo clippy` should be clean for the crates you touched, and
  `npm run typecheck` for the client.
- No telemetry and no undocumented network calls. Every outbound call, including the default update
  checks and runtime downloads, is listed in [`SECURITY.md`](SECURITY.md). A new one must be opt-in,
  and added there.
- Never commit secrets, keys, tokens or real personal data. Tests and fixtures use made-up names,
  `example.com` addresses and `555-01xx` phone numbers.
- New dependencies need a reason. Pin exact versions and commit the lock file.

By contributing you agree that your contribution is licensed under the [MIT License](LICENSE).
