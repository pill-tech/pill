# pill.link, vendored

The Rust crates of [pill.link](https://pill.link), the zero-knowledge relay
that lets screens reach a self-hosted Pill hub with no open port and no
tailnet, copied from
[`pill-tech/pill-link`](https://github.com/pill-tech/pill-link) at commit
`77ad9c1`, its `main` after the Cloudflare relay landed. From `81f7b3e` on,
the hub dials `/v1/hub/connect/{hub_id}` and its heartbeat is an RFC 6455
ping, which the Cloudflare relay (`pill-link/cf/`, not copied here) needs
and the Rust relay also accepts. The Rust relay still takes the legacy
`/v1/hub/connect` from hubs built before then.

| Crate | What the hub uses it for |
| --- | --- |
| `crates/protocol` | `hub_id`, `hub_key`, close codes |
| `crates/crypto` | the hub's Ed25519 identity, the end-to-end handshake |
| `crates/client` | the hub's connection to the relay (`HubConnection`), its card and download requests (`next_any`, `CardRequest`), and its end of a device's stream straight to it on `/e2e` (`accept_direct`) |
| `crates/server` | the relay itself, run in-process by the hub's end-to-end tests only |

`web/test/vectors.json` (version 1) and `web/test/vectors-v2.json` (version 2)
are the byte-for-byte test vector files the crypto crate and the TypeScript
client (`pill/client/sync/src/pill_link/`) both check against.
`docs/protocol.md` is the wire protocol, which the crates' own comments point
to.

## Since then: faster transfers (pill-link `0962896`)

`crates/crypto`, `crates/client` and `docs/protocol.md` are pill-link's
`main` at
[`0962896`](https://github.com/pill-tech/pill-link/commit/0962896869afedf7061fb4ded4b670071105ddbd).
`crates/crypto` and `docs/protocol.md` are identical to it. `crates/client`
is too, but for this copy's own changes (see "What changed in the copy"
below). Upstream's changes since the earlier copy:

- `crates/crypto`: protocol version 2 (`PLK2`): AES-256-GCM, a fragment of
  16 KiB to 512 KiB (`MAX_FRAGMENT_V2`) the hub agrees and signs, version 1
  kept as the fallback (`docs/protocol.md`, "Version 2"). Older version 2
  devices and hubs offer at most 256 KiB, and the hub caps a device's
  stream straight to it (`/e2e`) at 256 KiB (`DIRECT_MAX_FRAGMENT` in this
  copy's `direct.rs`).
- `crates/client`: the fragment a stream through a relay agrees fits both
  ways' windows (`relay_fragment`), and a hub grants the relay credit once it
  owes a quarter of the window, never per frame (`grant_at`).

That copy still predated pill-link's push relay; the next one carries it
(below).

## Since then: cards (pill-link `bcbf683`)

`crates/protocol`, `crates/crypto`, `crates/client`, `crates/server` and
`docs/protocol.md` are pill-link's `main` at
[`bcbf683`](https://github.com/pill-tech/pill-link/commit/bcbf68393e16801c8705315e7873ff5b1b133acf).
All four crates are identical to it but for `crates/client`'s own changes
(see "What changed in the copy" below) and each `Cargo.toml` (adapted as
before). Upstream's changes since the earlier copy:

- Cards (`docs/protocol.md`, "Cards"): plain HTTP for
  `/c/{hub_id}/{token}[/subpath]`, passed by the relay to a hub that dialed
  with `?cards=1` (`HubOptions::cards`) as a `CardOpen` frame and answered
  with a `CardHead` and data frames. `crates/protocol/src/card.rs` holds
  the shared rules (paths, header allowlists, `Set-Cookie` rewriting, the
  `x-pill-card-auth` and `x-pill-card-private` headers),
  `crates/client/src/card.rs` the hub's end (`CardRequest`, `CardReply`),
  `crates/server/src/card.rs` and `limit.rs` the relay's (its per-hub
  bounds, timeouts and the unlock brute-force guard). The hub answers them
  in `crates/hub/src/relay.rs` (`serve_card`).
- `HubOptions::user_agent`, and the relay's metrics reading it.
- The push relay, which the copy left out before, is carried now: its
  `push.rs` in `crates/protocol`, `crates/client` and `crates/server`, and
  the relay's `service.rs` that builds on it, as upstream's server needs
  them. The hub sends its pushes on its own (`notifications.rs`) and uses
  none of it. `crates/client`'s `tls` feature now also pulls in
  `tokio-rustls` and `webpki-roots` 1 (for HTTPS pushes), both already in
  Pill's lock; `docs/push-protocol.md` is still not copied.
- `crates/crypto`: formatting only.

## Since then: the card's own URL in `connect-src` (pill-link `34846c5`)

`crates/protocol/src/card.rs`, `crates/server/src/card.rs`,
`crates/server/tests/cards.rs` and `docs/protocol.md` are pill-link's
`main` at
[`34846c5`](https://github.com/pill-tech/pill-link/commit/34846c5f8afa84b73e6dfe84494145c1c0e7a3d5),
but for `crates/server/src/card.rs`'s one line (below). The rest of the
four crates is the same at `34846c5` as at `bcbf683`, but for this copy's
own changes and each `Cargo.toml`. Upstream's changes:

- The card CSP names where a card's scripts may `fetch`: `connect-src
  <origin>/c/<hub_id>/<token>/ data: blob:` (`CardScope`), the origin the
  relay serves the card at and the card's own path. A sandboxed card runs in
  an opaque origin, which WebKit never matches against `'self'` for
  `fetch`, so without it `window.pillCard.action(…)` was refused in Safari.
  The relay's own pages carry `connect-src 'none'`, and an answer whose
  CSP could not be a header value falls back to one that lets nothing run
  (`FALLBACK_CSP`) rather than going out with none (`docs/protocol.md`,
  "Cards").
- Not copied: `crates/client/examples/card_page_hub.rs` and upstream's
  `scripts/card-csp-browser.sh`, its browser check with a stand-in hub.
  Pill's own runs the hub's real cards: `scripts/cards-browser-check.sh`.

## Since then: streaming download links (pill-link `7bc0476`)

`crates/protocol`, `crates/crypto`, `crates/client`, `crates/server` and
`docs/protocol.md` are pill-link's `main` at
[`7bc0476`](https://github.com/pill-tech/pill-link/commit/7bc047636c0a4ba5a503fa16460e853d81c0d424),
but for this copy's own changes (see "What changed in the copy" below:
`crates/client`'s, and `crates/server/src/card.rs`'s one line) and each
`Cargo.toml` (adapted as before; upstream changed none). Upstream's
changes since the earlier copy:

- Downloads (`docs/protocol.md`, "Downloads"): plain `GET`/`HEAD` for
  `/d/{hub_id}/{token}[/{filename}]`, passed by the relay to a hub that
  dialed with `?downloads=1` (`HubOptions::downloads`, apart from or with
  `?cards=1`) as a card stream whose head's `path` is `/d` or
  `/d/<filename>` (`CardRequestHead::is_download`, `download_filename`),
  with a larger window (`DOWNLOAD_WINDOW`, 1 MiB at most) and its own
  limits: a body of at most 2 GiB (`MAX_DOWNLOAD_RESPONSE`), 30 minutes in
  all. The relay forces a non-active `Content-Type`, an `attachment`
  disposition, `nosniff`, `no-store` and a sandbox CSP on every answer.
  `crates/protocol/src/download.rs` holds the shared rules,
  `crates/server/src/download.rs` the relay's end (its `CardSlot` now
  `pub(crate)`, shared with cards), `crates/server/tests/downloads.rs` its
  tests. The hub answers them in `crates/hub/src/file_downloads.rs`
  (`files.download_link`), routed in `crates/hub/src/relay.rs`.
- `crates/client/src/hub.rs`: `HubOptions::downloads` and the connect
  query (`connect_query`); a download comes through the card queue
  (`accept_card`, and this copy's `next_any`), so the copy's `next_any`
  takes it whenever cards or downloads are on.
- Not copied, as before: upstream's Cloudflare relay (`cf/`), whose
  `download.ts` follows the same rules.

## Since then: cards off by default, pushes held tighter (pill-link `c04d06e`)

`crates/protocol`, `crates/crypto`, `crates/client`, `crates/server` and
`docs/protocol.md` are pill-link's `main` at
[`c04d06e`](https://github.com/pill-tech/pill-link/commit/c04d06e4ffa2cbe90fe90150ff5faa443805a735),
but for `crates/client`'s own changes (see "What changed in the copy"
below) and each `Cargo.toml` (adapted as before; upstream changed none).
Upstream changed nothing in `crates/crypto`, nor in `crates/client` but its
example, not copied. Its changes since the earlier copy:

- Cards are off (`/c/…` is a 404) until the relay is told where to serve
  them: `Config::cards_origin` (`PILL_LINK_CARDS_ORIGIN`), or
  `Config::cards_allow_relay_origin` (`PILL_LINK_CARDS_ALLOW_RELAY_ORIGIN=1`)
  for its own origin. The hub gives a card's link only once it is told the
  same (`crates/hub/src/cards/mod.rs`, "Where links go").
- A card redirects only within itself (`rewrite_location`), its forms go
  only to its own URL (`form-action`), and its `link` header is dropped.
- Pushes from hubs not connected to the relay share one small allowance an
  address (`Config::rate_push_unconnected`). The hub tries a push refused
  429 or 503 again (`crates/hub/src/notifications.rs`).
- Downloads can have an origin of their own (`Config::downloads_origin`,
  `PILL_LINK_DOWNLOADS_ORIGIN`), the relay's own then answering 404, or a
  307 there (`PILL_LINK_DOWNLOADS_REDIRECT_RELAY_ORIGIN=1`).
- `CardSlot::take` allows the deprecated `fetch_update` upstream too, so
  `crates/server` has no change of this copy's own any more.

## Since then: AES-GCM keys wiped, version 2 vectors (pill-link `b056b90`)

`crates/crypto` and `web/test/vectors-v2.json` are pill-link's `main` at
[`b056b90`](https://github.com/pill-tech/pill-link/commit/b056b9006fe4676984702ff945827b27f618fe7a),
but for `crates/crypto`'s `Cargo.toml` (adapted as before) and its stack
wipe, which upstream has since taken (below). The rest is still at
`c04d06e`, but for the parts of these changes named here. Upstream's
changes since the earlier copy:

- `crates/crypto` uses `aes-gcm` 0.11.1 with its `zeroize` feature
  ([`c709105`](https://github.com/pill-tech/pill-link/commit/c709105e181fded38618c093a2a5de83b27329f2)),
  so a dropped cipher wipes both its AES round keys and its GHASH key.
- `web/test/vectors-v2.json` pins version 2's handshake and frames.
  `crates/crypto/src/vectors.rs` checks it, with what it needs of
  `handshake.rs` now `pub(crate)`, and `docs/protocol.md` names it.
- All four crates declare Rust 1.88, which the let chains in
  `crates/protocol`, `crates/crypto` and `crates/server` need. With it come
  one line of `crates/server/src/limit.rs` (`is_multiple_of`), one comment in
  its `card.rs` and one `if` in `handshake.rs`, none of which changes what
  the code does.
- Not copied, from between `c04d06e` and `b056b90`: MCP requests over the
  relay (`/mcp/{hub_id}`, with an origin of its own for the OAuth page), the
  agent skill (`/agent/`), and the fixes to `Content-Length` and
  `no-transform` on cards and downloads, with their parts of
  `docs/protocol.md`.
- Not copied either, though it matters for cards and downloads too: a `Debug`
  in `crates/protocol/src/card.rs` that leaves out what must not be logged.
  [`f5a0363`](https://github.com/pill-tech/pill-link/commit/f5a03634a0f25e663e92b9720bfc28812cbd0bd2)
  leaves out `CardRequestHead`'s token, query and header values, but still
  prints a download's filename.
  [`79bf9f8`](https://github.com/pill-tech/pill-link/commit/79bf9f8530c9303e50cb884ecd002f1f4b32ef58)
  leaves out that filename too, and `CardResponseHead`'s header values. This
  copy still derives `Debug` for both, so never log either; take both commits
  at the next sync.

## Since then: the stack wipe is upstream (pill-link `25532ed`)

`crates/crypto` is pill-link's at
[`25532ed`](https://github.com/pill-tech/pill-link/commit/25532edf9e8f63c5049b8076af4bdd837c0af7a0),
but for its `Cargo.toml` (adapted as before). Its sources did not change here:
upstream took this copy's `channel.rs` and `handshake.rs`, and `zeroize` 1.9,
the first with the `zeroize_stack` they need. The rest is as above.

`with_stack_wiped` (`channel.rs`) wipes 16 KiB of stack each time a cipher is
made or used, and after each step of the handshake (`handshake.rs`). Making or
using a key leaves copies of it on the stack, which dropping the cipher or the
secret does not wipe. It is best effort, and the comments there say what it
does not cover. A test checks that the largest frames still seal and open on a
128 KiB stack; `pill/scripts/pill-link-stack-scan` checks the wipe itself.

## Since then: a test that a device's secret stays boxed (pill-link `5922668`)

`crates/crypto` is pill-link's at
[`5922668`](https://github.com/pill-tech/pill-link/commit/5922668842d95fa7eb56df6dc03a1874b5dff097),
but for its `Cargo.toml` (adapted as before). Only tests changed: a new one in
`handshake.rs` checks that `Initiator` holds its secret behind a pointer, and a
comment on one in `channel.rs` is corrected. The rest is as above.

## What changed in the copy

The sources are upstream's, at the commits above, but for `crates/client`.

`crates/client` gained the hub's end of a stream a device opens straight to
it with no relay (the hub's `/e2e`), and an accept loop of the hub's own that
takes cards too:

- `crates/client/src/direct.rs` is new: `accept_direct` takes a device's
  WebSocket upgrade on the hub's own address and runs the end-to-end
  handshake as the responder (`DirectOptions`: each step's timeout, and
  nothing larger than one sealed frame before it), giving the same
  `SecureStream` a tunnel through the relay gives.
- `crates/client/src/device.rs`: the loop that carries a device's sealed
  frames over its WebSocket is taken out of `connect_device_url` into
  `pump` (`pub(crate)`), which `direct.rs` uses for the hub's side too. Its
  reader also stops once nothing takes what it reads (the stream dropped,
  or a handshake given up), so a peer that never sends nor closes cannot
  keep the socket open. The device's own behaviour is otherwise unchanged.
- `crates/client/src/hub.rs`: `HubConnection::next_any` and its
  `Accepted` (a stream, a card, or the card queue ended) are public.
  Upstream keeps them for `serve_with_cards` alone; the hub's relay session
  runs its own loop (for its status and its slots), and `accept` and
  `accept_card` each borrow the connection, so they cannot be waited on
  together in one `select!`.
- `crates/client/src/lib.rs`: `mod direct`, `pub use direct::{DirectOptions,
  accept_direct}`, `Accepted` among `hub`'s exports, and a line on
  `accept_direct` in the crate's docs.

The TypeScript copy in `pill/client/sync/src/pill_link/` has its own
changes, listed in its `README.md`.

Each `Cargo.toml` was adapted too: the `workspace = true` keys of
pill-link's own workspace are spelled out (same versions and features), and
`[lints] workspace = true` became `[lints.rust] unsafe_code = "forbid"`, so
the crates build as members of Pill's workspace without reaching outside
this repository.

**To go upstream.** `accept_direct`, `DirectOptions` and the `pump` it
shares with `connect_device_url` belong in `pill-tech/pill-link` itself
(with `tunnel.ts`'s `HubKeyMismatchError`), as does a public
`next_any`/`Accepted`, and must land there before this copy is dropped.

## Moving off the copy

Once `pill-tech/pill-link` is published **with `accept_direct`** (see above)
**and the stack wipe** (`25532ed` or later: the hub builds without it, so
nothing else would show it was lost), first move what else reads this folder:

- `pill/scripts/pill-link-stack-scan` builds from it, and exits 2 without it.
  Leave its three paths into this folder as they are: "On a pill-link checkout"
  in its `README.md` puts a checkout where they point. Run that for the commit
  Pill will use, with Pill's `Cargo.lock`, Rust toolchain and optimisation
  level as it says there, and say in its "How" that this is now the only way to
  run it.
- The TypeScript tests in `pill/client/sync/test` and `pill/client/app/test`
  read `web/test/vectors.json` and `web/test/vectors-v2.json`. Keep both files
  in this repository, and point the tests at them.
- What names the crates only by package needs them to be workspace members.
  `git grep -nE 'pill-link-(protocol|crypto|client|server)'` finds it:
  - `pill/client/sync/package.json` (`stand-in`, which `npm test` runs first),
    `pill/desktop/scripts/desk-live.sh` and
    `pill/scripts/bench-file-transfer/verify.sh` build the relay,
    `pill-link`, with `-p pill-link-server`. Build it from pill-link instead,
    at the commit Pill will use, and put it where they and the tests look for
    it, `pill/target/release/pill-link`:

    ```sh
    # from the root of this repository
    cargo install --locked --git https://github.com/pill-tech/pill-link \
      --rev "$rev" --root "$dir" pill-link-server
    mkdir -p pill/target/release
    cp "$dir/bin/pill-link" pill/target/release/
    ```
  - `verify.sh` also tests `pill-link-crypto` and `pill-link-client`, and
    `pill/scripts/ci/check-windows-msvc.sh` and `pill/.config/hakari.toml` list
    all four crates. Take them out there: pill-link runs their tests itself,
    but not on Windows, so the Windows compile of their tests and the `--clippy`
    lint there are lost. `pill-hub` still compiles the library code it uses.

`git grep vendor/pill-link` finds the rest, mostly comments that name
`docs/protocol.md`. Then delete this folder, point the `pill-link-*` entries of
`[workspace.dependencies]` in `pill/Cargo.toml` at pill-link itself (a
`git = "https://github.com/pill-tech/pill-link", rev = "…"` dependency, or the
crates.io release), and drop the four `vendor/pill-link/crates/*` workspace
members. A release without `accept_direct` would drop the hub's `/e2e`: the hub
no longer builds, as `crates/hub/src/e2e.rs` calls it.
