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

`web/test/vectors.json` (version 1), `web/test/vectors-v2.json` (version 2) and
`web/test/vectors-v3.json` (version 3)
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
- Not copied then, from between `c04d06e` and `b056b90`: MCP requests over the
  relay, the agent skill (`/agent/`), the fixes to `Content-Length` and
  `no-transform` on cards and downloads, and the `Debug` that leaves out what
  must not be logged. All but the first two have been taken since ("downloads
  that hold up on slow links", below).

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

## Since then: downloads that hold up on slow links (pill-link `1f0e273`)

`crates/protocol`, `crates/client`, `crates/server` and `docs/protocol.md` are
pill-link's `main` at
[`e4f3b34`](https://github.com/pill-tech/pill-link/commit/e4f3b34c4c6755ac767811ab3768d2167c7fcef8)
(their last change is
[`1f0e273`](https://github.com/pill-tech/pill-link/commit/1f0e2733efc295cd475aab9975aa1085e068f002)), but for
MCP (below), `crates/client`'s own changes (see "What changed in the copy")
and each `Cargo.toml` (adapted as before). `crates/crypto` has not changed
upstream since `5922668`. Upstream's changes since the earlier copy:

- `a22125c`, `a7fb69e`: an answer that declares a `content-length` carries
  exactly that many bytes or fails, so a file cut short never reads as whole.
  A card passes on only its first plain `content-length`, and downloads go out
  `no-transform`.
- `369673c`, `9eb5ead`: a download's window is at most 2 MiB
  (`DOWNLOAD_WINDOW`), and a hub's open downloads share its card memory
  (`WindowShare`), so slow callers do not cut each other off. Offline and busy
  answers to a download say `Retry-After: 5`. The hub's connection to the
  relay has TCP keepalive (`crates/client` now needs `socket2`, already in
  Pill's lock), and without the `tls` feature a `wss` relay is refused before
  it is dialed. Their slow-caller idle clock and credit fixes are to the
  Cloudflare relay (`cf/`), not copied here.
- `1f0e273`: the relay's default write timeout is 45 s, not 20 s.
- From `f5a0363` and `79bf9f8`, only what is not about MCP: `CardRequestHead`
  and `CardResponseHead` no longer print tokens, queries, header values or a
  download's filename in `Debug`; the wait for a head ends with the stream's
  lifetime; and `CardSlot` is built on `Slot`. Upstream's test of that `Debug`
  is in its `mcp.rs`, so `card.rs` has one of its own here.

**Not copied: MCP over the relay and the agent skill.** That is
`crates/protocol/src/mcp.rs`; `mcp.rs`, `agent_skill.rs`, `agent-skill/` and
`tests/mcp.rs` in `crates/server`; `HubOptions::mcp` and the request bodies put
together in `crates/client/src/hub.rs`; their settings, routes, metrics and
limits in the relay; and their parts of `docs/protocol.md`. It is a feature of
its own (public routes that are not end-to-end encrypted, and a sign-in page),
Pill's hub does not dial with `?mcp=1`, and the relay here runs in tests and
development only. Take `f5a0363` and `79bf9f8` whole if the hub is to offer it.

## Since then: a writer that lets go, and no empty `MORE` (pill-link `3899a15`)

Only this change is copied, from
[`ff210e7`](https://github.com/pill-tech/pill-link/commit/ff210e7afd7cc181864b4c99e4351cebca7af846)
and what followed its review, up to
[`3899a15`](https://github.com/pill-tech/pill-link/commit/3899a15322c56e5ee6cd2378bb7740676af4dc30):

- `crates/client`: once a stream on a WebSocket of its own is closed or
  dropped, its writer has 5 s in all (`CLOSE_DEADLINE`) to send what is
  queued and the close frame, then the socket goes. A peer that stopped
  reading (a flood of pings, its pongs never read) used to hold it for as
  long as it liked. `DeviceTx` in `transport.rs` tells the writer apart from
  the queue, which a stuck send keeps it from reaching. A writer still stuck
  by then tells the reader too, so a receiver still held keeps no socket; one
  that failed tells it within 5 s more, for what the peer said last. Pongs
  that fill the socket only delay what is sent next.
  `SecureSender::close_at_once` waits on no peer that does not read, and
  `SecureReceiver::let_go` ends once the socket is gone. The WebSocket holds
  at most twice the largest frame of what waits to leave (`socket_config`).
  Upstream took `pump` from this copy with it, so `device.rs`,
  `transport.rs` and `stream.rs` are the same in both; `direct.rs` is still
  only here: its refusals go through the same deadline, and `accept_direct`
  answers with one only once the socket is gone.
- `crates/crypto`: a `MORE` fragment with no data fails the stream
  (`docs/protocol.md`, "End-to-end encryption"): it never counted towards
  the largest message. A message refused part way through is let go of.

## Since then: regions, priority lanes, early hellos (pill-link `1d2ac40`)

All four crates, `docs/protocol.md` and `web/test/vectors-v3.json` are
pill-link's at
[`1d2ac40`](https://github.com/pill-tech/pill-link/commit/1d2ac40a7e33d41570fe69b17746d050da3d8bc2), but for MCP
(left out as before), `crates/client`'s own changes (below) and each
`Cargo.toml` (adapted as before). Upstream's changes since the earlier copy:

- `553db53`, `8017304`, `50b9656`, `5e02765`: what a hub sends its relay leaves
  by priority (`crates/client/src/outbound.rs`). Credit and other control
  frames, then small frames (handshakes among them) and card heads, go ahead
  of bulk data, each stream still in order. Small frames have 64 queue slots
  bulk data never takes. A batch is flushed as one write, and on Linux and
  Android the system holds at most 128 KiB not yet sent, so an urgent frame
  waits behind no more than that. `Welcome::region` says where the relay keeps
  the hub (`docs/protocol.md`, "Regions").
- `7f18f2b` to `1d2ac40`: a device's hello may come with its WebSocket upgrade
  (`crates/protocol/src/upgrade.rs`, "The hello in the upgrade"), and version 3
  of the handshake (`PLK3`, "Early data") carries the device's first messages
  in the hello, sealed to a key the hub's process keeps in memory alone and
  wipes within a day (`EarlyKeys`, "Early keys"). `HubOptions::early` has a hub
  read them, each hello once, and `SecureStream::take_early` gives them apart
  from the rest, since a relay can play them again. The hub says its key in
  every welcome (`relay_early_key`, `crates/hub/src/clients.rs`) and takes only a
  `hello`, `pace` and `open` there (`crates/hub/src/relay.rs`,
  `may_come_early`). `accept_direct` answers a version 3 hello and reads nothing
  said early.
- `35b447b` to `3899a15` were copied before, on their own (above).

With MCP left out, `HubConnection`'s card queue holds plain `CardRequest`s, as
it did (upstream's `Queued` counts MCP uploads).

## What changed in the copy

The sources are upstream's, at the commits above, but for `crates/client` and
the end of a hub's connection in `crates/server`.

`crates/server/src/hub.rs` (`see_out`): a hub the relay ends (a ping flood,
say) keeps its socket until it has closed its own side, for 5 s at most, and
what it still sends is read and dropped. Upstream drops the socket once its
close is written; with input unread that resets the connection, and the hub
could lose the bye that says why (`tests/connect_path.rs`).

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
  keep the socket open. This file is the same upstream now (above).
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

**To go upstream.** `accept_direct` and `DirectOptions` belong in
`pill-tech/pill-link` itself (with `tunnel.ts`'s `HubKeyMismatchError`), as
does a public `next_any`/`Accepted`, and the relay's `see_out`, and must land
there before this copy is dropped.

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
