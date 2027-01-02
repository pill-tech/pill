# Security

## Reporting a vulnerability

Email **security@pill.dev**. Please don't open a public issue or pull request for a security
problem.

Tell us what you found, how to reproduce it (the version or commit, the platform, and the steps),
and what someone could do with it. A proof of concept helps. If you want credit in the release
notes, say how you'd like to be named.

We'll confirm we got your report within three working days, keep you posted while we fix it, and
agree a disclosure date with you. Please give us a reasonable chance to ship a fix before you
publish.

In scope: the code in this repository (the hub, the gateway, the node, the engine crates under
`crates/`, the plugins, the CLI and the web client). Problems in an agent CLI, a model provider or a
dependency belong with that project; tell us too if pill.dev makes them worse.

## Supported versions

Security fixes ship in the next release of the latest version, on the `stable` track. Older releases
don't get backports, so run the latest release.

## What pill.dev sends over the network

No client-side telemetry, no analytics SDKs, no crash reporting. Nothing below is sent until you set
up the thing it belongs to, apart from the hub's own update checks, the desktop app's own update
checks, the mobile apps' checks for newer screens, a node's download of its Isolated VM guest image and of the agent CLIs that run in it, the
hub's download of `pill-node` for a
cloud sandbox that lacks it, and the update checks for the agent CLIs a node has installed.

- **Your own machines.** Your hub, its gateway and your nodes talk to each other on the addresses
  you give them.
- **An address you type in `pill`.** When you give the hub an https address of your own in the
  terminal (`pill`, Connection, Your address), `pill` asks `<that address>/healthz` once, before it is
  kept, to say whether your hub answers there. It asks nothing else there, follows no redirect, and
  says only that it is `pill` (its user agent). `tailscale serve` is run only when you press the key
  that names it.
- **Machines on your tailnet, once you pair through Tailscale.** The first time you use Tailscale in
  `pill`, it also has the hub take nodes at this machine's own tailnet address, port 7421, so other
  machines can join: `PILL_HUB_NODES` in the hub's service (a drop-in, `pill-nodes.conf`, on Linux; the
  plist on macOS), and one restart of the hub. It is that one address, never every address of the
  machine, and only where nodes were taken on this machine alone before. A node still has to hold a
  join token or its own key. While the machine lacks that address (Tailscale signed out, or not up yet
  after a restart) the hub runs without this listener, says so in `pill status`, and opens it once the
  address is there. To take it back, remove the setting and restart the hub.
- **Software updates (`releases.pill.dev`).** The hub checks for a new pill.dev release when it
  starts, about every six hours after on the `stable` track (other release tracks may check more
  often), sooner while a check fails (after 1, 5 and 15 minutes, then hourly, but never less often
  than the track's usual interval or the one `PILL_HUB_RELEASE_CHECK_MS` sets), when you switch
  release tracks, and when you or one of your agents asks it to check now
  (**Check for updates** in Settings, or the `fleet_check` tool; calls within 15 seconds of the last
  check share it). It fetches the signed release manifest and What's New notes for your track from
  `releases.pill.dev`. On the `stable` track only, it falls back to
  `github.com/pill-tech/pill/releases` for the manifest, which GitHub
  serves from `release-assets.githubusercontent.com`. The desktop app checks `releases.pill.dev` for
  a newer desktop build at launch, about every hour after (every five minutes while a check fails),
  when the release track changes, and when you ask it to check now. It downloads one when you press
  **Update**, or by itself while auto-update or **Download updates automatically** is on, and installs
  it when you restart or quit Pill. The hub's `User-Agent` header names only the release (`pill-hub/<version>`): no commit
  hash, no instance ID, and no hardware or OS details. The desktop app's
  names only its own release (`pill-desktop/<version>`). A build from source that is given no release
  version sends `0.1.0` in its place (`pill-hub/0.1.0`, `pill-desktop/0.1.0`), as does any hub started
  with `PILL_HUB_DEMO_SEATS=1`, and the counts below leave those out. When you update, or when
  auto-update (off by default in Settings → Updates) starts one, downloads fetch the signed file for
  each machine's platform from the addresses in the manifest, and each file is checked against it. On the `stable` track the
  hub and the desktop app also fetch the release's build provenance (`slsa-provenance.sigstore.json`,
  and `sigstore-trusted-root.json` with its signature where there is one) from the same release's
  folder on the same servers, and check on your machine that this repository's release workflow
  attested the file, on a run from the commit the manifest names: nothing is sent to Sigstore or to
  GitHub's API. A file whose provenance is missing or wrong is refused; started with
  `PILL_SLSA_VERIFY=warn`, Pill installs it on its release signature alone and says so in the log,
  through its own updates and restarts, until started again without it (what the check covers, and
  what it does not, is in [the Sigstore root](pill/docs/sigstore-root.md)). Your other machines get it from the hub;
  one whose hub has none (a hub older than it) asks those same servers itself, with the `User-Agent`
  `pill-node/<version>`. With **Download updates
  automatically** (off by default, in Settings → Updates → Advanced), the hub fetches those same
  files, from the same addresses, as soon as it finds a release: its own, and one for each platform
  of your connected machines the release would update. It checks each one, keeps it on its disk, and
  installs nothing until you or auto-update starts the update. Set
  `PILL_RELEASE_URL` to use your own mirror for manifest and What's New checks (release files still
  use the URLs in the signed manifest; with a `file://` mirror, those that are `file://` too are read
  only from inside its folder), or `PILL_HUB_RELEASE_CHECK_MS` to set how often the hub
  checks on any track (`0` turns the automatic checks off; a check you or an agent asks for still
  runs). `0` turns the desktop app's automatic checks off too; its own times, and where it looks,
  have no setting yet. When enabled, `releases.pill.dev` counts each update check, download and
  install-script fetch: the release track, version and platform (from the address asked for and the
  `User-Agent`), the country, and three rotating hashes of your IP address (for IPv6, only the
  `/64` prefix) made with a secret key (one changes each day, one each week, and one each month).
  For hub update checks alone (not downloads, install scripts, or desktop or mobile app checks),
  `releases.pill.dev` also records a fourth, non-rotating hash of your IP address (IPv6 `/64`
  prefix) made with a separate secret key used solely for that purpose, so active and inactive hubs
  can be counted across months without adding an installation identifier to the hub. The more often
  a hub checks, the more closely those counts show when it was running. It never stores the IP
  address itself or anything that names your hub, and we do not use these keys to trace counts back
  to an IP address or link them with `pill.dev` or `pill.link` records. Individual counts are kept
  for about 90 days; for the non-rotating hub hash, daily activity records and first- and last-seen
  dates with only the release track (no IP address, country, version or other detail) are kept in
  our private analytics database and Cloudflare R2 archive, with daily activity records purged
  after 12 months and each hash deleted 12 months after its last update check, leaving only
  hash-free aggregate totals (see `https://pill.dev/privacy/`).
- **The mobile apps' screens (`releases.pill.dev`).** The iOS and Android apps carry their screens (the
  web app) inside them. Versions that can update those screens (1.0.0 cannot) ask for a newer signed
  copy about two seconds after they start, when you come back to the app and the last check was five
  minutes ago or more, and when you press **Check now**. They fetch the signed release manifest and its
  signature from `releases.pill.dev` alone: for a store build,
  `https://releases.pill.dev/channels/stable.json` and `stable.json.sig`. When it names newer screens
  the app can run, the app downloads them by itself in the background, on any connection, mobile data
  included, and only then says that an update is ready; nothing changes until you press **Update**.
  They come from `releases.pill.dev`, or, when that fails, from `github.com/pill-tech/pill/releases`,
  which GitHub serves from `release-assets.githubusercontent.com` or `objects.githubusercontent.com`.
  Each of these is a plain HTTPS `GET` whose `User-Agent` header names only the app's version
  (`pill-mobile/<version>`): the app sends no cookie, no account, device or installation ID, and no
  hardware or OS details. `releases.pill.dev` counts each manifest check and each download, not the
  signature's: the release track, the release downloaded, the country and the same three changing
  hashes of your IP address as **Software updates** above. Of the `User-Agent` it keeps at most that a
  mobile app asked, never the header itself or the app's version, and it never stores the IP address
  itself. There is no setting to turn the check off yet. The F-Droid build has none of this: the
  updater and its addresses are left out when that app is built, and its screens change only with a new
  version of the app.

  Only screens are ever replaced, never the app's own native code. Before a downloaded file is unpacked,
  the app checks the manifest's signature against the release keys built into it (for a store build, the
  `stable` track's alone, which are kept on hardware security keys), its track, its expiry date and that
  it is no older than one already seen, and then the file's exact size and SHA-256. The new screens are
  unpacked beside the old ones and switched to whole. If they do not start, the app goes back to the ones
  before, or to those it was installed with, and does not try that copy again.
- **Isolated VM guest image (`releases.pill.dev`).** On by default, as the Isolated VM is. A node
  whose Isolated VM is on, and whose machine has the hypervisor and VM runtime but no guest image
  yet, downloads the signed guest image
  for its own release track and processor from `releases.pill.dev` (or `PILL_RELEASE_BASE_URL`,
  else `PILL_RELEASE_URL`): the track's manifest and its signature, then the image the manifest names,
  checked against the manifest before it is unpacked. On the `stable` track it first fetches that
  release's build provenance, from beside the image, as **Software updates** above does. Its `User-Agent` header names only the node's
  release (`pill-node/<version>`): no commit hash, no instance ID, and no hardware or OS details. It
  asks once, then again after a minute, 5, 15 and 60 minutes while it fails, then every hour until a
  download succeeds. Once an image this machine can use is installed, it asks again only while its
  Isolated VM is on, the machine can run one, and that image is behind the node: from an older
  release, or with an older guest agent than the node needs. It then asks for the manifest and its
  signature when the node starts, as soon as Isolated VMs are turned off and on again, and every
  hour, or after a minute, 5, 15 and 60 minutes while that fails. It downloads the image only when
  the manifest names a newer one; a download that fails or is refused is tried again at those same
  intervals. It never asks about an image whose version is not a release's, nor about an older
  release you installed by name with `--allow-downgrade`. A node in a cloud sandbox never asks.
  `releases.pill.dev` serves these manifest and image downloads but does not count them: it skips
  every request whose `User-Agent` starts with `pill-node/` when it counts downloads. Set
  `PILL_VM_AUTO_FETCH=0` on the node to turn it off; `pill-node vm image install` then installs one by
  hand.
- **Agent CLIs for Isolated VMs (their makers' own servers).** On macOS, Linux and Windows, and only
  on a node whose Isolated VM is on (it is by default), whose machine can run one, and whose guest
  image is installed. For each harness you have in Settings, and no other, the node downloads the
  Linux build for the machine's own processor (x86_64 or arm64) that the image does not carry, at the
  version this release pins, and checks every archive against its pinned SHA-256 before it is
  unpacked. Claude Code, Codex, Codex Security, OpenCode, Pi and Cursor come from
  `registry.npmjs.org`, Antigravity from `dl.google.com` and `storage.googleapis.com`, Muse Code from
  `lookaside.facebook.com`, Devin from `static.devin.ai`, fx from `releases.fx.sh`, Grok from `x.ai`,
  and Hermes from `files.pythonhosted.org` (on Windows, not Cursor, Devin, fx, Grok
  or Hermes). Most are 90 to 515 MB each; Pi, Cursor and fx are less. They run inside the VM only,
  and no VM can write them. The `User-Agent` header names only the node's release
  (`pill-node/<version>`), and to Muse Code's server the launcher it serves
  (`muse-code/launcher-4`). It downloads each once per pinned version, and tries again after a minute,
  5, 15 and 60 minutes while it fails. `PILL_VM_AUTO_FETCH=0` turns this off too.
- **A harness's requests from an Isolated VM.** A harness in a VM holds no credential: the node adds
  it to each request as it leaves the machine, for the provider the harness is set to use, and
  nowhere else. For Antigravity on a Google account the node also answers one address in Google's
  place, `cloudcode-pa.googleapis.com`, with a certificate made for that run alone whose key never
  enters the VM; it takes one request there (`v1internal:loadCodeAssist`), adds your sign-in, and
  sends it on to Google. Where that sign-in is one the node holds itself, it is renewed at
  `oauth2.googleapis.com`. For Cursor the node trades your API key for a session's token at
  `api2.cursor.sh` itself, as Cursor's own SDK does, keeps that token out of the VM, and asks
  `api.cursor.com` for your models with the key; for Devin it puts your key in the one field of a
  request's body that holds it, as well as in its header. Devin starts no session without asking who
  is signed in (`GetUserStatus`), so your Devin account's name and email address do reach the VM. What
  else Antigravity on a Google account asks over HTTPS passes through untouched, to port
  443 of public addresses only, and never to this machine's own.
- **`pill-node` for cloud sandboxes (`releases.pill.dev`).** Only once you add a sandbox provider
  that runs threads. When the hub starts a thread's cloud sandbox, wakes one whose `pill-node` is too
  old to go on with its thread, or readies a warm base, and the sandbox has no `pill-node` of the
  sandboxes' release, the hub puts one into the sandbox. The sandboxes' release is the hub's own,
  except during an update: once at least one of your own (non-sandbox) machines has updated to a
  newer release on the hub's release track, and that update has not tripped the rollout's
  failure breaker, sandboxes take that newer release even while the hub itself still runs the
  older one. For the hub's own release it sends, in order: the program `PILL_HUB_SANDBOX_NODE_BIN`
  names; else the `pill-node` beside the hub's own program, when the hub runs on Linux on the
  sandbox's processor; else it downloads, once per release and processor, the release manifest and
  its signature from `releases.pill.dev` (or `PILL_RELEASE_URL`; the `stable` track falls back to
  GitHub as above) and the Linux `cli` archive for the sandbox's processor from the addresses in
  that manifest (on `stable`, with the release's build provenance, as **Software updates** above).
  For a newer release your machines took, it always downloads that release's
  manifest, signature and Linux `cli` archive the same way, **even when a Linux `pill-node` sits
  beside the hub** (that one is the hub's older build). If that download fails, or the newer
  `pill-node` does not run in the sandbox, the hub falls back to its own release's `pill-node` and
  waits before downloading that newer release again. The manifest is checked against the release
  key and the archive against the manifest's SHA-256 before `pill-node` is taken out of it and kept
  under `<data>/sandbox-bins/` (the hub's own release's beside the newest one); later sandboxes
  reuse it with no further download. This download runs even when `PILL_HUB_RELEASE_CHECK_MS=0`,
  as it is not an update check. `releases.pill.dev` counts these manifest and archive downloads the
  same way as software updates above (the release track, version and platform, the country, and
  the three keyed hashes of your IP address; never the address itself). The program reaches the
  sandbox only through its provider's plugin (**Archives for cloud sandboxes** below). Set
  `PILL_HUB_SANDBOX_NODE_BIN` to a `pill-node` of your own and nothing is downloaded: sandboxes then
  always get that program, whatever release your machines run. A Linux `pill-node` beside the hub avoids the download only while sandboxes
  take the hub's own release.
- **Remote relay (`pill.link`).** Off until you turn it on: in the app, or in the terminal. There,
  setting up for the first time with `Start Pill` turns it on, which that screen says before you press
  it ("Reach it through pill.link, encrypted"); its Advanced settings have the ways that do not use it.
  If you turn on the `pill.link` relay for remote web or mobile access, your hub keeps one outbound
  WebSocket connection open to `pill.link`, or to a relay address of your own. That connection, and
  each push notification below, sends the same release-only `User-Agent` as update checks
  (`pill-hub/<version>`: no commit hash or hub ID). Everything between your screens and your hub is
  encrypted end to end with keys the relay never sees, so the relay cannot read your workspaces,
  messages, keys or pairing secrets. Once connected, and at most about once an hour, a screen also asks
  that same relay for its hub's status (`/v1/hub/<hub>/status`), which says the region the hub is in and
  what the relay can do, so the next connection takes fewer round trips. To the same end, a screen that
  has connected before sends the first thing it says (its device token, what it already holds and the
  threads on screen) along with the encrypted greeting itself. That one message is sealed to a key the
  hub gave the screen for it, so the relay cannot read it, and the hub reads each only once. The hub keeps
  that key in memory alone, hands it out for 12 hours and wipes it 12 hours later. For that long, someone
  who can read the memory of the running hub and recorded the message could open it. After that the hub's
  other keys do not open it either; only a copy of that memory made in time could, such as a virtual
  machine snapshot, swap or a hibernation file. A browser that signs in by a session or a key of its own
  ("A browser's sign-in", below) sends nothing that way. When enabled,
  `pill.link` records connection events (a hub or
  screen connecting or leaving, a pairing link opened, and a periodic heartbeat while connected) with
  their duration, client count, coarse traffic size, country and the hub's release channel (`stable` or
  `redpill`, read from that `User-Agent`), under a keyed hash of the hub's relay ID that stays the same
  for that hub. It never stores the ID itself, the version or the `User-Agent` itself, IP addresses or
  anything you send. A development build's own connection, heartbeat and tunnel events
  (`pill-hub/0.1.0`, as above) are not counted at all (a pairing link opened for one still is).
  Individual event rows are kept for about 90 days and
  daily active cohort pairs are archived for aggregate retention (see `https://pill.dev/privacy/`).
- **External agents (`pill/agent-skill/pill-agent.mjs`).** The client an agent of yours outside Pill
  runs on its own machine connects only to the hub or relay its pairing link names, through the
  proxy that machine sets, if any.
- **Push notifications (through the relay).** Only while you keep the relay on, and only to a
  phone or tablet you registered for notifications in the Pill app, the hub sends each
  notification as an HTTPS `POST /v1/push/send` to the same relay, signed with the hub's relay
  key. The notification itself is sealed end to end for that one device (`pill.push.v1`: X25519,
  HKDF-SHA256, AES-256-GCM), so the relay, Apple (APNs) and Google (FCM) see only an opaque
  envelope, the device's push token, and when it was sent. The device's push token and push key
  are kept sealed in the hub's `keys.db`, never in the record; a token the relay reports as dead
  is deleted. A push the relay is too busy for (`429` or `503`), or that Apple or Google could not take
  just then (a `502` that says when to come back), is posted again at most twice, after
  the wait it asks for (a minute or so at most). Each push the relay hands to Apple or Google is counted once (`push_wake`): the keyed
  hash of the hub's relay ID, the country and the release channel read from that `User-Agent`,
  never the push token, the push service, the version or the notification's size; development
  builds are not counted. Turning notifications off for a device, or the relay off, stops these
  posts.
- **Secret forms (`secrets.pill.link`).** Only while you keep the `pill.link` relay on, and only
  when you or an agent makes a link for a secret to be typed in. The hub never connects to
  `secrets.pill.link` itself: the link sends whoever opens it to a static page there, a form built
  on its own with none of the app itself (`pill/client/app/vite.secrets.config.ts`). Every page is
  served `Cache-Control: no-store` under a strict content policy of its own (`default-src 'none'`,
  its own scripts and no inline ones, nothing posted by a form, never framed, no workers), and it
  sets no cookies, keeps nothing in the browser's storage, and has no analytics or telemetry. The
  hub's key and the link's token ride after the `#`, which a browser never sends to a server. What
  is typed is encrypted end to end in the browser and passes through the `pill.link` relay, which
  cannot read it, to your hub, which keeps it in `keys.db`. A link lasts 15 minutes unless it asks
  for longer (60 at most), and its token is spent by the first submit the hub accepts. The same page
  can take your Vault password, to unlock one item or to set the password up (see
  [The Vault password](#the-vault-password)). It can also take your answer to an agent that asks to
  share a card as a public link, with a password for that link if you set one: the hub keeps that
  password's Argon2id hash alone, and the agent is never told it. Whoever holds such a link can answer
  that one request as you, so no agent is ever given one: it gets a placeholder, and the hub makes the
  link and puts it in the message only as it is handed to the channel plugin for your own one-to-one
  chat. A message with a placeholder to a contact, a group or the In-app chat is refused. The record
  and logs keep the placeholder, and a form link that comes back on a channel (an echo, a quote, or one
  you paste) is removed before it is stored or an agent reads it. The channel's provider still carries
  the link, and an agent you let read those messages some other way (your messages app, or your screen)
  could read it there. The link stops working once the request is answered anywhere or withdrawn. The relay's own `pill.link/secret/<hub>` address
  redirects to the same form. With a relay of your own, links open that relay's `/secret/` page
  instead, or `PILL_LINK_SECRETS_URL` (an `https://` address) on the hub names a form host of your
  own; with the relay off, they open the hub's own `/secret` page.
- **Download links (`dl.pillusercontent.com`).** Only while you keep the relay on, and only when you
  or an agent makes one (the `files_download_link` tool), so that a program with no Pill (`curl`, a
  cloud simulator, a CI job) can fetch one file of at most 2 GiB. The hub never connects to
  `dl.pillusercontent.com` itself: it streams the file over its relay connection to whoever opens
  the link. **A download is not end to end encrypted**: it is HTTPS to the relay, which passes the
  file on and could read it. Anyone who has the link can use it until it is spent or runs out: after
  one download unless it was made for more (5 at most), and after 5 minutes unless it asks for
  longer (30 at most). The hub keeps links in memory alone, so none outlives a restart. The hosted
  relay's links are on this domain of their own, so files never share one with `pill.link`. With a
  relay of your own, links are on that relay's address, or on the origin
  `PILL_LINK_DOWNLOADS_ORIGIN` on the hub names (an `https://` origin that reaches your relay).
- **Public card links (`cards.pill.link`).** Only while you keep the relay on, only where the hub is
  told that cards are served (`PILL_LINK_CARDS_ORIGIN`, set on the hub and the same on the relay,
  names the address), and only for a card shared as a public link on your word, your approval or a
  standing permission you gave; any other card shows in Pill alone. The hosted relay does not serve
  cards yet. The hub never connects to `cards.pill.link` itself: it answers each request
  for `/c/<hub>/<token>` over its relay connection. **A public card is not end to end encrypted**: it
  is HTTPS to the relay, which passes on the page, its files, a password typed to open it and
  anything sent from it, and could read them. The relay stores none of its content. Anyone who has
  the link can open it, with its password if it has one, until you turn it off or it runs out: after
  7 days unless it was given another end (365 days at most) or none. With a relay of your own, links
  can be on that relay's address instead (`PILL_LINK_CARDS_ALLOW_RELAY_ORIGIN=1` on the hub and the
  relay).
- **Agent CLIs.** Agents run the CLIs you pick (Claude Code, Codex and others), and those talk to
  their own providers. A node installs those CLIs when you ask, or when a thread needs one that is
  not there yet, from the npm registry (`registry.npmjs.org`), Meta (`lookaside.facebook.com`, for
  Muse Code) and Google (`dl.google.com` and `storage.googleapis.com`, for Antigravity). On a
  machine with no Node.js the CLI can use, it first fetches one pinned Node.js release from
  `nodejs.org` into Pill's own folder, its SHA-256 checked. It also checks the ones it has for
  updates about every six hours, where each is published: the npm registry
  (`registry.npmjs.org`), GitHub releases (`api.github.com`), Homebrew (`formulae.brew.sh`), or the
  vendor's own site (`downloads.claude.ai`, `cursor.com` and `downloads.cursor.com`,
  `api.meta.ai` for Muse Code).
- **Password managers you connect.** Once you connect one in Settings, Vault, Pill runs that
  manager's own program, which talks to its own service: `op` to 1Password, `bw` or `bws` to
  Bitwarden or a server of your own (Vaultwarden), `pass-cli` to Proton and `ksm` to Keeper. It
  runs on the hub or, for 1Password with its desktop app, on your own machine: on the schedule you
  pick, when you ask for a sync, when a change you make in Pill is written back, and when an item
  Pill keeps no copy of is used. KeePassXC is a file on your machine: nothing is sent for it.
  Opening the setup looks for these programs on the hub and your machines before anything is
  connected; of them only `op` is run, for its version and, on a machine, the accounts it has.
  A source set to **Live fetch** keeps no password, one-time code key or note in `keys.db`: each is
  read from the manager when it is used. Changing a source to Live fetch removes the values already
  kept of it, from the file's free pages and journal too; one already on Live fetch when the hub is
  updated has any left behind removed within minutes. If another program is reading `keys.db` at that
  moment, its free pages and journal are cleaned within minutes of that ending. The limits:
  - A change you made in Pill that the manager does not have yet stays until it is sent or you settle
    it. Where the source is pull only it is never sent, so you are asked to settle it. No agent
    can use a login you deleted until you do. Some deletes not sent yet are dropped without asking
    you. If the manager stops taking changes from Pill (Bitwarden switched to `bws`, which only
    reads), the login is back in use until the next full sync finds it is not in Secrets Manager, and
    for longer if Pill holds that removal back because most of the source's items are missing. If
    Pill's sign-in to the manager no longer opens the login's vault, or you change what the source
    syncs so that it leaves the login out (by its vault, or by its website under **Only these
    websites** or **Never these websites**), the login and its delete are dropped once 7 days have
    passed since you deleted it. If the source syncs that login again later, it is added as a new one,
    with none of the access you gave before: agents can use it without asking you only where the
    source gives all its logins out that way.
  - A sync still reads the values for a moment. Of these programs only `op` lists usernames and web
    addresses without them; the others give the whole item or nothing. Pill wipes the values from
    memory as soon as the program has answered, and does not store them.
  - For every manager but 1Password the hub keeps a keyed fingerprint (HMAC-SHA256) of each whole
    item, its password included, to tell whether it changed before writing to it. Its key is sealed
    under the master key.
  - The values are removed from the copies the hub's updates keep in `<data>/backups` too (see **What
    is cleaned up** below), but not from backups of your own. Values a hub from before it did this
    removed from `keys.db` stay in those copies until later updates replace them.
- **The ACP agent registry.** Browsing the registry, or adding or updating an agent from it, reads
  its index and icons from `cdn.agentclientprotocol.com` and the agent's download from where the
  index points. The Antigravity agent's entry comes from `raw.githubusercontent.com` and its server
  from `dl.google.com`.
- **Model traffic and sign-ins.** The gateway forwards your agents' model requests to the provider
  each account names (such as `api.anthropic.com`, `chatgpt.com`, `cloudcode-pa.googleapis.com`,
  `openrouter.ai`, or any address you give an account). The hub renews the sign-in tokens it holds
  at the provider's own token address (`console.anthropic.com`, `auth.openai.com`,
  `oauth2.googleapis.com`), and a Google sign-in goes through `accounts.google.com` and
  `www.googleapis.com`. Signing an agent CLI in on a node goes to that CLI's provider (Anthropic,
  OpenAI, GitHub Copilot and the others).
- **OpenCode sign-ins.** An OpenCode account signed in at the hub talks to `opencode.ai` alone,
  always with OpenCode's own user agent: the device sign-in and its renewals
  (`/console/auth/device/code`, `/console/auth/device/token`), who it is and its orgs
  (`/console/api/user`, `/console/api/orgs`; only the account's id is kept, never its email), its
  plan and the models its console turns off (`/console/api/v2/config`), and its Go usage
  (`/zen/go/v1/usage`). The refresh token stays with the hub; nodes are given the access token
  alone.
- **Muse Code sign-ins.** A Muse Code account signed in at the hub signs in with Meta's device
  sign-in at `auth.meta.com` (`/oidc/device/authorization/`, `/oidc/device/token/`), then trades
  that sign-in for an API key at `api.meta.ai` (`POST https://api.meta.ai/muse-code/key`), minted
  again when it lapses or is refused. To list the account's models, the hub reads
  `GET https://api.meta.ai/muse-code/models` with the minted key and Muse Code's user agent
  (`muse-code/{version}`): at sign-in, when the hub starts, every 6 hours, and on Refresh. The
  sign-in's own token stays with the hub and is never sent to `/muse-code/models`; nodes are given
  the minted key alone.
- **AWS IAM Identity Center sign-ins.** Only for an AWS integration profile that signs in through
  IAM Identity Center (never one that uses an access key), the node that hosts the profile signs in
  itself, with Pill's own client name and user agent (`pill`). It calls AWS's sign-in service in
  the profile's Identity Center region, `oidc.<region>.amazonaws.com` (`/client/register`,
  `/device_authorization`, `/token`), and its access portal, `portal.sso.<region>.amazonaws.com`
  (`/federation/credentials` to get the role's short-lived credentials before a run, and `/logout`
  when you sign out). It calls these when you sign in or out, and before a run when the role's
  credentials or the sign-in need renewing. The sign-in's tokens, its client secret and the minted
  credentials stay in that profile's private secrets file on that node (readable by the node's
  user alone), and are never sent to the hub or written to `~/.aws`.
- **Hosted MCP servers' sign-ins.** Only for an integration that is a hosted MCP server, the hub
  signs in and calls the server itself, at the address in its manifest and the sign-in addresses
  that server names, each on the server's own host or one the manifest names. Where a built-in one
  signs in with an API key that its server's free tools never read, the hub also checks the key with
  the service itself, at a host the manifest names: when you test the profile, and in the background
  health check. When a sign-in is let
  go (its integration disconnected, its profile removed or its level lowered), the hub asks the same
  sign-in server to revoke its tokens, where that server names an address for it on one of those
  hosts. One is only deleted here, and stays valid at the service until it lapses or you remove
  Pill's access there, where:
  - another sign-in you keep was made by the same client at the same sign-in server, as revoking
    one can end the other;
  - it is Google's, where revoking one sign-in ends every one made through the same Google Cloud
    project;
  - it was made before Pill kept that address: sign in again once for it to be revoked later;
  - the server is still away after a few tries.

  These requests, and those to Pill's QuickBooks sign-in broker, to Intuit and to Google Workspace
  for your documents, which go out the same way, carry a `User-Agent` header that names only the
  app's version (`Pill/<version>`), unless the integration sets its own.
- **Built-in integrations' sign-in checks.** Only for a profile of one of the integrations below,
  where the program or server has no free check of its own that proves the sign-in. Pill asks the
  service itself, with one request that changes nothing there: when the sign-in is tested, in setup
  or later (by you or an agent), and in the background health check, about every 30 minutes (hourly
  once it is found signed out), never while the integration is paused or disconnected. The node that
  hosts the profile makes it, with the secret it keeps for that profile:
  - Resend: `GET https://api.resend.com/domains`, with the API key as `Authorization: Bearer`.
  - Figma and Figma Code Connect: `GET https://api.figma.com/v1/me`, with the token in
    `X-Figma-Token`.
  - Zotero: `GET https://api.zotero.org/keys/current`, with the key in `Zotero-API-Key`.
  - vdirsyncer, signed in with a password: a CalDAV `PROPFIND` (`Depth: 0`, asking only who is signed
    in) with your username or email and that password as Basic auth, to `https://caldav.icloud.com/`,
    `https://caldav.fastmail.com/dav/calendars`, `<your Nextcloud>/remote.php/dav/`, or the calendar
    address you gave for another server. Its Google sign-in has no such check.

  RentCast is a hosted server, so the hub makes its check, as above:
  `GET https://api.rentcast.io/v1/avm/value`, with the key in `X-Api-Key` and no property named, so
  that a working key is answered with an error that is not billed. Should one ever be answered as a
  call that may be billed, the background check stops until a test passes. The check is in the hub
  ahead of the integration, which Pill does not ship yet; nothing is sent until it does and you set
  it up.

  Each goes over `https://` alone, to a host looked up once: every address it gives must be public
  (never this machine, your local network or your tailnet), and the request goes only to an address
  checked that way. No redirect is followed, so the secret goes to no other host. A service's fixed
  address must also be on a host its manifest names in `permissions.network`. Pill keeps nothing of
  the answer but whether the sign-in passed, or why not. A plugin of your own never gets one of these
  checks, even under the same id. The node's requests carry no `User-Agent`; the hub's carries
  `Pill/<version>`.
- **QuickBooks Online sign-ins (`oauth.pill.dev`).** Only for a QuickBooks integration profile.
  Intuit gives sign-ins only to an app that keeps a secret, so Pill's own broker at
  `oauth.pill.dev` keeps that secret and stores nothing else. When you sign in, the hub reads
  Intuit's published addresses (`openid_configuration`, or `openid_sandbox_configuration` for a
  sandbox company, under `developer.api.intuit.com/.well-known/`) and
  the app's public ID (`/intuit/client`). Your browser goes to `appcenter.intuit.com`, and comes
  back by way of `/intuit/callback`, which sends it on to a hub open on that same machine and
  nowhere else (you paste the address back otherwise). The hub then has the broker
  trade the sign-in's code (`/intuit/token`), renew it about once an hour (`/intuit/refresh`), and
  end it (`/intuit/revoke`) when you remove the profile, lower its level, disconnect QuickBooks or
  sign in to another company in its place, or stop a sign-in Intuit has already granted. The code or token
  passes through the broker on its way to Intuit. Your books never do: the machine that keeps the
  profile calls `quickbooks.api.intuit.com` (or `sandbox-quickbooks.api.intuit.com`) itself. The
  refresh token stays sealed in the hub's `keys.db`; that machine is given the access token and
  the company's ID alone. Intuit's own ID of a sign-in request (`intuit_tid`) is written to the
  hub's log. `PILL_QBO_BROKER_URL` names a broker of your own, and `PILL_QBO_CLIENT_ID` with
  `PILL_QBO_CLIENT_SECRET` an Intuit app of your own, called at Intuit directly with no broker.
- **WHOOP sign-ins.** Only for a WHOOP integration profile, with the WHOOP app you made. Your
  browser goes to WHOOP at `api.prod.whoop.com/oauth/oauth2/auth`, and the hub calls
  `api.prod.whoop.com/oauth/oauth2/token` itself: to trade the sign-in's code, then to renew it as
  it runs out for as long as you are signed in, whether or not WHOOP is used. Your app's client
  secret and the refresh token stay sealed in the hub's `keys.db`. The machine that keeps the
  profile is given the short-lived access token alone, in a file only that machine's user can read
  (`0600`, in a home folder of the profile's own), with the words `renewed-by-pill` where a refresh
  token would be. The file goes when you sign out or remove the profile.
- **Sign-ins that come back by `app.pill.link`.** Only where a screen has no address of your hub's
  that a provider takes, and is at `app.pill.link`. The provider then sends your browser to
  `app.pill.link/oauth/callback` with the sign-in's one-time answer (see "How a sign-in comes back
  to Pill"). Pill's phone apps do not use it yet.
- **PlanetScale sign-ins.** Only for a PlanetScale integration profile that signs in through your
  browser (never one that uses a service token), the node that hosts the profile signs in itself,
  with the PlanetScale CLI's public client id and Pill's own user agent (`pill`). It calls
  `auth.planetscale.com`: `/oauth/authorize_device` and `/oauth/token` when you sign in, and
  `/oauth/revoke` when you sign out. The access token stays in that profile's private secrets file
  on that node (readable by the node's user alone), and is never sent to the hub. Any integration
  whose manifest gives a device sign-in of this kind calls only the addresses it names there, each
  on a host its `permissions.network` lists.
- **Live cloud browser previews (`live.browser-use.com`).** Only while a thread runs a Browser Use
  cloud browser, through the Browser Use Cloud integration or Agent Browser with Browser Use as its
  provider. The app frames that browser's live view from `https://live.browser-use.com`: watch-only
  whenever the thread's preview of it is showing, with no press needed, and yours to drive once you
  press **Take over** in the enlarged view. **Open live view** opens it in a new tab. The app frames
  that one Browser Use origin alone, never a wildcard; in a browser, the desktop app and the iPhone,
  iPad and Android apps its content policy (`frame-src`) holds it to that too. Your screen loads the viewer itself: the hub passes on
  its address and never connects to `live.browser-use.com`. Agent Browser does not say its browser's
  live view, so after a command that drives a Browser Use cloud browser whose live view Pill does
  not have yet (and now and then as a page is opened, in case that browser was replaced), the node
  that keeps the profile's Browser Use key asks `https://api.browser-use.com/api/v4/browsers` for
  the account's running browsers. It finds the thread's own by comparing the debugging address
  Agent Browser gives for it, on that node, with those in the list. The key goes to that address
  alone, and neither it nor any debugging address is logged, kept or sent to the hub.
- **Live simulator previews (`*.run.cloud`).** Only while a thread runs a Run Cloud simulator or
  emulator. The app frames its live view from that viewer's own host, one name deep under `run.cloud`
  (`ios-prod-20.run.cloud`), at a signed address, and never `run.cloud` itself. It is watch-only until
  you press **Take over**, as a cloud browser's is. Your screen loads the viewer itself.
- **A cloud sandbox's screen.** Only while a thread runs one, with a sandbox provider you set up whose
  sandboxes have screens (instabox.sh), and only on a hub told to offer them. A thread that names no sandbox
  is made one, without asking you unless its approvals ask first: it lives 75 minutes at most, and the hub
  destroys it with the screen, never keeping it past that. Were the hub not there to, instabox.sh stops it at
  that time, its files kept, and the hub destroys it once it is back. A custom plugin's is always asked. The hub asks the provider,
  through its plugin, to start the screen and to do each thing the thread asks on it, and gets its pictures
  back. You watch it over VNC through your hub: the hub opens one WebSocket to the address the plugin names,
  with that provider's key put in by the hub, and passes the bytes on. It opens it to a public `wss://`
  address alone, resolved once and checked, never to your own network, and follows no redirect; your browser
  is never given the key or the address. Where a provider has only a viewer of its own, the app frames it from
  `https://dashboard.instabox.sh`, at a signed address the hub holds in memory alone: view-only until you
  press **Take over**, and ended as you hand it back.
- **Live Google documents (`docs.google.com`).** Only while you look at the live view of a Google Doc,
  Sheet or Slides deck linked as a deliverable. The app frames the document from
  `https://docs.google.com` (`/document/`, `/spreadsheets/` and `/presentation/` alone) in your own
  Google session, at an address it builds from the document's id, and sends no referrer. The app at
  `app.pill.link` frames none.
- **Model catalog.** To list an OpenCode account's models, the hub reads the public catalog at
  `models.dev` (`https://models.dev/api.json`) at most every 15 minutes, with no token, no org and
  nothing of the account, only OpenCode's user agent. Where the hub offers the model picker for API
  providers (`provider_model_picker`), it reads the same catalog, at most every 15 minutes, once an
  API provider has listed its models, to fill in what that list leaves out (a model's name, context
  window and what it can do), and when you search for a model that provider does not list. That read
  is one plain request for the whole catalog, with no user agent, no key, and nothing of the provider
  or of what you typed: the search runs on the hub's own copy. `PILL_MODELS_DEV_URL` points both at
  another HTTPS address (or one on the hub's own machine) instead.
- **Usage and limits.** For accounts you connect, the hub and the node read usage and limits from
  that provider (Anthropic, OpenAI and ChatGPT, Google, OpenCode, Cursor, xAI, Nous, Codeium and
  the others you add).
- **GitHub.** Your repositories, pull requests and plugin releases are read from `github.com` and
  `api.github.com`, and a plugin's release files from `objects.githubusercontent.com`.
- **Branch handoffs.** When a thread fetches a branch another thread published (`branch_fetch`) into
  a checkout that lacks the branch's base (a shallow one, or a full one behind it), or a project's
  thread pushes a published branch (`branch_push`), the hub fetches that repository from its forge
  into a bare cache only the hub's user reads (`<data>/git-handoffs/cache/<project>/<hash>.git`).
  It reaches only an address among the project's own repositories, over `https` with redirects off,
  never the address a thread's checkout reports. `branch_push` then pushes to that repository with
  the project's Git account: a fast-forward, or, with `force_with_lease`, a replace of a rewritten
  branch that the repository itself refuses unless the branch is still at the commit named (never
  a bare force). `branch_delete` deletes a branch, or a batch of up to 50, leased the same way to
  the commit each is at. Neither ever replaces or deletes `main`, a release branch or the
  repository's default branch, whoever asks. The project's Hive pushes to any branch, unless it
  carries a live routine's provenance (a routine's turn began or turns it), which holds it to what
  every other thread of the project that writes may push: a `wip/<slug>` branch (one lowercase
  segment) or another branch it makes itself, never one already on the repository from elsewhere
  nor a protected, release or tag name, and never over a branch another line of work pushed (the
  hub keeps a ledger of its pushes in `<data>/git_handoffs.sqlite3`, and who may continue one is
  read from the record: the same thread, the thread that started it, or work on an item it
  holds). Such a thread replaces or deletes only a branch its own line of work last pushed through
  the hub, at that push's commit or one built on it. A branch deleted through the hub is kept in
  the ledger as deleted, and so is one the hub sees is gone from the repository: when a deletion
  finds it already absent, or when a listing of the repository's branches (`git_remote_refs`) no
  longer has it. So a branch someone else makes again under that name is never replaced or
  deleted by the line of work that pushed the old one. `git_remote_refs` lists the repository's
  branches and tags, and `git_fetch` brings one, or a commit named by its full 40-hex id
  (`commit`), into a thread's checkout, bundled from the same cache (a thread that only reads may
  use both). A commit is given only if the forge serves it when asked, and lands, unless the
  caller names another ref, on `refs/pill/handoffs/commits/<its first 12 hex>`, which says nothing
  of a branch or tag. The forge may serve by its id a commit that none of the repository's
  branches or tags has: GitHub, for one, may serve one from a fork or a pull request in the
  repository's network. The hub does not check for that or warn of it. What bounds it is that the
  caller must give the exact id and that the commit lands by default on that neutral ref: having
  fetched a commit is no sign that it was ever merged or reviewed. Only the Hive pushes a tag
  (never over one the repository has) or deletes one (leased), through `git_tag`. A thread that
  only reads, a contact's conversation, a thread a workspace routine holds, a routine's own thread
  (and any thread started under it), a thread on a routine's own turn, and any thread carrying
  provenance from a routine in test mode push nothing.
  For a repository whose project sets `no_ai_attribution`, a push (to any branch, by
  anyone) whose own commits carry an AI commit trailer or an AI tool as author or committer is
  refused before anything is sent, naming each; nothing is pushed or kept and no commit changes. The account's key reaches Git on the hub alone, through a one-shot
  askpass for that forge's address, and is removed when Git is done; any left over by a hub that
  stopped midway is removed when the hub starts. Sandboxes and nodes never hold it: they are sent
  bundles and packs, never credentials. Published bundles are kept under `<data>/git-handoffs/` for
  up to 14 days (evicted sooner once they exceed 8 GiB for published bundles, or 4 GiB for automatic
  sandbox checkpoints; neither kind makes room for the other).

  These rules (which branches a thread may push, what a routine's provenance holds it to, the leases
  and `no_ai_attribution`) hold the hub's own Git tools alone: `branch_push`, `branch_delete` and
  `git_tag`. The GitHub integration (`integration_exec` running `gh`) is a separate boundary. What it
  may do is decided by the access level you give the project (`Read-only`, `Standard` or `Admin`, or
  an Allow once for one thread), never above the profile's own level, and by GitHub's own branch
  protection. (A manifest's `runtime.proxy_max_tier` also caps calls from another machine or a
  sandbox; GitHub's sets none.) With write access (`Standard` or `Admin`), any thread the grant
  covers can move, merge or delete branches through GitHub's API (`gh api`, `gh pr merge`,
  `gh repo sync --force`), `main` included, with none of the checks above. That includes workers,
  threads a routine starts (one in test mode too) and threads that only read; a contact's
  conversation is never given an integration. A routine's gate can also call `gh` itself, with no
  thread, up to the level its project (or Home) is given. Where those writes should be blocked, give
  the project `Read-only`, or protect the branches on GitHub with rules the connected account cannot
  bypass or change.

  The same holds for the GitLab integration (`glab api`, `glab mr merge`) and the Forgejo one
  (`tea api`, `tea pulls merge`, from `Standard`, its highest level), with that forge's own branch
  protection. GitLab's manifest holds calls from another machine or a sandbox to `Read-only`, so its
  writes run only from the machine that keeps it.
- **Archives for cloud sandboxes.** Only with a sandbox provider you set up. What the hub puts into
  a sandbox (a job's folder, a repository's clone, `pill-node`) goes through the provider's plugin
  alone: over the provider's own `exec`, or whole where the plugin takes archives (`upload-tar`).
  For boat.dev, one larger than 1 MiB goes in parts of up to 4 MiB through boat.dev's own API, at the
  address its commands go to and with the same key: no other address is asked for or sent to, and the
  sandbox needs to be open to nothing.
- **Sandbox repository seeding.** When a project's thread gets a fresh cloud sandbox, the hub
  clones each of the project's repositories from its forge, over `https` alone with redirects off,
  shallow and bare, into a folder of its own under `<data>/seeding/` that only the hub's user reads
  (`0700`), and sends the sandbox a tarball of that clone. The project's Git account's key goes
  only to a repository on that account's own forge. It reaches Git on the hub alone, through a
  one-shot askpass that answers only that forge's address and reads the key from a `0600` file
  written in the clone's folder just before each Git run and removed when Git is done; that folder
  is removed once the clone is sent, and emptied of any left over when the hub starts. The clone
  may be sent compressed (zstd or gzip). Where the sandbox's disk came with a checkout the hub
  seeded before, untouched since, and at another commit, the sandbox is sent a Git bundle of what
  the forge's `HEAD` has that this commit does not, in place of the whole clone, and never the key.
  The commit is the one the sandbox says it has, taken as a commit id alone. Where the hub does not
  have it already, it asks that forge for it, the same way and with the same key, and a forge that
  refuses it drops nothing cached. A checkout of a repository the forge refuses now, which the disk
  came with, is taken out of the sandbox before the thread starts.
  A bare mirror of the repository, never its key, is also kept in a seed cache beside that folder
  (`<data>/seeding-cache/`: it and each mirror's folder `0700`), named by a SHA-256 of the
  repository's address and the key it was cloned with (or none), so it is never used for another key,
  nor for none but while that key's own machine is away (below). When the forge's `HEAD` moves on,
  only what is new is fetched into it, with the key given to Git as for a clone: the mirror's own Git
  config never holds it. It is sent from again
  while the forge's `HEAD` is the same, and for up to 24 hours while the forge fails for a
  while; a refusal is never answered from the cache and drops what it held.
  Where the key is one a machine is asked for (a CLI account's, a forge profile's) and that machine
  is away, does not answer in time or was not asked for want of time, there is no key to ask the
  forge with: what that same key cloned is then sent with no check at the forge, so access taken
  away at the forge meanwhile is not seen until the machine is back or the 24 hours are over. It is
  found by a note beside the mirrors (`<name>.whose`, `0600`), written only once the forge took that
  key, which holds the mirror's name and never a key. The note's own name is a SHA-256 of the
  repository's address, the Git user, and the account or profile with its machine, login, host, tool
  and folder there, so one moved to another machine or login never finds what it reached before. Both
  the note and the mirror must be under 24 hours old. Only the hub's own word that it could not reach
  the machine counts, never what the machine, its tool or the forge said, with one exception: a forge
  profile's machine that refuses the ask because it is restarting for an update or stopping, in
  Pill's own fixed words, counts as away, as it never ran the ask. Either way it is only for a
  project that may use that account or profile, with every machine asked paired both before it was
  asked and after. A machine revoked, a sign-in gone or another's, or a key the forge refuses (401,
  403) drops the note, and the forge's refusal the mirror it refused; a key given by a machine
  revoked meanwhile is not used. All of it packed to send
  is kept beside it where a sandbox needed that (`0600`): its size and SHA-256
  are checked before it is sent, and one that does not match is dropped. A mirror Git finds broken
  is cloned afresh. None is kept past 7 days
  unused, nor past 4 GiB in all, checked as the hub starts and whenever it caches a clone (sparing
  any a seeding in progress holds). Neither folder goes into a hub snapshot
  (`pill-hub snapshot export`), and one an older hub made that carries either is taken without them.
- **Warm bases with a project's repositories.** Where a provider keeps warm bases (saved sandbox
  disks), the hub may save one with a project's repositories already checked out, so that project's
  next threads are sent only what changed. It is made in a sandbox of its own, isolated where the
  provider can, from the hub's own base, and that sandbox is always destroyed. A copy in it is never
  handed to a thread as it is: the forge is asked first, and one it refuses by then is not. While the
  machine that holds the project's key is away, the hub's own cached clone stands in for the forge's
  answer, as above and for no longer; with none, the forge is asked with no key. It holds
  the repositories at one commit each, their plain addresses, the skill bundles allowed for that
  project at that provider (workspace-wide ones included, capped at 16 MiB in all and 2 MiB each,
  packed), and no key and no person's name or email: before it is saved the hub checks that Git
  keeps none for them there, and one that does is not saved. A skill's own files are put in as they
  were given to Pill, and are not looked through for a key written in them.
  Which skills those are is read from the record for that project itself, never for the thread
  the base is made for, which may have moved. On every boot of a sandbox from such a base, before
  the thread's first turn there, the hub removes from its disk (the node's `skill_cache`) each
  skill that thread is not given by the record then: one switched off, deleted or narrowed since,
  and one kept from it by its own place, as under a thread of a sealed compartment or of another
  project. One that cannot be removed fails that sandbox, and no turn runs there. Where a skill
  removed is one the project itself is given no more, the hub also starts making another base
  without it, which takes this one's place. Until that, or until the base is deleted, a revoked
  skill's files stay at rest on the base's disk at the provider, where no thread is given them;
  nothing is made anew before the project's next thread starts from it.
  The disk is kept by that provider, as a stopped sandbox's is. The hub gives it only to
  threads of the same project, at the same provider, with the same repositories reached through the
  same accounts, by its own note of it (`<data>/sandbox-repo-bases.json`, which holds digests of
  these, never a key), never by its name or what the provider lists; never to a contact's
  conversation or a thread outside that project. It is deleted once a newer one takes its place, no
  thread has started from it for 7 days, it is among the longest unused past 8 at a provider, the
  hub's own base is replaced, or the provider is removed. One that could not be deleted is tried
  again; at a provider removed, for a day, and not once the hub has restarted, after which the hub's
  log names what may be left there.
- **Dictation.** A local speech model is downloaded from `huggingface.co` only when you ask for
  one. The program that runs it, when the hub's machine has none, is an official release
  downloaded from `github.com` (`k2-fsa/sherpa-onnx` for Parakeet, `ggml-org/whisper.cpp` for
  Whisper), redirected to GitHub's release file hosts (`release-assets.githubusercontent.com`,
  `objects.githubusercontent.com`). The hub fetches it when you download or install a local model,
  when you choose an installed local model, and as it starts when the local model in use has
  none. For Parakeet it also fetches sherpa-onnx's library from the same release, to keep the model
  loaded between recordings. That library runs in a program of its own, `pill-dictation-worker`,
  which the hub starts and talks to over pipes, and which has none of the hub's keys or data. On
  macOS it is the only Pill program allowed to load a library that Pill's own team did not sign, so
  it loads only the two files whose SHA-256 is built into it, checked just before they are loaded.
  That does not keep out a program already running as you that swaps a file in the moment between.
  `pill-hub` keeps macOS's library validation. Each release file is pinned in the hub by its SHA-256 and size, checked before
  anything is taken out of it, and only the named files are kept, under the hub's folder. `ffmpeg`, which
  turns voice notes that are not WAV (CAF, Ogg, M4A) into WAV for a local model or chat audio, is
  the machine's own when it is on the `PATH`; when it is not, the hub downloads a pinned static
  build (`ffmpeg` and `ffprobe` alone) from `github.com` (`motrixapp/ffmpeg-static`, the same
  release file hosts): in the background as the hub starts and whenever dictation settings change
  while dictation is set up for a local model or chat audio, when you install a local model, and
  when a voice note that needs it arrives, or a recording that is not WAV and too long for one call
  of the cloud model you chose (over 15 MB, turned down by it as too long, or not answered in time),
  which is made WAV to be sent in parts. The same background download replaces the hub's own copy
  when a newer Pill pins a newer build (the old copy is used until the new one is in place, and
  kept if it fails). The hub also downloads that build, whether or not dictation is set up and even
  when the machine has an `ffmpeg` of its own (one before 7.1 cannot read an iPhone's photo whole),
  for a HEIC or HEIF picture that nothing on its machine can make a JPEG preview of: when you upload
  one, when a channel's message brings one, when you choose to see one held from an unknown sender,
  and when one kept without a preview is looked at. The picture itself is converted on the hub's
  machine and sent nowhere for it. The build's `.tar.gz` (Linux) or `.zip` (macOS) is
  pinned by SHA-256 and size and checked before it is opened; only those two plain files are
  taken out of it, never a link, and kept under the hub's folder. A WAV recording never fetches
  it. Cloud dictation sends audio to the service you pick (OpenRouter, OpenAI, Groq, Fireworks or
  your own address); a long recording goes to it in parts. While a recording comes in and is written
  down, one past its first MiB is kept in a file under the hub's folder
  (`dictation/streams/`, readable by the hub's user alone; at most 2 GiB for all recordings
  together), removed as soon as it is written down, cancelled or left; what a hub stopped part-way
  leaves there is removed as it next starts, and a move of the hub never carries it.
- **Channels.** Channels you add talk to that service: for iMessage, Sendblue (`api.sendblue.com`,
  and `cdn.sendblue.co` for media), Linq (`api.linqapp.com` and `*.linqapp.com`, and Amazon S3,
  `s3.amazonaws.com`, for media) or Photon (`api.photon.codes`, `spectrum.photon.codes`,
  `*.photon.codes` and `*.imsg.photon.codes`, and `*.amazonaws.com` and `storage.googleapis.com` for
  media); WhatsApp (`api.whatsapp.com`, and `lookaside.fbsbx.com` for media) and Telegram
  (`api.telegram.org`, media included).
- **Integrations' triggers.** Only for an integration you connected, and only while a routine you
  approved, a View that is open or a thread's live subscription waits on one of its triggers. A
  hosted MCP server is asked by the hub itself, at the address in its manifest and under its own
  sign-in: one tool the server marks as read-only, at the interval the manifest says. Any other runs
  on the machine that keeps the integration. Nothing listens for a call in.
- **Telegram sign-in.** Only when you connect the Telegram integration, the machine you keep it on
  signs in and runs it over MTProto straight to Telegram's own servers, never through one of
  Pill's; held in that machine's sandbox, it reaches only the address ranges Telegram publishes,
  through that machine's own local proxy (see "Integrations called from another machine"). Signing
  in by QR code or phone uses Pill's own Telegram app: its ID names the app to
  Telegram and gives us no way into an account. The session it gets is your whole account: it is
  kept on that machine alone (`0600`), and never sent to the hub, a screen or us. The phone number,
  code and password you type in Settings go through your hub to that machine and are kept nowhere.
  If you have an agent sign you in instead, the phone number and code you give it stay in that
  thread's transcript; an agent is never given the password.
- **The engine's edge.** The engine's edge features (the hosted model list, sync) are off until
  you set `ZERON_EDGE_URL`. The hosted model list is only ever read over HTTPS from `pill.dev`.
  pill-node gives its engine `PILL_ENGINE_FEED` as that address instead; unset, it is
  `127.0.0.1:9`, which goes nowhere.
- **The engine's release feed.** Read only from an address you set: `ZERON_RELEASES_URL`, the
  `releases_url` in a Windows install's `zeron-update.json`, or `ZERON_EDGE_URL` (its `/releases`).
  With none of them, there is no feed and nothing is fetched. It is reached over HTTPS alone, and
  its `manifest.json` counts only with a signature beside it (`manifest.json.sig`, SSH signature
  namespace `zeron-release`) by the release keys pinned in the build, as pill.dev's own releases
  have: a feed with no signature offers no update, and there is no fallback. Each file must match the
  SHA-256 the signed manifest gives it, is downloaded up to a size, and is unpacked by the updater
  itself into a folder of its own (no path or link out of it) before anything of it runs. What is
  signed also says its channel (`channel`), its number (`manifest_seq`) and when it ends
  (`expires_at`): a manifest of the other channel, a prerelease of any kind on the stable one, one
  past its end, and one from before the last a device took are each refused. So a feed held by
  someone else can hold a device back only until the newest manifest it has ends. An older release
  is installed over a newer one in one case alone: when you leave Beta for Stable yourself, and then
  only the stable feed's newest, unless its engine is older than the one your data was written by. A
  device that has taken no manifest yet, or one started without a data folder, has no number to
  compare and goes by the end alone.
- **Computer use.** The bundled `cua-driver` a node runs for computer use is started with its
  telemetry and update checks off (`DO_NOT_TRACK=1`, `CUA_DRIVER_RS_TELEMETRY_ENABLED=0`,
  `CUA_TELEMETRY_ENABLED=false`, `CUA_TELEMETRY=0`, `CUA_DRIVER_RS_UPDATE_CHECK=false`), with
  its computer history and telemetry files in a folder of its own under the node's
  (`CUA_DRIVER_RS_HOME`, `CUA_DRIVER_TELEMETRY_HOME`), and with none of the node's environment
  but what a process needs (its path, user, shell, temporary folder, language, display and
  desktop session). The driver reads its configuration file from `~/.cua-driver/config.json`,
  which the person's own CuaDriver shares: no agent is offered the tool that writes it
  (`set_config`), nor the tools that install software or check for updates
  (`install_extension`, `install_ffmpeg`, `check_for_update`), nor `list_sessions`. What an
  agent does with the apps it drives is the agent's. To report its OS permissions, a node reads
  them locally and contacts no one: on macOS it asks the system's privacy settings and tries to
  open a file macOS keeps from apps without Full Disk Access, never changing it; on Linux it asks
  the desktop's portal over the session bus. Its own periodic looks never start another app; only
  a check you ask for may start System Events in the background, to read Automation. It opens
  System Settings, or raises the system's own question, only when you press for it.
- **Engine sign-in (WorkOS).** Off in pill-node: its engine runs local only, with no WorkOS client,
  and refuses to sign in. The stand-alone engine CLI under `crates/` calls `api.workos.com` only if
  you run its sign-in.

If you find a call that isn't on this list, that's a bug. Please report it.

## How screens reach your hub

A paired screen can know several ways to its hub: this machine, your local network, your tailnet,
an address of your own, and the pill.link relay. It tries
the best one first and moves to a better one when it answers. It only uses the ways you added: it
dials nothing you did not ask for.

- **No token in the clear.** On your local network, on any way to another machine you typed in
  yourself, and on any plain `ws://` way to another machine, a screen talks to the hub only through
  the same end-to-end encryption as the relay (X25519 key exchange, the hub's Ed25519 signature,
  ChaCha20-Poly1305), straight on the hub's own port (`/e2e`). The screen checks the hub's Ed25519
  key against the one it learned over a way it already trusted (its pairing, TLS, or the tailnet)
  before it sends anything of its own. A machine on the network that pretends to be the hub can't
  answer, and anyone watching the network sees only ciphertext. With no key learned yet, a screen
  doesn't use the way at all.
- **Pairing links never go over the local network.** The hub refuses to make one: a pairing link is
  plain http there, and the pairing answer is the device's own token.
- **Which hub.** A way to another machine you typed in is proved only through `/e2e`, as above,
  never by its `/pill.json` alone (whose `hpk_` key any host can copy). Before a screen sends its
  token down any other way that is new to it (an `https://` way the hub listed, or this machine), it
  asks that address's `/pill.json` which hub answers there and refuses one that names another hub. A
  redirect is never followed. If the hub it was paired with starts saying another key, the screen
  stops and asks you to pair again or trust the new key. It doesn't retry quietly.
- **What any web page can read.** `/pill.json` and `/healthz` answer any origin (CORS
  `access-control-allow-origin: *`, never with credentials), so app.pill.link and the screens can
  check a hub from where they were loaded. `/pill.json` says where the feed is, the hub's `hpk_` key,
  and, only while you keep the relay on, its relay key. Where the hub offers the app in Chinese it says
  that too (`"i18n_chinese": true`), for a screen not paired yet. The keys are public, not secrets, but
  they are a stable ID for your hub: a website you visit from a machine that can reach your hub
  (this machine, or one on your local network) could read them and tell your hub apart from others.
  `/healthz` says whether the hub is healthy, its phase, its version and, when the web app it serves
  is stamped with one, the version that app was built as (`app_version`).
- **Which pages may open a line.** A browser says which site a page is from when it opens a WebSocket, and
  the hub refuses (`403`) any site but the app's own (`app.pill.link`, `pill.link`, `secrets.pill.link`, the
  desktop and phone apps), a page on this machine, and the hub's own addresses: the one the page dialed
  (as a proxy in front says it too, in `X-Forwarded-Host`), and those in **Settings** (your own address, the
  tailnet's, the local network's). A program that isn't a browser says no site and is weighed by its token
  alone, as ever. A machine's line (`PILL_HUB_NODES`) is never a page's: one that says any site is refused.
- **Before the hub knows who is there.** A connection that hasn't shown a paired device's token, or a
  paired machine's key, takes one of a bounded number of places, counted by address, before anything is
  spent on it. With none free, the one that has been there longest without saying who it is gives its place
  up, so nobody who only holds connections open keeps you out. It has a few seconds to say who it is (less
  if its address holds more places than a newcomer's, so a few addresses that dial again and again don't
  keep you out either), and is read no further than a hello (64 KiB for a machine). Made-up pairing links, join tokens and secret form
  links are counted and told to wait past a bound; one that is good is never kept out by them.
- **Files over plain HTTP, by ticket.** A screen that reaches the hub on this machine or over your
  tailnet reads a file's raw bytes at `/files/stream/<ticket>` (with byte ranges, so videos seek and
  downloads aren't held in the page's memory). That address answers only a peer on this machine (a
  screen here, or a TLS proxy here such as `tailscale serve`) or on the tailnet (WireGuard, so
  encrypted on the way), which the hub tells by the interface the connection came in on: an internet
  provider may give its customers the same `100.64.0.0/10` addresses, in the clear. Any other peer, the local network included, is told it isn't there,
  before any ticket is looked up, so a ticket and a file are never sent in the clear over the
  local network. No device token is ever put in a URL. Only you can ask for a ticket, over your own
  signed-in line (`files.stream_ticket`; never a thread's tool), and the hub decides then whether
  you may read that file, with the same checks as reading it over the line. A ticket is 256 random
  bits that name one file, and is never logged. A new request needs a live ticket: one used in the
  last 2 minutes, and never more than 15 minutes after it was made. A transfer that started in
  time runs to its end. The answer is readable from any origin, without credentials, so whoever
  holds a live ticket can read that one file. Every answer, errors included, is `private,
  no-store`, `nosniff`, `no-referrer` and sandboxed (`default-src 'none'; sandbox`). HTML, SVG, XML
  and script files are always sent as downloads, never shown.
- **A cloud sandbox's screen, by ticket.** A screen is watched by VNC in a WebSocket at
  `/api/integration-sessions/<id>/vnc`, under the same rules as a file's bytes: in the clear, only from this
  machine or your tailnet; from anywhere else, only inside an end-to-end encrypted stream. Only the
  workspace's owner can ask for a ticket, over their own signed-in line
  (`integration_session.vnc_ticket`; never a thread's tool), for a screen of a thread they see. It is 256
  random bits, opens one connection to that one screen within 30 seconds, is sent as a WebSocket
  subprotocol rather than in the address, and is never logged. Whoever holds it is weighed again as it is
  used. The connection ends with the screen, and every one ends when any device's access is revoked.
- **The local network is yours to open.** The hub offers a local-network address only when you set
  its clients' address beyond this machine (`PILL_HUB_CLIENTS=0.0.0.0:<port>`). Turning `lan` off in
  the connection settings stops offering it to screens; the hub still listens where you told it to.
- **The relay.** While you keep it on, the hub keeps one outbound connection to `pill.link` (or the
  relay you name). What passes between your devices and your hub is end-to-end encrypted, so the
  relay sees only ciphertext. The exceptions are links made for someone without Pill to open:
  temporary download links and public card links go over HTTPS through the relay, which could read
  them (see "Download links" and "Public card links" above).
- **Your pill-router.** While you keep a pill-router connected and on, the hub asks it, at the
  address you gave and with its key where you gave one, what it can do (every five minutes) and,
  every minute, about the provider's ids of the answers your harnesses' own transcripts name from
  the last two hours: through its read-only MCP tool `diagnostics_cache_recent` (`POST /mcp`), or,
  where it refuses that or has none, its `GET /api/diagnostics/cache-recent` readout. Of that
  readout and of the `x-pill-router-*` headers on answers through the gateway, the gateway's
  request log keeps only hashes of a fixed shape and one-word names, and the usage store only those
  hashes and the names of its fixed sets (a route's reason, a transport, a prefix match); never
  text of a request, and anything else is dropped. A redirect is never followed.
  Where it says it serves Sound (off there by default), a thread of work's call of one of five Sound
  tools goes to it as well, with that call's own arguments (a prompt, a script to speak), and the
  finished file is fetched from it, at that same address alone, and kept by the hub. A contact's
  conversation never has them.

## Trust, approvals and containment

An agent in a thread can change most settings through the same tools you use. The record, not the
agent, decides whether a call applies at once or raises an ask in your Inbox. (A `job_start` sent with
`if_allowed: true` is refused instead, with no ask, wherever your approval would be needed.) Four things
decide it.

**1. Your direct word.** A thread applies one of your settings itself only while its turn runs on your
own message, or on the same request carried on (a helper it started, a peer's answer to it, your yes to
its ask). A routine, a timer, another agent's message or a contact's conversation never carries it:
such a turn asks. One of them steering into a turn of yours ends your word there too, until you say it
again. What only your own turn may do is held to the same: changing a decision of yours, opening a
public card because you asked for it, or applying a setting of the thread's own project. Your own turn
is one that started on a message of yours. One the hub started (to go on with a message put back, say,
or on a helper's answer), or another member did, is not, even once you steer into it: it applies
settings on your word from there, as any turn that carries it does, but changes no decision of yours
and opens no public card because you asked. A thread in an Isolated VM, on an Agent-Managed server or
in a cloud sandbox passes your word down only to a thread kept at least as strictly as itself.

A thread lets go of your word at once when it is moved to where approvals ask less, or set to run where
it is less strictly kept: by its own target, its role's, its project's or the workspace's, its pinned
place, a handoff, a task's place, or a move to a project that its Agent-Managed server doesn't serve.
That covers the rest of its running turn, and a turn that goes on from it after a crash, also when that
one first waits for a resource. It lasts until you write to the thread again:

- A message of yours that no turn has taken yet counts as writing to it again, even one you sent before
  the move: the turn that takes it acts on your word where the thread runs by then. Cancel a waiting
  message you don't mean for there.
- A message that the turn which let go had already taken doesn't. Put back in the queue because that
  turn failed, was parked or was stopped, or because the turn going on from it was dropped, it carries
  none of your word when a turn takes it again, unless you reword it yourself as it waits.
- A steer of yours into the running turn does, and so does your answer to something it asks you while it
  runs, unless it is a no. The message that turn took then keeps your word if it is put back. Taking such
  an answer back lets go of your word again, for the rest of that turn and for that message.
- A message put back from a turn that never let go keeps your word. If the thread was moved between
  turns, with none running, it acts on it where the thread runs by then, as any waiting message does.

**2. The approvals setting.** Each role's own, else the workspace's (**System → Approvals**). Your
direct word applies a setting only under *Accept everything*. Under any stricter level, each of
your settings a thread sends is asked, even on a turn you started. No thread lowers approvals, or
lets a read-only role write, without your yes; it may tighten them.

**3. Where the thread runs** (under *Accept everything*):

| The thread runs | What your direct word applies |
|---|---|
| On your machine itself | Every setting you could change, short of the floor below. |
| In an Isolated VM, or on an Agent-Managed server | Its own project's ordinary settings. Whatever touches a machine (routines, plugins, skills, MCP servers, harnesses, updates, places), widens access, changes who decides (its project's gates, a pinned wiki page) or where a project's or role's threads run, or reaches the workspace or another project is asked. |
| In a cloud sandbox | Settings that touch no machine. Whatever runs on a machine, sets one up or opens one to more work applies only if the thread itself reaches every machine it touches and each has **remote commands** on; else it is asked. The workspace's, a project's or a role's target (where their threads run) is always asked. A pinned wiki page of its own project's applies; another project's or a contact's is asked. |

A scope never lends reach: a routine made for the workspace, or for another project, is weighed by
the machines it could run on, as the thread that makes it reaches them. If no machine is known, or
none is in reach, it is asked. So from a cloud sandbox, running anything on a machine takes both: the
thread reaches that machine, and remote commands are on there (set for each machine in **Places**).
A thread in an Isolated VM can't start a command on a machine at all, nor add, change or test a
connection, nor ask for a folder there: those are refused, not asked. A thread on an Agent-Managed
server runs its own commands on that server; one that names a machine, or runs for another thread on
one, is asked. A helper it starts runs on that server too, whatever machine its role names, and is held
the same.

A script of a View that a thread in an Isolated VM, on an Agent-Managed server or in a cloud sandbox
publishes runs on one of your machines only once the machine's owner approves it, once, in the View. That
holds on your direct word too, and with remote commands on. A plain script that such a thread publishes to
run where it runs itself, in its own cloud sandbox or on its own server, stays inside it and needs no
machine's approval. One there that runs on a schedule, or is given a secret or a sign-in, needs your direct
word or your approval.

Your approval is to the script you were shown: its text, its machine, its secrets and sign-ins, and its
schedule. If the View is published again with any of them changed before your approval reaches the hub, the
hub refuses it and you are asked to look again. An approval pressed while your device is offline is held in
memory only, never kept to be sent after the app is reopened. An app from before this says nothing of what
it showed, so the hub refuses its approvals until it is updated.

A thread is held as strictly as the stricter of where it runs next and where it still lives, so one set
to leave its server or sandbox is held as there until a turn of it runs elsewhere.

A turn placed in an Isolated VM or a cloud sandbox is held as there to its end too, wherever its thread
is set to run meanwhile. A View's action on one of your machines is a program there: no thread in an
Isolated VM, on an Agent-Managed server or in a cloud sandbox runs one or has one checked, approved or not,
nor does a helper working beside such a thread. Those are refused, not asked. A thread in a cloud sandbox
of its own may run and check an approved action that runs in that same sandbox, and no other. One in a
sandbox of a provider's pool, which joins as a machine with its own row, runs and checks none, there
either. You still can run any, and so can a thread on your machine itself, where its work reaches the
machine.

A refresh that waits for its machine or sandbox to be back is held again as it goes, after a restart of
the hub too: only the same script, in the same place, and only for someone who asked for it and may still
run it there. Otherwise it is let go.

**4. The floor.** Always asked, wherever the thread runs and whatever you told it: standing
approvals (added, changed or replaced), join tokens and pairing, moving the hub, a machine's remote
commands, keys and the addresses they are sent to, custom sandbox plugins, the walls of sealed
compartments, folder access, and a folder more for a thread or a project to use. The owner's
assistant can't answer an ask that adds, changes or replaces a standing approval, or one about
folders, for you. It can still answer *Always* on an ordinary gate's ask it may answer for you, which
makes a standing approval for that gate.

One kind of machine joins without an ask: a server made for a thread through an integration, where
you set **Agent-managed sandboxes** to **Auto-allow** on that integration's profile
(`allow_agent_managed_nodes`; **Ask first** otherwise) and gave the thread's work that profile. It
runs in its own trust tier, with no reach into your local files or local-only integrations, and your
direct word there applies only what it would from an Isolated VM (the table above). Pairing
any other machine is asked.

What this does not do: a thread on your machine itself runs as your user, so these checks hold what
Pill's tools do, not what a shell there can. Use an Isolated VM or a cloud sandbox for work you
don't trust with your machines.

## Web pages a View opens

A View runs in a sandboxed frame with no network, so it cannot send what it reads anywhere. Opening a web page
is a way round that, as an address carries whatever the View puts in it. On a hub that offers it
(`view_open_links`, off unless the hub is told to), a View may ask Pill to open one, held to this:

- **Your press.** One page for each press or key inside the View itself, never on its own, never for a key held down,
  and never for a press on Pill's own bars or sheets. A View cannot make a press, or make one count twice.
- **`https` alone**, with no name or password in the address, 2,000 characters at most.
- **Never Pill's own addresses.** `pill.link` and every name under it, the address this page is at, and each address or
  relay this device knows its hub by are refused, as such a page may pair a device or act as it opens.
- **You are asked first.** `Open <site>?`, with the whole address and the site as it is really spelled (`xn--…` for one
  in another script). The answers wait until nothing has been pressed for half a second, so a run of quick taps a View
  asked for never lands on them. `Open` is for once.
- **`Always from this view`** is kept on that device, for you, that View and that site, where no View can read or write
  it. It lasts only while the same author publishes the View: a version by anyone else, a thread or a person, and you are
  asked again. **About this view** lists each site, with **Remove**, and signing the device out forgets them all. It is not
  offered for an IP address or `localhost`, for an author the hub does not know, or for an earlier version you look at. Nor
  is it in Safari, on an iPhone or on an iPad, where a browser opens a page only from a press on Pill itself: there you are
  asked each time.

It opens in your own browser, with no link back to Pill (`noopener`, `noreferrer`). Pill itself sends nothing.

## Other sites inside the desktop app

The desktop app shows the hub's page in the system's own web view. A few sites are framed inside that
page (a cloud browser's or a simulator's live view, a Google document: see above), and what they run
there is not Pill's. What holds them:

- **Which sites.** The hub's content policy (`frame-src`) names them, and no other is loaded. The page
  says the same list itself, which is what holds it in the iPhone, iPad and Android apps. Each frame
  is sandboxed and cannot move Pill's own window. On macOS and Linux the app also refuses a frame any
  plain `http` address but the hub's own, so a framed site cannot use its frame to reach what else
  answers plain `http` on your computer or your network. `https` is not refused this way. `frame-src`
  holds Pill's own frames to the sites it names, but not what a framed site frames in turn: that could
  be an `https` page on your network, if your computer trusts its certificate.
- **Your browser and mail.** On macOS and Linux a framed site opens a link outside Pill only as you press
  something, and three at once at most, then one a second. Windows does not tell Pill whether you
  pressed, so there that limit alone holds a frame allowed to open windows (one you took over, or a
  Google document). Pill's own links are counted apart, so a framed site cannot use them up. On Linux a
  link you press in a frame opens in your browser; on macOS it opens in the frame. On macOS only the
  mouse's press counts, so inside a frame a mail link, or one for a new window, does not open from the
  keyboard or VoiceOver, nor when the site's own script clicks it after your press: the system's web view
  does not tell those from a click nobody made.
- **Pill's own commands.** The app's page may ask the desktop app for a few things (a notification, a
  file shown in its folder, a link opened). Each takes a key made anew each time Pill starts. On macOS
  and Linux the web view hands it to the page itself and never to a frame. On macOS the asking frame's
  own address is checked besides; on Linux WebKitGTK does not say which frame asked, so there the key
  alone keeps a framed site out. On Windows WebView2 runs the script that carries the key in every
  frame, so there the asking frame's address keeps a framed site out instead: the web view puts it on
  each request (`Origin`), and only the hub's own may run Pill's commands. The other way to ask, a
  message to the app (`WebMessageReceived`), is heard from the page itself and from no frame.

## Folder access

Which folders agents' file tools read and write on your machines is yours to set: for every machine,
for one, for a project, and for a project on one machine, the most specific first. *All folders* is
the default. Under *Fine-grained* a thread uses only the folders its project sends with its work,
those you allowed it, the folder it was given to work in and its own; anywhere else it sees folder
names alone, so it can ask for one. The machine checks where a path truly leads, links followed. A
machine whose pill.dev is from before this reads, searches, changes and shows nothing for such a
thread, and lists only those folders, until it is updated. What it finds by name, or says is recent,
the hub holds to the folders itself. Keys, logins and Pill's own state stay closed under either.

It holds Pill's file tools, the folders sandbox jobs take and the files deliverables name, not a
shell: a thread that runs on your machine itself reads what your user can there. A job that would take
any other folder asks you, never your assistant. Its folder is checked again right before it is sent,
so one still waiting when you narrow access stays on your machine, unless you let it out yourself.

## Sign-ins already on your machine

Opening the Connect sheet of AWS, GitHub, Cloudflare, Google Cloud, Vercel, Fly.io, Railway, Netlify,
Heroku or PlanetScale has the machine you pick read the file that tool's own CLI keeps its sign-in in, to
offer **Use existing sign-in**. For Tailscale it runs `tailscale status`, and for Dia it looks for the app.
Nothing is copied or sent anywhere until you press it. Then that machine makes a copy for the integration,
checks it with the service as any sign-in is checked, and keeps it only if it passes. Cancel while it is
checked and nothing is kept: a profile you were signing in again stays as it was. The hub and your screen
are told whether one was found and the account's name, never the secret, and no Keychain is read.

Some tools' sign-ins renew themselves with a token that works once. Two programs that share one sign each
other out, so Pill never offers or copies such a sign-in. That covers Cloudflare's and Vercel's usual
sign-ins and the one `railway login` gives now: sign in to those the usual way, and your own CLI's stays
yours alone.

## How a sign-in comes back to Pill

A provider ends a sign-in by sending your browser to an address with a one-time code in it. Whichever
way it comes back, your hub makes the exchange, and only for a sign-in it started: the code is of no
use without the PKCE verifier or the client secret your hub keeps, and the `state` must match. For
QuickBooks the hub has Pill's broker at `oauth.pill.dev` make it, which keeps that secret, unless
you use an Intuit app of your own.

- **To your hub.** Where a provider takes your hub's own address, the browser goes straight there.
- **To this machine.** Otherwise it goes to a loopback address (`http://127.0.0.1` or
  `http://localhost`), and Pill may listen there for that one sign-in: on the device you started it
  on, or on one of your own machines. It listens on `127.0.0.1` (and `[::1]`, which `localhost` may
  mean too), never on another address, takes only a request for the exact path with the sign-in's
  own `state`, compared in constant time, and closes with the first one, or as you cancel, or when
  the time is up. It makes no request of its own and logs nothing. The page it leaves takes the code
  off the browser's address bar, runs only that one script (held to its SHA-256 by the page's content
  security policy), and is sent with `Cache-Control: no-store` and `Referrer-Policy: no-referrer`.
- **To `app.pill.link/oauth/callback`.** A fixed page with nothing of ours behind it. Its host,
  Cloudflare, is sent the address your browser asks for, and so the one-time code and `state`. We keep
  neither, and neither can be redeemed there. The page takes them off the address bar, hands them to
  Pill's own tabs in that browser and to no other site, and asks for nothing: its policy lets it run
  that one script and make no connection.

## The Terminal, and a machine's clipboard

A terminal is a real shell on one of your machines, for the workspace's owner alone, and typed in only
while that machine's **remote commands** are on.

- **Get clipboard** reads the text on that machine's clipboard, only as you press it. The hub asks for the
  owner alone; the machine refuses while its remote commands are off, and a cloud sandbox has none to
  give. The machine's own tool is started by its arguments with no shell (`pbpaste`; `wl-paste`, `xclip`
  or `xsel`; `Get-Clipboard`), killed after 3 seconds, and more than 1 MiB is refused whole.
- What was on it goes to the device that asked and is kept nowhere on the way: not in the record, not in
  a log. The screen says how much was copied, never what.
- **Nothing a program prints can ask for a clipboard.** A program may put text on this device's (OSC 52),
  only from the terminal on screen that the keyboard is in; its question for what is there is answered by
  nobody, and a copy in output drawn again is not made again. In the phone apps both kinds of copy stay on
  this device: iOS keeps them off your other ones, and Android 13 and later never shows them.

## Looking for past sessions

To offer your past sessions to Memory, a machine's node counts the files in each harness's own folder
of sessions, by name, size and time. Where a hub offers `onboarding_memory_import` (on in Redpill
builds, off in public ones), it also looks for sessions kept elsewhere: Codex's archive, Antigravity's
second folder, other homes beside a harness's own (`~/.claude-work`), those `CLAUDE_CONFIG_DIR`,
`CODEX_HOME` and `PI_CODING_AGENT_DIR` name, and those Orca keeps or T3 Code's settings name. For that
it reads the names of session files in those folders, whether the folders of T3 Code, Orca, Paradev and
Conductor are there, and T3 Code's `settings.json`. That file can hold keys: only the homes it names
for Codex and Claude Code are taken from it (`homePath`, and `CODEX_HOME` or `CLAUDE_CONFIG_DIR` where
not marked sensitive), and nothing in it is logged. The hub is sent each folder's path, how many
sessions it holds, their size and the newest's time, and the apps' names.

A look opens no session and no other app's database, writes nothing outside Pill's own folder, and
passes over anything in your Documents, Desktop, Downloads and Library (but those apps' folders), and on
a Mac anything on a disk under `/Volumes`, links followed: the places macOS would ask you about. On
Windows it never opens a `\\server` network path. A disk or network share mounted anywhere else (a
drive letter, `/mnt`) is looked at like any other folder where one of those settings, variables or links
leads to it. No session is read until you import its folder.

## Integrations called on the machine that keeps them

A thread on the machine that keeps an integration runs its program as you would: not held in a
sandbox, though apart from your own settings (each profile has its own config, data and temporary
folders, and its own `HOME` on Linux). It starts in an empty folder, as a program reads what it finds
where it starts. Two things of the machine's own are given to a few Pill has checked:

- **The thread's folder.** The tools that work on files (Bruno, FFmpeg, MediaInfo, MLflow, Pandoc,
  pdfcpu, qpdf, samtools, Tesseract, Typst) start in the thread's own folder, or in one inside it that
  the call names. The machine follows its links and refuses one that leads anywhere else, or into the
  folder Pill keeps integrations in. A thread that only reads is never given it, and a plugin you add
  yourself cannot ask for it.
- **Your kubeconfig.** On Linux, `kubectl` and Helm read the one `KUBECONFIG` names where the node has
  it, else `~/.kube/config`; on macOS, `~/.kube/config`, as `HOME` is yours there. No other integration is told of it, and no manifest can ask.

## MCP servers run on a turn's own machine

An integration that is an MCP server a machine starts itself (`stdio_mcp`) is run by the turn's own
machine where the thread's access is `Standard` or `Admin` and the machine keeps it. Its calls then
never pass the hub, so the hub cannot hold one back. Where the hub must hold each call (`Read-only`, and
whatever else it alone keeps a thread to), the calls go through the hub instead.

Access that comes down while a turn runs holds for that turn too. When it is lowered to a level the hub
must hold, taken away, or runs out, or the thread is moved to where it may not use the server, the hub
tells the machine to close it: its process is ended, and the turn can't call it again. A server that is
still allowed, at the lower level, is given to the thread's next turn through the hub. A machine that is
away is told when it is back, before it is sent anything new.

A turn that is being started as the access comes down, or as its sign-in is found ended, is held to the
same. Once the turn's start has reached the machine, a close that arrives before the turn runs is kept
for it, and the hub sends the close again once the machine has answered for that turn.

**What is left.** Said plainly:

- A machine that never answered a turn's start is sent that start again, and does it once, maybe as it
  was first sent. The hub can't know which, so it closes every server the start was ever sent with to
  run there and is not now. If the machine never had the first one, its turn loses a server it rightly
  had through the hub, until the thread's next turn. The other way round, it would go on running one at
  a level you took back.
- A close is sent once over a connection that is up. One the connection took and then lost, as it broke,
  is not sent again: that server may go on until the thread's next turn.
- A hub that restarts while a turn runs forgets what the turn was given, so access lowered from then on
  may not close what it already runs until the thread's next turn.
- A close sent while the hub is still putting a turn's start together goes ahead of that start, and the
  machine, with no start yet to keep it for, drops it. The hub's second close alone ends the server
  then, so it may run for the moment between the turn's start and the machine's answer. This is so on
  any machine. One whose Pill is from before this keeps no early close at all, so there it is so of
  every close sent before the turn runs.
- What makes a thread read-only without changing its access to the integration (its role or routine made
  read-only, or a move to a Hive that only reads) does not close what its running turn has.

## Integrations called from another machine

An integration a machine keeps (a CLI signed in on it) may be called by a thread on another machine
or in a cloud sandbox, when its manifest or your switch on its connection allows it. The machine
that keeps it runs every such call held in its OS's own sandbox, and refuses it outright where it
cannot hold it there (it never runs one unconfined, and the hub says which machines can).

- **Its files.** It runs in an empty folder made for that call alone (MLflow, which keeps its store
  where it starts, in one such calls alone keep), with a second one beside it for what Pill points
  it at, so nothing the caller gives it is taken for a setting. It writes only those two, its
  profile's and a private temporary one, and reads none of pill's data, your home folder or other
  volumes. The
  temporary one (in `/var/tmp/pill-<your user id>`, yours alone) is never the one this machine's own
  runs of the profile use. It is part of Pill's own data as much as the profile is: no agent's file tools
  list, read, search or change anything in it, and no sandbox job takes it or writes there. No word
  of the caller's may name a path outside its folder.
- **The profile's folder, kept from it.** A tool run later on the machine itself, where nothing
  confines it, may load code, settings or templates from its profile's folder. So a call from
  elsewhere of a CLI with nothing to sign in to, or whose sign-in can be given to it by itself, gets
  empty folders of its own in place of it, its temporary one too, all gone with the call (but what
  such calls keep for each other, below). What its manifest points it at in the profile
  (`extra_dir_envs`, `file_envs`, `config_dir_env`, a config flag) is in those, laid out the same; a
  file Pill writes for it before each run (Figma Code
  Connect's `home/.env`) is written there too, and it is refused if its manifest would still lead it
  to the profile's. There are 90: actionlint, Adeu, Agent Browser, Alibaba Cloud, AppDrop,
  Australian Legislation, auto-editor, AWS, Azure, Baku (Blender), Beancount, Betterleaks, BioMCP,
  Bruno, CadQuery, Canada Federal Laws, CiteURL, Cloudflare, Comfy CLI, Conftest, Cosign, diff-pdf,
  Docker, DuckDB, EUR-Lex, European National Law, Excalidraw, FFmpeg, Figma Code Connect, Foundry,
  GitHub, GitLab, GLEIF, glTF Transform, Helm, Heroku, hledger, Hugging Face, ImageMagick, Japan
  e-Gov Laws, Jupyter, KiCad, Korea National Law, kubectl, Lean, Lighthouse, Linode, marimo,
  MediaInfo, MLflow, Mustang, NCBI Datasets, Netlify, NotesMD, OCRmyPDF, OPA, OpenBao, OpenColorIO,
  Opengrep, OpenTimelineIO, OpenTofu, OSV-Scanner, Pandoc, pdfcpu, Playwright, Prowler, qpdf,
  Quarto, Resend, samtools, Sanity, ScanCode, SeqKit, Shopify, Squawk, Tailscale, Taiwan Laws &
  Regulations, Tectonic, Tesseract, Trivy, Typst, UK Legislation, Uruguay IMPO, Vercel, VHS,
  whisper.cpp, Women Business and the Law, WordPress, YARA-X and zizmor. Most with a sign-in have it
  in the node's own secrets, outside that folder. Ten are given a copy of what you set up in the
  profile, never a program:
  Cosign its registry sign-ins (`config.json`), pdfcpu its settings, fonts and certificates (up to
  64 MiB), and GitHub, Heroku and Netlify the file they are signed in by (GitHub's `hosts.yml`,
  Heroku's netrc and account name, Netlify's `config.json`), which none of their calls renews, none
  of these ever copied back; and Azure, Cloudflare, GitLab, Shopify and Vercel the files they are
  signed in by, which their calls do renew. Of those five, what a call renewed is put back once it
  is over, whatever it ended with, and nothing else it wrote: the node takes from its copy the
  tokens of a sign-in the profile already has with a refresh token, never one that does not renew (a
  GitLab personal access token, a Cloudflare API token, a Vercel access token), never another GitLab
  host, store or Azure account, and never an emptied one, as a CLI leaves once a renewal is refused.
  So a call that has a renewable sign-in can still leave tokens of its own in its place: they are
  checked for their form and whose they say they are, not asked about. It does so under the
  profile's lock, only while the profile's file is still byte for byte what the call was given, and
  never in a profile removed since. Azure's subscriptions and Vercel's settings are never put back.
  Of calls renewing at the same moment the first put back stays, so one of the others may fail and
  have to be run again (and Cloudflare may end a sign-in renewed twice with one token: its
  AUDIT.md). So what a call from elsewhere keeps in one (an answer saved by `gh api --cache`) ends
  with it. Each is a plain file of the profile's own: a link on the way or in its place, a hard
  link, a folder where a file belongs, or a file where a folder does refuses the call. What earlier
  calls could have left in such a folder is moved out of every run's way once, as the node first
  starts with the tool on this list (and again once an
  update that did it is past its trial): whole, to `integrations/set-aside/<tool>-<id>` in the
  node's data, where no run looks. Of GitHub's, Heroku's, Netlify's and those five's the files they
  are signed in by stay, if they are plain ones. Heroku's and Netlify's stay as they were, not
  checked: they name no program to run and no server. GitHub's can name the server gh sends the
  token to (`api_host`), so it is written anew with its `github.com` users, their tokens and its Git
  protocol alone; one gh did not write, or with no token for `github.com` in it, is moved too, and
  you sign in to it again. So are those five's, each with its sign-in alone: no server, editor,
  command or update in it (GitLab's `api_host` and `custom_headers`, Vercel's `api`), and one its
  CLI did not write is moved. All else is moved, gh's and glab's aliases, gh's and az's extensions
  and Heroku's plugins among it. Where something in such a profile can't be moved, has a name
  Windows refuses (on Windows), or a folder holds more than 65,536 names, all of it is, and you sign
  in to it again; where the profile's own folder can't be (marked so on macOS, `chflags uchg`), all
  of that tool's profiles are. On Windows a file another program holds open is tried again for about
  half a second: one still held by then is tried again at the next start, and where access is still
  denied by then, all of that profile is moved. All of it is tried again at the next start too while
  a sign-in found on this machine, cut short, may still put a profile back as it was. One nobody can
  put back, as nothing says whose profile it kept (its record gone, or the same unreadable one at
  two starts), is moved whole to `integrations/set-aside/adopting-<id>` (with one more id after it
  where that is taken), named in the node's log and never deleted. So this machine's own
  runs of it start once from an empty profile too: add Helm's
  repositories and Docker's contexts again, sign in to Cosign's registries again, let Hugging Face
  download its models again and, but on macOS, where they are not in the profile, install
  Playwright's browsers and add NotesMD's vaults again. Only one with no file in it, nothing but the
  folders every run makes, is deleted. Any other is not, as you may have kept something there
  (DuckDB's persistent secrets, Quarto's publishing accounts, an hledger journal, a credential
  plugin's sign-in under that home folder): take back only what you know you made, and delete the
  rest. Removing the profile deletes its part of it too. Jupyter's is deleted instead, and what will
  not be deleted is moved to `integrations/left-behind`. Agent Browser's stays.
- **What calls from elsewhere keep for each other.** Of those, 20 would break, or download the same
  again each time, with nothing from one call to the next, so one folder in the profile is theirs
  alone: each such call may write it, and no run on the machine itself is pointed at it (one whose
  manifest would is refused). It is the cache of BioMCP, OSV-Scanner, Prowler, Tectonic, Trivy,
  Typst and Pill's own law and company register readers (`cache`); MLflow's store (`work`); and all
  the folders of AppDrop and ComfyUI, whose later calls ask after what an earlier one made
  (`elsewhere`). OSV-Scanner, Tectonic, Trivy (Prowler's too) and Typst ask for their cache by
  another name on macOS and Windows, so their manifests name that folder on every system; BioMCP
  cannot be told on Windows, where its calls from elsewhere keep nothing. Pill makes and opens every
  folder of these in the one before it and never through a link, as such a call may have left one in
  a folder's place. Everything else these calls are given is empty and gone with them. So what one
  leaves there (an emptied database of vulnerabilities, a TeX class, a job's address) can mislead
  the next call from elsewhere, which is confined like it, and never a run on the machine: a job or
  a link made on one side is not known to the other. What was in such a profile before is moved to
  `integrations/set-aside` as above, but for that folder; all of AppDrop's, ComfyUI's and Blender's
  is. Blender keeps nothing between such calls: none could ever reach or start the session its
  commands work in on Linux.
- **How often a public register is asked.** Pill's law and company register readers wait a set time
  between two requests to one source, and no longer share the cache that says when the last one was.
  So before each run the node carries two times for each host the manifest names, when it was last
  asked and until when it said not to be, from one cache to the other, the later of each: no other
  word of the file, never through a link, a pipe or a hard link, and no time further off than the
  reader itself would write. Two things are left. A run on the machine and a call from elsewhere at
  the very same time do not see each other's requests until their next run, and a call from
  elsewhere can make the machine's own runs wait, or be refused, for up to an hour at a time, and
  again for as long as such calls are made.
- **What still shares it.** Every other CLI's call from elsewhere may write in its profile's folder:
  those with a sign-in or an account of theirs that are still to be moved (Google Cloud,
  DigitalOcean, Railway and the like). A plugin or setting such a call managed to leave there could
  be used by a later run on the machine itself. What holds it back is that the call runs only the
  tool's own program, with the words Pill checks. To close it for one of these, turn off "Other
  machines and sandboxes" on its connection.
- **Its cache.** This machine's own runs of a tool, its sign-ins and its checks never use a cache a
  call from elsewhere could have written. A runtime keeps programs and modules in its cache and runs
  them later without checking them again, so these runs have one of their own (`XDG_CACHE_HOME`, and
  Deno's `DENO_DIR`), in `integrations/local` in the node's data, which no call from elsewhere reads
  or writes. It goes with the profile. A tool used both ways downloads what it caches (Trivy's
  databases, Tectonic's TeX packages) once for each. A tool that keeps its cache somewhere other
  than the folder it is told to (Contabo's, in `~/.cache`) keeps it in the profile's home folder
  where it has one, which both use.
- **Git's global config.** No run, from elsewhere or not, reads or writes yours, or one kept in its
  profile's folder: each has an empty one of its own (`GIT_CONFIG_GLOBAL`), gone when it ends. It is
  never in the folder the run works in, where a repository it clones could bring one.
- **Its network.** It reaches only the hosts its manifest names (`permissions.network`) and the
  public site or server its profile names, through a proxy of its own on the loopback: HTTP, HTTPS
  through `CONNECT`, and HTTPS asked of the proxy whole (the way axios asks; the proxy then makes
  the TLS connection itself, checked against the web's root certificates for that host), on ports
  80 and 443 (and the few a manifest declares, below) alone, a host by name and never an address, each name resolved once by the machine and
  every address it gives checked public (never this machine, your local network, your tailnet or a
  cloud's metadata address) before that very address is dialed. A redirect is passed back, never
  followed, and nothing of a request is logged. A plain `http://` request carrying a credential
  header (`Authorization`, `Cookie`, `Private-Token`, `X-Api-Key`, `Token`, `X-Honeycomb-Team`,
  any name ending `-token`, `-key`, `-secret` and the like) is refused with `403 Forbidden` before
  its host is looked up or dialed. `CONNECT` reaches port 443 and the ports a manifest declares
  alone, and the tunnel carries TLS to the host it was opened for alone: the proxy reads the
  ClientHello whole before anything goes on, and ends the tunnel when its `server_name` names
  another host (one behind the same CDN address), is missing or malformed, or is hidden (Encrypted
  Client Hello). `CONNECT` to port 80 is refused, so Node's `fetch` (undici), which tunnels even a plain
  `http://` request through `CONNECT`, gets `403` for one; the vendor APIs manifests name are
  HTTPS. An address is reached in one case alone. An integration Pill ships may name public address
  ranges (`permissions.network_cidrs`, at most 32, IPv4 `/16` or narrower and IPv6 `/32` or
  narrower) where its service is dialed by address and its protocol is not TLS: today Telegram's
  14 published ranges, for MTProto. For those the proxy opens a `CONNECT` on port 443 to an address
  inside one, looks up no name, and passes the bytes on as they are, whatever they carry. Every
  address in a range is checked public before the call starts, by the hub and again by the machine,
  and the address asked for once more before it is dialed; an IPv4 address written as IPv6 is
  refused. A host named by name still carries TLS alone, a plain `http://` or whole `https://`
  request to any address is still refused, and a plugin of your own that names a range is refused.
  A machine whose Pill is from before this is never sent such a call: the hub says to update it.
  A manifest may declare ports besides 443 for a protocol of its own over TLS
  (`runtime.egress_ports`: mail's 993 and 587, or the port your profile gives its mail server), at
  most eight, never 25 or 80 nor another port under 1024 but 465, 587, 993 and 995, on the hosts it
  names alone, never an address; the hub and the machine each check them. A port declared `tls`
  carries TLS from its first byte, as 443 does. One declared `smtp_starttls` carries SMTP's own turn
  to TLS first, step by step: the server's greeting, one `EHLO`, an answer offering `STARTTLS`,
  `STARTTLS`, the server's `220`, then TLS. Any other command (`AUTH`, `MAIL`), one sent behind
  another, or a server that offers no `STARTTLS` ends the connection with nothing of it sent on, so a
  mail program's password or message never goes out in the clear. All of that, the ClientHello
  included, has 30 seconds. The name the `EHLO` gives does go in the clear, as SMTP has it. On every
  declared port the ClientHello is read whole and held to the host the tunnel was opened for, as on
  443; what follows it is not read, so hostile code inside a call could send a true ClientHello and
  then what it likes, to the call's own hosts alone.
  Not inspected: a credential a CLI puts in a plain `http://` request's query string or body
  (`?private_token=`, `?api_key=`), which the header check never sees. A CLI whose manifest names
  no host and no range gets no proxy and no network at all. Every other connection is refused by
  the OS (but on macOS for a local socket the manifest declares, below): on macOS by Seatbelt (which also denies the DNS resolver's and the Keychain's services, and reads of
  `/Library/Keychains`; `HOME` is never moved); on Linux in a user and network namespace of the
  call's own (no interface but its own loopback), or, where the kernel allows no user namespace, by
  Landlock's TCP rules (Linux 6.7 or later), which let it connect to its proxy's port alone. Both
  Linux ways add a seccomp filter: no UDP, raw, packet or netlink socket, no `AF_UNIX` socket of
  its own and no datagram socket pair (a pair for its own use, stream or seqpacket, still), no
  `listen`, `accept` or `accept4` (it serves nothing, and a `listen` with no `bind` would take a
  port Landlock never sees; refused with `EPERM`), no TCP Fast Open send (`MSG_FASTOPEN` on
  `sendto`, `sendmsg` or `sendmmsg` connects without asking Landlock on kernels before its fix;
  refused with `EOPNOTSUPP`, so a client falls back to `connect`), no upper-layer protocol on a TCP
  socket (`setsockopt(SOL_TCP, TCP_ULP)`: kTLS or espintcp, or a ULP that changes a socket's
  protocol after `socket()`, such as SMC's fallback via `kernel_connect()` without an LSM hook;
  refused with `EPERM`), no namespaces, `ptrace`, mounts, keyrings, `bpf` or `io_uring`; and every
  descriptor it inherited is closed when its program starts. A Linux machine that can do neither
  holds no call from elsewhere.
- **Local sockets.** A command-line integration that talks to a program of yours on the same Mac may
  declare that program's Unix sockets (`permissions.unix_sockets`, at most eight), each by one exact
  path, absolute or in your home (`~/.daemon/app.sock`): never a pattern, a variable or a `..`. An
  agent's ask to add or approve a plugin names them (**Local sockets**), and a plugin's update says
  when they change. What answers on such a socket does what the call asks of it, outside the call's sandbox:
  approve one only for a program you would let agents elsewhere use. The hub and the machine each
  check the paths. On macOS Seatbelt then lets a call from elsewhere connect out to those exact paths
  alone, look them up and the folders above them, and make no hard link (`file-link`); the socket's
  folder is never read or listed, and nothing beside it is reached. The call is refused, never run
  with a socket left out, where a path is a link, has a second name (a hard link), is a file or a
  folder, goes through more links than are followed, or is in Pill's own data (the machine's or the
  hub's, `hub.sock` with it, there yet or not) by any name or through any link. Each path is found
  and checked once, and the sandbox is given what was checked: a link moved since leads nowhere.
  Linux's and Windows' sandboxes cannot name one socket, so such a call is never
  sent there, and is refused there if it is; nor is it sent to a Mac whose Pill is from before this,
  which the hub says to update. A call made on the machine itself is not held in a sandbox and is
  unchanged, but for one given files (`input_files`) and a trigger's run that is held in one: those
  are held on their own machine as a call from elsewhere is, to the same sockets, and refused where
  its sandbox cannot name one.
- **Its programs.** It runs only its own program and what that program needs to start: the
  interpreter its `#!` line names (and the program `/usr/bin/env` runs), on Linux their dynamic
  loader, and the folder its package was installed in (pill's own install, a Homebrew keg, a
  virtualenv, an npm package's own folder, a macOS framework's `.framework/Versions/<version>`).
  On macOS it also runs what the system's re-exec shims among those run in turn: the shell
  `/bin/sh` hands over to, only when the CLI's own `#!` line names `/bin/sh`, and the tool `xcrun`
  names for an Xcode shim in `/usr/bin` (`/usr/bin/python3`, `/usr/bin/git`; `xcrun` asked once per
  tool, given two seconds, and never for a program that is no shim). A manifest may name helper
  programs as well (`runtime.exec_helpers`: AppDrop's `node`, Email's `pill-printenv`), each a bare name that is never a
  shell, a launcher, a remote shell, a network client, version control, a package manager or the
  Keychain's tool, found on the machine's own `PATH` and held to the same rules; a helper that is a
  script whose `#!` line runs a shell or a launcher (`#!/bin/sh`, an asdf or pyenv
  `#!/usr/bin/env bash` shim) refuses the call, as does one that is the same file as `env` (every
  coreutils program in one file, as Ubuntu has since 25.10), and a helper never gets `/bin/sh`'s
  shell. Pill's own `pill-printenv`, which hands an integration's config the one variable it names,
  is taken from beside `pill-node` alone, never the `PATH`, and read and run as that one file: its
  folder (`~/.pill/bin`, `PillNode.app`) stays closed. It is the one helper let run from a temporary
  folder, where `pill-node` itself runs from one (an AppImage's mount under `/tmp`), and never from a
  folder the call writes. A
  chain of links to the program or a helper, through a folder the call may not read (`~/.hermes`,
  `/Volumes`), is looked up link by link, never read or listed. Beyond those, no shell, `ssh`,
  `curl`, `security` or other program from a shared `bin` folder, nor a file it wrote: `execve` of
  any of them is refused. On current macOS `/usr/bin/perl` is a program of its own and runs, while
  Java's stubs in `/usr/bin` hand over to other `/usr/bin` programs and so fail closed rather than
  run. On Linux it cannot read `/usr/bin`, `/bin` or `/sbin` either, so its loader cannot be given
  a program kept there.
- **Its standard input at Read-only.** Any call, made here on the machine that keeps it or from
  elsewhere, that runs at Read-only (its grant, its profile's own level, or a call from elsewhere
  held down by the manifest's `runtime.proxy_max_tier`) is given no standard input: any `stdin`, an
  empty one included, is refused on the hub before any machine is asked and again on the machine
  that keeps it, and the refusal never repeats what it held. A tool reading a script, a query or a
  request body from its standard input would otherwise act on words no Read-only subcommand list
  ever saw. Only a CLI whose manifest says its Read-only subcommands read their input as data
  (`runtime.allow_read_only_stdin`: Betterleaks scans or scrubs it) takes it at Read-only.
- **A browser (Web Browser alone).** A thread on another machine or in a sandbox may open a browser
  on the machine that keeps Web Browser, on macOS, or on Linux 6.12 or later with unprivileged user
  namespaces; any other machine is never sent such a call. It is held apart from every other call, and none of the
  above changes for those. It is kept between calls, and ends when it is closed, 30 minutes after the
  last call, with its profile or with Pill. Moving Web Browser or its profile to another machine, or
  naming no machine for it, does not end one open on the machine it was on: that one ends as above, and
  its sign-ins stay there for it to be moved back to. Removing the profile, or disconnecting Web Browser,
  wipes them off every machine it was used on that is still paired. It reaches the public web alone, through a proxy of its
  own: ports 80 and 443, by name, each name looked up once on the machine and refused where any
  address it gives is private, loopback, link-local (cloud metadata), a tailnet's or on one of the
  machine's own networks. It reads and writes its own two folders, reads the browser it runs and, on
  Linux, the system's libraries and fonts in a file system that holds nothing else of the machine's;
  it opens Unix sockets in those two folders alone, never `hub.sock`, Docker's or an SSH agent's. On
  macOS its sandbox starts from nothing and names what it may do: it reads the system's libraries
  and fonts and none of your files, wherever they are, looks up three of the system's services (never
  the window server, so no window, screen or pointer; nor the clipboard, the Keychain, your settings,
  what grants permissions or what fetches certificates), and opens no device. It connects to nothing
  on the Mac but two ports Pill itself listens on. On either system it can neither signal, limit nor
  look into any process but its own. When it ends, what it started is ended with it. On Linux the
  kernel does that, all at once, also when Pill itself was killed. macOS has nothing of the kind: Pill
  goes over the list of your processes again and again, tells the browser's by a mark its sandbox
  gives them, and is done only once three lists in a row hold none of them and nothing it could not
  tell. macOS lets it stop a process by its number alone, which another process could have been given
  since: so Pill pauses each one first, then ends it only if its mark and the time it started are
  still the same, and else lets it go on. Between that look and the signal macOS promises nothing.
  Until all of that is done, no other browser is opened for that profile, and the next one never has
  the same folders.
  No option a caller gives names another browser, proxy, program or file, and any other call of Web
  Browser from elsewhere (a cloud browser's, or one of a hub that offers none of this) reads and
  writes nothing in the folder your own runs keep their browser in. Chrome's own sandbox cannot be made inside this one and is off
  there: a page that breaks out of Chrome has what that browser has, which is none of the above. On
  Linux it can list the numbers of the machine's running processes (Chrome does not start without
  opening `/proc`), and read nothing of any. It
  holds none of your sign-ins, and is told none of the profile's secrets.
- **Files given to it.** A call may put files of its own thread's in the folder its program starts
  in (`input_files`) only where the integration's manifest says so (`runtime.allow_input_files`:
  Cloudflare alone among the built-ins), above Read-only, and never beside a secret lease or a call
  that waits on a member's approval, which are given for the call's words. A tool's own
  configuration read from there could undo what its manifest blocks, or run code beside its
  credentials: so no run is given `.git`, `.npmrc`, `.yarnrc`, `.yarnrc.yml`, `bunfig.toml`,
  `.env`, `.env.*` or `.envrc`, nor what its manifest blocks (`runtime.blocked_input_files`:
  Cloudflare's `cloudflare.config.*` and a top-level `package.json`). No list of names covers all
  that a build tool runs as code (`cf deploy` installs what a given lockfile names), so every call
  given files is held as this section says, one from a thread on the machine that keeps the
  integration too: its own folder, the network its manifest names, and no shell, `npm` or other
  program of the machine's. Its own interpreter still starts (Node, for `cf`). The machine refuses
  files for a run not held so, and one that cannot hold a run is given none. A call there given no
  files is not held: it runs as that machine's user, on what that user can read. The files are read
  held to the thread's own folders, refused on the hub before one is read and again on the machine
  that runs it, never executable, and gone when the run ends.
- **What is left.** Said plainly:
  - Inside a tunnel's TLS the proxy sees nothing. A request whose `Host` names another site of the
    same CDN than its `server_name` does is the CDN's to refuse.
  - Where Linux allows no user namespace (Ubuntu 24.04 and later restrict them with AppArmor by
    default), Landlock's TCP rules know ports, not addresses, and the call is told its proxy's
    port (`HTTPS_PROXY`). So code running inside such a call (a script its interpreter runs, a
    plugin) can connect to any remote address on that one port number, a server of an attacker's
    listening on every port included. In a namespace of its own there is no such gap.
  - Landlock cannot take a folder back out of one it allows, so on Linux the folders a program
    reads its libraries from stay readable whole, `bin` folders under them included: `/usr/lib`,
    `/opt`, `/nix/store`, `/snap` and Homebrew's `Cellar`.
  - The program allowlist bounds what is `execve`d, not what code runs. The CLI's own interpreter
    (Python, Node) runs whatever the CLI runs, and on Linux the dynamic loader a program names
    (which it must be allowed to run) can load any program the call can read, one it wrote into
    its own folder included. Whatever runs, the kernel still holds it to its proxy alone.
  - A Node CLI runs from its own package or pill's own install of it: a native helper in another
    package (a pnpm, bun or yarn global install) is refused, so every Node CLI opted in for other
    machines is one pill installs.
  - What the CLI may do with its own vendor is held by its manifest's blocked subcommands and flags,
    and every built-in opted in for other machines is audited first.
  - The level a call runs at comes from the access given (`Read-only`, `Standard` or `Admin`), held
    down to the profile's own level and, from elsewhere, to `runtime.proxy_max_tier` where the
    manifest sets it; not from the thread's role or whether a routine started it. So write access to
    GitHub, GitLab or Forgejo is independent of the push rules in **Branch handoffs** above:
    `Read-only` access, or branch protection the connected account cannot bypass or change, is what
    holds it.
  - The check that no word of the caller's names a path outside its folder reads words: host paths,
    and variables expanded into one; where the manifest says so (`runtime.block_coder_paths`:
    auto-editor, Beancount, FFmpeg, hledger, ImageMagick, MediaInfo, pandoc, samtools), schemes and
    coders aimed at one (`text:/etc/passwd`) and one spelled with percent-escapes
    (`%2Fetc%2Fpasswd`, which pandoc decodes); for FFmpeg (`runtime.block_ffmpeg_paths`), a path
    its own argument syntax starts (`a.wav|/x`, `[f=wav]../x`, `k:v: ../x`); and where it says so
    (`runtime.block_bare_env_vars`: Email, Beancount), bare variables. A manifest's
    `runtime.blocked_arg_substrings` (`${` on Email, `:file` on Cloudflare) refuses a word holding
    one anywhere in it, on local and proxied runs alike. A drive-relative path (`C:x`) is checked
    only on a Windows host. The value of a flag the manifest declares no path
    (`runtime.non_path_flags`: GitHub's `--jq` filter and read `--template`s, the script AWS's
    `ssm send-command --parameters` hands a remote machine, and its inline JSON and template
    payloads such as `ecs run-task --overrides`) is not split at `=` or
    read as a short-flag cluster, and is still refused host paths, `..` traversal, `@`-files and a
    `file:/` or `fileb:/` address anywhere in it; a word starting with `-` in its value place is
    held to the full check, and, in a call none of the positional rules below hold for, so is every
    word after a `--` anywhere. The positional words of a subcommand the manifest declares takes no
    paths (`runtime.non_path_positionals`: GitHub's `search` queries, `gh search code /tx/info`) are
    read the same way and, where it says so, may start with one `/`. No flag's value is relaxed by
    it. Any flag the manifest does not account for, other than a long one with its value attached
    (`--name=x`, which takes no other word), puts every later positional word back under the full
    check, as does a separate value that starts with `-`. After a standalone `--`, words that do not
    start with `-` are still read as positional, unless the full check already held; a `--` in a
    flag's value place puts every word after it under that check. One address is let by: exactly
    `file:///dev/stdin`, a word of its own or a long flag's `=` value
    (`--template-body=file:///dev/stdin`), the call's own standard input, which a CLI such as AWS's
    reads by no other name. It opens what the call piped, or nothing where it piped none, and no
    file of the machine's. It is refused, as every other spelling and device always is, on a Windows
    host, in a call that may be given no standard input (Read-only, above), in a routine's gate or
    trigger, where the manifest blocks coder paths, and in a call that drives a held browser.
    It never parses a scripting language or a coder's grammar
    embedded inside a word, nor refuses a bare `$VAR` in the middle of one, so the OS's filesystem
    and network confinement above stays the backstop.

## Channel plugins

A channel plugin (Telegram, WhatsApp, iMessage through Sendblue, Linq or Photon, or one you add) is a
program the hub runs on its own machine. It is given its own secrets and nothing else of the hub's,
and its OS holds it:

- **Its files.** It reads the system's folders, its package, its program and what is installed beside
  it, the `PATH`'s folders, and the files you approved (`permissions.files`); it writes its own folder
  alone. It never reads the hub's data (keys, record, other channels, and the master key where
  `PILL_KEY_FILE` puts it elsewhere), by that name or a link's, or the rest of your home. A file
  it is to send is handed to it as a copy, and one it fetched is taken only when it is a plain file
  with one name (no link of either kind), read from the one file the hub opened.
- **Its network.** Its one connection is to the hub's proxy, which reaches the hosts you approved, on
  ports 443 (`CONNECT`) and 80 (plain HTTP), or the one an entry names (`host:8443`). Each name is
  looked up by the proxy, every address it gives must be public, and those very addresses are dialed.
  This machine's own services are reached only when the approved list says `localhost` or `127.0.0.1`
  itself. A tunnel carries TLS to the host it was opened for alone, as an integration's does.
- **Its processes.** It and all it starts are ended together, and its connections through the proxy
  with them. On Linux nothing it starts can leave the group that is ended, and on Windows nothing
  leaves its Job. On macOS a program it starts can (`setsid`): that one may go on running, held to the
  same files, with the proxy it was given gone and no other way out.

Linux holds it with Landlock and seccomp, in a user and network namespace of its own where the kernel
allows one, else by Landlock's TCP rules (Linux 6.7 or later); macOS with Seatbelt. A plugin you added
is never run on a machine that can do neither. One that comes with pill.dev, whose code is the hub's
own, still is, but only when the machine refuses each kind of walls it has, tried in that order, and
the hub's log says so. **On Windows no plugin is held by the OS yet**: it runs in a
Job that ends all it started, and is told of its proxy, which a program that opens its own sockets can
pass by. The gaps said above of Landlock's TCP rules and of a tunnel's inside hold here too.

## Supply chain

- Rust dependencies are pinned in `Cargo.lock`, `pill/Cargo.lock` and `pill/crates/node/Cargo.lock`.
  Build with `--locked`.
- npm dependencies are pinned to exact versions in `package.json` and `package-lock.json`. Install
  with `npm ci`. The e2e package has no dependencies.
- Vendored code (three.js for the Pill Pal avatars) is checked in at a fixed release with its
  license, and listed in `THIRD_PARTY_NOTICES.md`.
- The browser tests drive a headless Chrome over its own debugging protocol. No browser automation
  library is installed.
- Secrets never go in the repository. The hub keeps credentials in `keys.db`, sealed with a master
  key it reads from the environment, a key file or the system's key store (see below).

## The hub's master key

Every secret and thread token in `keys.db` is sealed (XChaCha20-Poly1305) under a 32-byte master
key that is never in that file. The hub looks for it in this order, and stops at the first it finds:

1. `PILL_MASTER_KEY_HEX` (64 hex characters). `pill-hub run` takes it out of its own environment
   before any thread starts.
2. `PILL_KEY_FILE`: a file holding the key, readable by its owner only.
3. `<data>/master.key`, made earlier by this hub, readable by its owner only.
4. The system's key store, one item per data folder:
   - **macOS:** the login keychain (`security`), service `pill-hub-master-key`, account
     `pill-hub:<data folder>`.
   - **Linux:** the Freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC) through
     `secret-tool`, with the same service and account. `secret-tool` is only looked for in absolute
     `PATH` entries. The hub links no C library for it, so the static musl build is unchanged.
   - **Windows:** the Credential Manager, a generic credential `pill-hub-master-key:<data folder>`
     kept on this machine for this user. The folder is written as usual (`C:\...`, `\\host\share\...`).

   `PILL_KEYCHAIN=0` skips the store; `PILL_KEYCHAIN=1` uses it even for a folder in the temporary
   directory, which is otherwise never given one (tests).
5. Nothing found and nothing sealed yet: a new random key, kept in the store. The key goes to a new
   `<data>/master.key` instead, with a warning, when the store cannot be read or cannot keep it. On
   Linux that means no session bus, no `secret-tool`, or a keyring nobody unlocks: all calls to
   `secret-tool` for one start share a 30-second budget, so the hub never waits longer than that,
   well inside the watchdog's 120 seconds. A store that could not be read is never asked to keep a
   new key. A `keys.db` that holds sealed values is never given a new key: the hub refuses to start
   and says where it looked.

**Opening one folder twice at once.** The hub holds an exclusive lock on `<data>/master.key.lock`
from creating `keys.db` until it is sealed under the key found. That is a kernel lock (`flock` on
Unix, `LockFileEx` on Windows), freed when the hub exits or crashes. A second opener waits, then
finds the key the first one kept, so two hubs never end up with a key each. The empty lock file is
left in place.

**Owner-only files.** On Unix that means mode `0400`/`0600`, with no bit for group or others. On
Windows the hub gives `keys.db`, `local.key` and `master.key` an access list with one entry: full
access for the current user, and nothing inherited from the folder. A new file gets that list before
anyone else can open it: it is created shared with nobody, and its contents are written through that
handle. Before reading `master.key` or `PILL_KEY_FILE`, the hub checks two things:
- The file's owner is the current user, SYSTEM or Administrators.
- No access entry lets any other account do more than see the file's attributes. An access list
  with no entries (a NULL DACL) or with entries of an unknown kind is refused.

Inherited entries are allowed when they pass the second check. A refusal names the account at fault
and the `icacls` command that fixes it.

A `local.key` that others can open is made owner-only before it is used, with a warning, or refused if
that cannot be done.

**The key in memory and on the wire.** The key is never printed, logged or put on a command line.
`security` and `secret-tool` receive it on standard input. The Credential Manager receives it in
memory. Every program the hub starts has `PILL_MASTER_KEY_HEX` and `PILL_KEY_FILE` removed from its
environment. The hub wipes the following when it is done with them:
- its own copies of the key, and the hex text it builds from them;
- what `secret-tool` prints, read into a buffer reserved in advance so it is never copied;
- the credential blob Windows hands back, wiped in place before it is freed.

Copies made inside other programs, the OS or the key store are out of the hub's reach.

**Unattended Linux hubs.** A keyring stays locked until someone logs in to the desktop. That
includes a desktop machine where the user lingers (`loginctl enable-linger`) and the hub starts at
boot. A hub whose key is in the Secret Service then refuses to start after a reboot until someone
unlocks the keyring. For a hub that must come back on its own, set `PILL_KEYCHAIN=0` before its first
start, so the key goes to `<data>/master.key`. Or keep the key elsewhere and pass it in with
`PILL_KEY_FILE`.

**Backing up the key.** Without the key, `keys.db` can't be read. Copy the key somewhere safe:
- `master.key` or `PILL_KEY_FILE`: copy the file.
- macOS: `security find-generic-password -s pill-hub-master-key -a "pill-hub:<data folder>" -w`
- Linux: `secret-tool lookup service pill-hub-master-key account "pill-hub:<data folder>"`
- Windows: Windows has no built-in way to print a stored password. For a hub you may back up or
  move, keep its key in a file you control from its first start (`PILL_KEY_FILE`, or
  `PILL_KEYCHAIN=0`). The hub also reads a key added by hand, with
  `cmdkey /generic:"pill-hub-master-key:<data folder>" /user:pill-hub /pass:<64 hex>` or in the
  Credential Manager window.

`<data folder>` is the folder's full canonical path, as the hub's error messages show it.

## Secrets agents keep

An agent can keep a credential it was given or made (a service login, an API key, a one-time code's
key) in your Vault instead of in a file or a chat. Every hub offers it, unless it was started with
`PILL_HUB_FEATURES=-agent_vault_writes`.

- **What it may write.** A new secret, or a new version of one that an agent of the same project (or
  of Home) made, of the same kind. Never a payment card, and never over a secret you made, one your
  password manager syncs, one the hub signs in with, or a sign-in it holds. Agents never delete a
  secret or change who may use it.
- **Who uses it.** The project that made it (or Home) at once; everyone else has to ask you. A secret
  made in a sealed compartment is never told outside it.
- **Earlier versions.** Writing over an agent-made secret keeps the version before, sealed as every
  secret is (and locked with the Vault password when one is set), at most 20 of each. Only you can
  list them or put one back, and they are deleted with the secret. A change that is refused leaves
  the secret, who wrote it and all its earlier versions as they were.
- **Transcripts.** The value is taken out of the tool call before the hub shows or stores it, and is
  never in an answer or a log. A call that arrives cut short or garbled is hidden whole, and so is
  what an agent's CLI says when it refuses one. Anything an agent's CLI asks you that mentions
  `secret_store` has its words hidden too, whatever it is about: a command, a file or the call
  itself. You are told that, and the kind of approval where it is one (`Approve command`), so say no
  unless you expected it. The hub can't take back what the agent itself saw or says again later.
- **On the machine the agent runs on.** Pill's node takes the value out before it writes anything
  there: the log of each run (`journals/<chat>.jsonl` in its engine's folder), the chat's own document
  and its subagents', the list of what the agent left running in the background, and what waits in its
  `spool` for the hub. A question that mentions `secret_store` is hidden there too, also where the
  agent's CLI tells of it as a tool call, and what it says of the value is taken out of the questions
  asked with it. So is an error of the CLI's that names `secret_store`, where Pill keeps it, shows it
  or logs why a run failed. The part of Pill that drives a CLI may log that CLI's own words before
  that, as they came: a few of its warnings do, and more with debug logging on, which is off unless
  you turn it on.
- **What agents write to each other.** What a subagent is asked is an agent's own words and stays as
  written, whatever it says of a secret, with these exceptions, in what Pill keeps and shows; the
  subagent itself is told all of it.
  - A prompt or message that names `secret_store` and writes the value out as an argument is hidden
    whole: after its name and a `:` or `=` (`value: "..."`, `API_KEY=...`), after a flag
    (`--value ...`), or in an element of its name. What stands there in a form Pill cannot read is
    taken for a value, so a line of code that only looks like one (`token: Option<String>`) is hidden
    too. A placeholder (`...`, `<key>`, `$KEY`) is not. Nor are plain words with no digit or sign in
    them after a colon, which read as a sentence does: within one (`and password: hunterpass now`), as
    a phrase alone on its line (`password: correct horse battery staple`), or as one on the line below
    `value:`. Nor is a key under a plain name there (`STRIPE_SK: ...`, or the same under `fields:`):
    without quotes, the name reads as the next argument's. Only the first line there is judged, so a
    key in quotes further down (`user: bo`, then `"pw": "..."`) is missed too, unless its own name is
    one that holds a secret (`"password": "..."`).
  - The short title of a subagent, or of a background command, is hidden where it names
    `secret_store` with any word such as `token` or `value`.
  - A value found that way in the call that starts a subagent is also taken out of the rest of that
    call and of what the subagent is told later in the same run, for up to 1,024 of the run's latest
    calls. One under 6 characters is taken out of the call and its title alone. Where one call gives
    more than Pill keeps track of (512 values, or 256 KB), or is written so that reading it would take
    too long, its words and what that subagent is told later are hidden whole.
  - Some CLIs tell Pill of a subagent by its title first and send its prompt after. A key in plain
    words in that title is written down as it is, since nothing yet says it is one; it is taken out of
    the title where the CLI says it again.

  A key put in plain words (`Keep abc123 with secret_store`, or ``with name `acme` and value `abc123` ``)
  is not found, nor one in a file an agent writes or a message it sends with another tool. Nor is what
  an agent says again in its own words, or what a command that went well printed. When a thread moves
  to another CLI, the note of what its background commands printed leaves out the output of any whose
  command line gave `secret_store` a value, and any output that names `secret_store`.
- **The agent's own CLI.** This is another matter: Claude Code, Codex, OpenCode, Pi and the others each keep
  session files of their own, the call and its value in them, which Pill does not change. They are
  readable by your user on that machine, for as long as that CLI keeps them.
- **An older hub.** Put back in front of the same data, a hub from before this keeps Home's own keys
  from every project rather than opening them to all.

## Members who don't own the workspace

A member who isn't an owner works in its projects and threads, but the machines and the hub are the
owner's. The hub refuses these to anyone else, whatever they are sent by:

- naming, pausing, turning off or removing a machine, making a join token, and running work on the hub's
  machine or not (a member may pair a machine of their own, `node.pair`); pausing, turning off or moving the
  hub, and how screens reach it; updates, their channel, and whether they are automatic;
- what is set on a machine: its remote commands, computer use, which folders threads reach there or on every
  machine, its skills and MCP servers, what it keeps on its disk, and a Mac's Spotlight exclusions;
- running a program on a machine or the hub: a job on a machine, or one in a cloud sandbox that takes its folder
  from a machine or brings files back to it (`job.start`); adding, changing, trying or removing an MCP server;
  adding, changing, ordering or removing a sandbox provider; and attaching a plugin or checking one. Each is
  refused before a pasted key is kept or anything is run. A job in a cloud sandbox that touches no machine is
  any member's when it names a sandbox;
- a machine's own files and what is found on it: every read of a file or folder by its path, every `files.`
  read, a stream ticket or a download link for one, a past session kept there, and what is installed, signed in
  or kept there (`git.detect`, `memory.detect`, `node.detect_local_skills`). So is making a deliverable of a
  file on a machine, and reading or saving that file through one. What the hub keeps with a thread (files sent
  in it, pictures its replies showed, the revisions of its deliverables the hub holds, what a turn changed) is
  its members' to open;
- a harness's own sign-in on a machine, a terminal, and a metered integration session's live view and frames;
- ending another member's pairing link or join token, or renaming their device.

This is about what a member does themselves. A thread is held to its own walls (its folders, its project, what
asks first), whoever started it, so a thread another member starts on a machine still runs commands there, and
so does a job such a thread asks for and they say yes to.

For now three things above are still open to any member: making a routine or a connection that runs a script;
setting which folders a project's threads reach on a machine (`project.set_folder_access` with a machine named),
which goes before what the owner set there; and installing or updating a plugin whose package is already on the
hub (`plugin.install`, `plugin.update`), whose program the hub then runs for its channel (`channel.check`), held to
the permissions they gave it.

## The hub's local socket, and paired devices

`pill-hub cmd` and the other subcommands talk to the hub on `<data>/hub.sock`, open to the hub's own
user alone, and show it `<data>/local.key`. Any program that runs as that user can read that file, so
it proves less than a paired device's token does. A request is one line, of at most 36 MiB: a longer one is
refused and the connection closed. Once an owner has a device paired, the hub refuses
these from a caller that shows the local key alone, and takes them only from a signed-in device:

- pairing a device by its token alone, with no link and no waiting screen to approve (`device.pair`);
- turning a machine's remote commands on (`node.remote_commands_configure`);
- running a command on another machine, or reading or writing files there: `job.start` that names one,
  or for a thread that lives on one or is pinned to one, and a job in a cloud sandbox that takes its
  folder from there or brings files back. The hub checks this again when the job's turn comes;
- listing, searching, reading, streaming or linking files on another machine, or showing one there: every
  `files.` read (`files.list_on_node`, `files.read_from_node`, `files.grep`, `files.find`, `files.volumes`,
  `files.recent`, `files.reveal`, `files.stream_ticket`, `files.download_link`), a deliverable whose file is on
  that machine, a thread's changed files there (`thread.changes`, `thread.rewind_preview`), and what is
  installed, signed in or kept there (`node.detect_local_skills`, `git.verify`, and the socket's own `found`
  and `session`), or what it is running and how much each app uses (`node.telemetry`). Such a read is answered only from the hub's own machine, or from the files the hub keeps
  itself, uploads included. One that names no machine is refused if it would go to another, or be looked for
  on several. If the hub runs no node of its own, only the files it keeps can be read. `git.detect` and
  `memory.detect` tell of the hub's own machine alone;
- looking on a machine, the hub's own included, for the sign-in a tool's own CLI keeps there
  (`integration.local_signin_detect`), copying it into a profile, where an agent you give the profile to acts
  with it (`integration.profile_local_signin_adopt`), or calling that off (`integration.profile_local_signin_cancel`).
  A thread started on that machine can still read the same files itself, as below;
- setting an integration's profile up from another one's sign-in (`integration.profile_import`): the machine that
  keeps an app password copies it to the new profile, or the hub hands an OAuth client's secret to the new
  profile's machine. Neither is ever shown;
- widening which folders threads read and write (`workspace.set_folder_access`, `node.set_folder_access`,
  `project.set_folder_access`, `thread.allow_paths`), or a View reads (`sidebar_page.allow_paths`; taking them
  back is not held), and sending a folder, a credential or a connection with a
  project's work that it did not send before (`project.set_sent`). Sending less is not held;
- letting another machine in, with a join token (`node.join_token`), by its key (`node.pair`) or as a server
  an integration runs (`agent_node.attach`), or starting to move the hub (`workspace.move_hub`). Calling a move
  off is not held;
- publishing a View, or publishing a change to one (`sidebar_page.upsert`), whichever machine its actions run on
  and even if it has none. A View's page runs in your app as you, so whatever it reads or runs, it does as you.
  A refused publish reads no file, keeps nothing and asks no machine anything, and the same goes for one by a
  thread working from a message the local key sent;
- approving any action of a View (`sidebar_page.action_approve`), and running one on another machine or checking
  that it could run there (`sidebar_page.action_run`, `sidebar_page.action_preflight`);
- making, changing or checking a connection that runs anywhere but on the hub's own machine
  (`connection.make`, `connection.update`, `connection.test`). "Any machine of a kind" is not the hub's own;
- changing how harnesses run, which is every machine's: any setting of one (`harness.set`), one added
  (`harness.add`), or the version installed (`harness.set_version`). All settings are held, not only the setup
  script, environment, files, tools and home. One exception: a harness Pill ships that is still offered and not
  added yet can be added as it is, at `latest`, with none of its settings changed. The setup prompt in the app
  has an agent do that. One that is added already is only said to be there;
- signing a harness in or out, or updating its CLI, on any machine but the hub's own (`harness.sign_in`,
  `harness.update`);
- setting an integration up, which runs its CLI on a machine and keeps a sign-in there, on the hub's own machine
  too:
  - connecting one, changing it or a profile of it, and choosing who gets it (`integration.connect`,
    `integration.update`, `integration.profile_add`, `integration.profile_update`, `integration.set_access`).
    A profile's fields say where its server is, so a sign-in kept for it could be sent elsewhere, and so could
    what you type to unlock one: OpenBao's token goes to that server, and Bitwarden's master password to its own
    program, `bw`, on that machine, set to use that server. That holds for every integration, not only a forge;
  - the same by way of a Git account, which is its forge's integration by another name: adding or changing one
    (`git_account.add`, `git_account.update`), choosing who uses one (`reach.set` on a Git account), and binding a
    project's repository to one it did not have (`project.set_repos`). Unbinding a repository is not held;
  - installing it, signing it in and checking it (`integration.install`, `integration.profile_test`,
    `integration.owner_step`, `integration.owner_step_start`, `integration.owner_step_poll`,
    `integration.owner_step_input`, `integration.owner_step_cancel`, `integration.remote_mcp_oauth_start`,
    `integration.remote_mcp_oauth_poll`, `integration.remote_mcp_oauth_finish`,
    `integration.remote_mcp_oauth_cancel`, `integration.extension_pair`, both its steps and its checklist, and
    `integration.open_privacy_pane`);
  - setting a profile's secrets, bringing one over or clearing them (`integration.profile_secret_set`,
    `integration.profile_secret_import`, `integration.profile_secret_clear`), whether a value is pasted or a
    kept one named;
  - reading, adding or removing a plugin of your own (`integration.plugin_check`, `integration.plugin_add`,
    `integration.plugin_remove`);
  - reading a wallet's cards, bank accounts and balance, which runs its program on the machine that keeps it
    (`integration.wallet_list`).
  A refusal comes before any of it is read, kept or sent to a machine. A thread working from a message the local
  key sent is refused the setup steps too (installing, signing in, checking, setting or clearing secrets, and a
  plugin of your own), and is not told which of a profile's secrets are kept. You are asked instead when it would
  connect or change an integration or a profile, choose who gets it, or add or change a Git account
  (`integration.connect`, `integration.update`, `integration.profile_add`, `integration.profile_update`,
  `integration.set_access`, `git_account.add`, `git_account.update`);
- choosing the skills a machine has (`node.set_skills`), writing or changing a skill agents follow or who gets it
  (`skill.create`, `skill.update`, `skill.put_files`, `skill.set_access`), and installing a channel's plugin
  (`plugin.install`). Deleting a skill is not held;
- pointing model traffic somewhere: adding or changing a provider or an account (`api_provider.add`,
  `api_provider.update`, `account.add`, `account.update`, `provider.add`) or pill-router (`pill_router.connect`,
  `pill_router.update`), with a key of the sender's own, a kept one or none, or letting pill-router go
  (`pill_router.disconnect`). No key is kept or tried and no address asked first. One exception, which the setup
  prompt in the app has an agent use: while no pill-router is connected, one on the hub's own machine
  (`127.0.0.1`, `localhost` or `[::1]`) can be, with no key, and the same said again;
- changing what agents ask you first: a project's gates (`project.set_gates`), the workspace's approvals
  (`workspace.set_asks_first`), and a role's own (`role.create`, `role.update`, where they set or clear it);
- putting a thread's files back on any machine but the hub's own (`thread.rewind` with `restore_files`).
  Rewinding the conversation alone is not held;
- having the hub run a program: attaching a plugin (`plugin.attach`), checking one (`plugin.validate`), or
  adding a sandbox provider that is a program of your own (`sandbox_provider.add`). It is not run even to be
  checked, and a key pasted with it is never kept. A provider Pill comes with is not held;
- reading past sessions on another machine into Memory (`source.add`, `source.rescan`);
- letting a machine's desktop be driven, or driven from other machines, the hub's own included
  (`node.cua_configure`). Turning either off is not held;
- adding or changing an MCP server, or who gets it (`mcp_server.add`, `mcp_server.update`,
  `mcp_server.set_access`, `node.set_mcp_servers`), and trying one on another machine (`mcp_server.test`). A
  secret pasted with a refused change is never kept;
- opening a card's public link: `card.set_public_links` turned on, a contact let share public cards again
  (`contact.update`, or `assistant.audit.undo` of a change that turned it off), and sharing a card or approving a
  share in the app (`cards.share`, `cards.approve`). Turning public links off is not held;
- leaving words where you would take them for your own: a `/` snippet (`snippet.save`) or a draft in one of
  your composers (`composer_draft.put`);
- making or changing a routine whose watcher, gate or script could run on another machine
  (`routine.create`, `routine.update`). It has to name the hub's own machine, because "any machine that
  serves its work" may be another one, now or later;
- anything that could make someone else's messages arrive as yours, or let an SMS in someone's name in as theirs: adding a handle of yours
  (`assistant.contact.add_owner_line`), changing your own contact (`contact.update`), adding a channel
  (`channel.add`; your In-app channel is exempt), changing a channel's addresses, plugin, sign-in or
  settings or turning your assistant on there (`channel.update`), pairing one (`channel.pair_start`),
  updating the plugin a channel runs on (`plugin.update`), letting SMS in for your number (`assistant.policy.set_unknown`),
  letting SMS in for a contact who does more than chat (`assistant.contact.update`),
  and undoing a past change to any of them (`assistant.audit.undo`);
- saying who your assistant answers and what they may do: approving a sender who waits, however they wrote
  (`assistant.contact.approve`), approving one before they write or changing that
  (`assistant.contact.preapprove`, `assistant.contact.update_preapproval`), changing a contact's access
  (`assistant.contact.set_tier`), or undoing a change so that any of it is as it was. Whoever writes from a
  contact's address is let in as that contact, so giving someone an address is held too, and so is linking their
  agent or changing where they run (`contact.add` with an address, `contact.update`, `assistant.contact.update`).
  Blocking a contact is not held (`assistant.contact.block`), nor is giving a blocked one an address, taking an
  address away, or calling a pre-approval off;
- leaving a note for a thread's next session (`thread.rotate` or `thread.compact` with a `handoff`),
  which that session would read as yours or its own;
- answering an ask (`ask.answer`, `ask.answer_many`, `thread.respond`), or giving a yes by another way: to a
  thread that asked for an integration (`integration.resolve_access_request`; a no is not held), to a render that
  waits for you or by writing one down as approved (`media_render.approve`, `media_render.upsert`), to a pull
  request, approved or merged as you (`integration.pr_action`), to a vault opened for a secret an agent asked for
  (`integration.secret_lease_unlock`), or to a plugin of your own that agents may then use
  (`integration.plugin_approve`), or to its new file, put in force in its place (`integration.plugin_update`). So is
  signing off a page (`page.sign_off`), releasing a hold that waits for a
  member's go (`hold.release`) or taking off a wait on one (`wait.remove`, `item.wait` with `replace`; a hold that
  waits for a time or a task is not held), spending a saved reset
  (`account.spend_reset`), rolling Production back (`integration.web_deploy_rollback`), and updating the desktop
  app that runs the hub (`fleet.desktop_update`), restarting it into its update (`fleet.desktop_restart`) or calling
  that restart off (`fleet.desktop_cancel_restart`);
- taking the desktop a thread drives over from its agent, or handing it back (`thread.cua_takeover`);
- taking a cloud sandbox's screen over from its agent, or handing it back (`integration_session.takeover`), and
  asking for a ticket that watches and drives one (`integration_session.vnc_ticket`);
- anything in the Vault that is yours alone. A refusal comes before what was sent is read, so it says nothing of
  what the Vault holds:
  - keeping, replacing or deleting a secret, putting an earlier version back, and saying whose it is or who may
    use it (`secret.save`, `secret.delete`, `secret.restore_version`, `secret.set_owner`, `secret.set_policy`,
    and the socket's own `secret`, which `pill-hub secret` uses. `pill-hub vault-import` sends `secret.save`);
  - using one as you, whom no grant limits: filling a card or a login, reading a sign-in code, or making a link
    to type a secret into (`secret.card_fill`, `secret.login_fill`, `secret.totp_code`, `secret.intake_link`). A
    thread's own calls of these are not held here, even one the local key started. They follow what that thread
    may reach, your policy for the item and your approvals. Two of them ask for no grant: the code of a sign-in
    key you kept by hand and set no policy for, and a link for you to type a secret into;
  - the Vault password, and what it unlocks (`vault.password_enable`, `vault.password_change`,
    `vault.password_disable`, `vault.password_set_options`, `vault.settings_unlock`, `vault.unlock_for_ask`,
    `vault.replace_secret_for_ask`).
    Knowing the password is not enough, and saying no to an unlock is held too;
  - a password manager's sync (`vault.source_probe`, `vault.source_add`, `vault.source_update`,
    `vault.source_delete`, `vault.source_sync`, `vault.conflict_resolve`, `vault.item_retake`);
- handing a secret you keep to something else, where its value could be read. That is naming a kept one in any of
  these, or sending one that is already in use to another address or program (a model provider, an account, a Git
  account and an integration's profile are held whatever they say, above):
  - what writes down your dictation (`dictation.set_transcription`), or reads replies aloud (`tts.set_config`);
  - a channel's check (`channel.check`), for a kept secret or a channel that has its own;
  - checking a Git account's kept token (`git.verify`). A machine keeps a forge
    profile's token under the profile's slug, so whatever frees the slug is held as well: removing the profile
    (`integration.profile_remove`), disconnecting its forge (`integration.disconnect`), and removing the Git
    account a profile came from (`git_account.remove`). Removing or disconnecting an integration that is no forge
    is not: the local key can end one, but adding another in its place, under the same slug or any, is held.
    Whoever makes the change, what the profile kept is wiped off its machine once it is removed, or a forge's
    moved to another (itself, or with its connection or its Git account). So is what a forge's connection used with
    no profile kept, once it is disconnected or moved to another: off each machine Pill noted that use on, and
    off the one it is on as it is disconnected, or as it is moved while it has no profile. Moved, not off one a
    profile named `default` is pinned to, where it is that profile's by then. A machine that is away is asked
    as it is back, and before a profile of that slug is next used there. And a machine gives a token it keeps for GitHub, GitLab or
    Forgejo only for the server it was saved for: not for another profile's server, nor for this one's once that
    is changed, until you sign in again. One saved before Pill noted that is given only where the profile's last
    check passed with it, at that server, and is that server's from then on. Both need Pill updated on that
    machine and on the hub's;
  - a cloud sandbox provider (`sandbox_provider.add`, `sandbox_provider.update`);
  - a connection with a credential: making one, or changing what it runs or where (`connection.make`,
    `connection.update`), on the hub's own machine too;
  - a job given secrets, on the hub's own machine or in a cloud sandbox (`job.start`);
  - a routine whose watcher, script or gate is given secrets: making one, or changing any of the three
    (`routine.create`, `routine.update`);
- making a standing approval, or changing what one covers (`rule.add`, `rule.edit`);
- putting away a notice that is yours alone to dismiss (`notice.dismiss`, `notice.withdraw`, or `notice.post` in its
  place): that a new device signed in, that the key a device signs in with was replaced, that the Vault password
  was changed, or that a payment you denied was not cancelled, or is not known to be. Any other notice is not held;
- revoking the last paired device (`device.revoke`), which would open all of the above again.

Those kept to the hub's own machine are refused altogether when the hub runs no node there.

This list is kept whole by a test: every command and read of Pill, and everything else the socket answers, is
either on it or written down as open (`pill/crates/hub/src/local_key.rs`), and a new one fails the build until
it is one or the other. So does one that comes to take the name of a kept secret, until what the local key may do
with it is written down too.

**What the terminal may do without a device.** Four commands are taken from the local key even with a device
paired, so that `pill`, on the hub's machine or over SSH, can always pair another screen and set how screens
reach the hub:

- making a pairing link, and approving or denying the screen that opened it (`device.pair_link`,
  `device.approve_pairing`, `device.deny_pairing`);
- choosing how screens reach the hub: the relay on or off and its address, Tailscale, the local network, and an
  address of your own (`workspace.set_connection`).

A changed address of your own is offered to the devices you have paired. A device that has not used it before asks
its `/pill.json` which hub answers there, and that names a key any host can copy. So a program that sets one to a
server of its own can take the token of a device that connects through it. It then acts as that device, and no new
one shows in Settings. If the address was changed and not by you, clear it, then revoke the devices that were in
use and pair them again.

There is no PIN and no second device to confirm on. This is a deliberate trade: pairing from a terminal is
easy, and **a program that runs as the hub's user can do it too.** It can make a link, open it itself,
approve it, and then hold a paired device of its own. From that device it can do everything in the list above, and
from anywhere if it also turns the relay on. That includes the Vault, but for what a Vault password you set
still asks for, and handing on the secrets you keep. So while such a program can reach `local.key`, the list
stops a command sent straight to the socket and what an agent is told with the local key, not a program set on
getting in.

What still protects you:

- The device it pairs is listed with the others in Settings. The link, the approval, any change to the connection
  and any device revoked are in the workspace's history (`pill-hub get events`), marked `"local_key": true` when
  they were done with the local key while a device was paired.
- You are told of every device you pair after your first by a notice in your Inbox, with a button to sign it out. Such
  a program cannot put that notice away with the local key, from the device it paired, or from one it paired after
  that, nor by signing the device out again, while a device you paired earlier is signed in (below). Your phones are
  sent a notification too, but only as your notification settings say, and the local key can change those. Nothing
  notifies you of a link made, a change to the connection or a device revoked. Revoke a device you do not know from
  one you do. If it revoked yours first, `pill-hub reset-devices` (below) signs every device out.
- Where other people use the same machine, run the hub as a user of its own:
  `sudo bash install.sh --hub --service-user <name>`. Programs of other users cannot open the socket or read
  `local.key`. The hub's own node and the agents it runs are still the hub's user: to keep agents apart from it,
  run them on another machine, or on a node with a user of its own. `sudo pill` on such a hub opens nothing in
  that user's folder as root: what it reads or writes there is done by a process of that user's, which is given
  none of root's environment and has no way to root's terminal.
- Integration readers and connection checks are kept from Pill's folders and sockets.

**What else is still open to the local key.** Open does not mean harmless. With a device paired, a program that has
the local key can also do these, some of which reach another machine or something you keep:

- start or message a thread, on any machine, whose agent then uses its own tools there: it runs commands and
  reads files as any of your threads does. What that message may not do as you is below;
- change what an integration keeps for you, short of a yes: rename a wallet's card or make it the default
  (`integration.wallet_update`), have a spend request, a pull request or a render looked at again or called off
  (`integration.spend_check`, `integration.pr_refresh`, `media_render.cancel`), have you asked about a deploy
  (`integration.web_deploy_promote_ask`), and end a vault's lease (`integration.secret_lease_lock`,
  `integration.secret_lease_revoke`);
- see which secrets are kept, by name, kind and earlier version, never a value (`secrets.list`, `secret.history`,
  and the socket's `secrets`). While a Vault password is on, the two lists leave out whatever it locks, and
  `secret.history` tells nothing until Settings' Vault is unlocked. Nor does the policy you set for a locked item
  name it: the socket leaves that policy out of the workspace's row wherever it gives it (`row`, `rows`, `changes`,
  `follow`, `record.rows`, `settings.list`, and a refusal that shows the row as it is now), and each change of one
  is an event that says `locked` for its name and leaves out the id of the command that made it. The same goes for
  an item no longer kept. A locked item's name can still be read where something else in the record says it, such as
  a project's settings, which list the secrets sent with its work (`settings.sent.credentials`), an ask to use it, a
  job or routine given it, or a thread's words. The local key can also see whether a password is on
  (`vault.lock_status`), and lock Settings' Vault again (`vault.settings_lock`);
- on a hub with no pill-router connected yet, connect one that runs on the hub's own machine, with no key
  (`pill_router.connect`), and have harnesses use it (`harness.set_auth`). The setup prompt in the app has an agent
  do that. Whatever answers at that address then sees and answers those harnesses' model calls, in threads you
  start from a device too. Connecting pill-router yourself closes this;
- roll out Pill's own updates (`fleet.update_start`);
- search the past sessions the hub has indexed, whichever machine they came from (the socket's `sessions`
  search and `recall.search`), and read every thread and its transcript, and the rest of the record;
- run or turn on a routine you already have, which is given the secrets you gave it (`routine.run_now`,
  `routine.turn_on`), and have a thread do work that uses the secrets that thread may already use;
- make or change a routine set off by an integration's trigger, or whose gate makes an integration's call, though
  the machine that keeps the profile is another than the hub's (`routine.create`, `routine.update`). A watcher, a
  gate's or a routine's own script there is refused; these are not, for no program is the key's to name. A trigger
  runs only the words its manifest declares, all of which only read, with parameters held to their type and pattern,
  and a gate's call only what the manifest's blocked commands and flags and the routine's own access let run;
- change how work is placed: roles (but not what they ask first), compartments and reach, where threads run, and
  rewinding a thread, with its files where they are on the hub's own machine (`thread.rewind`).

Closing these is tracked work, not a promise that they are safe.

The hub weighs a change as it makes it (one to a device paired by hand, remote commands, asks or standing
approvals, and one that would run a program, ask a machine or keep a pasted secret, just before too), so a device paired or a thread moved at the same moment is not missed, and two
revokes at once cannot leave none. It weighs a read as the read begins. The Vault's commands, the commands
that hand on a kept secret, and the hub's own that give a yes are weighed once, just before they are done.

The local key can still send an agent a message, as you or as an outside caller (`--as-outside`), but that
message does not count as yours. On a turn it starts or joins, and on later turns until you write there from a
signed-in device or your own channel:

- the thread applies no setting as you: each one is asked of you;
- your assistant lets no device in, answers no ask, and undoes no change to your contact or a channel;
- it saves no `/` snippet, and is refused everything above that the hub weighs as it makes a change;
- what it sets going is held the same way, however much later it speaks: a message to another thread, a
  routine, a timer, a job, a wait on someone else's job, a helper, a board change that wakes a thread, a board
  schedule, or a task and the worker the hub starts on it.

A routine the local key made or rewrote stays held until you give it other words, or another script, from a
signed-in device. Moving it to another time, thread or model is not enough. If it has a gate or a watcher
too, replace both in one change: the hub does not record who wrote which, so either one left as it was
keeps the routine held. Undoing a change puts back whose words they were.

The same goes for a message typed into your In-app chat with the local key, and for one of yours that it
rewrites while it waits.

Whichever way a message came, an agent's Pill tools never turn the relay on, change the relay's or the hub's
address, or revoke the last paired device on the strength of it. You are asked, and your assistant
cannot answer that ask for you. That holds for its Pill tools alone. An agent with a shell on the hub's
machine, run as the hub's user, can use the local key as any program there can: see "What the terminal may
do without a device" above.

A hub with no paired device takes everything in the list, so a first launch and `install.sh --hub` pair the
first one with no extra step.

You are told of every device you pair after your first by a notice in your Inbox, with a button to sign it out. While
a device you paired before the new one is signed in, only such a device can put that notice away: not the new
device, nor any paired after it. The hub's local key cannot while any device is paired, no agent ever can, and
neither can another member. With every earlier device of yours signed out, any of yours still signed in can dismiss it.

Signing the new device out from one you paired earlier puts its notice away. Signed out any other way (from itself,
from a device paired after it, with the local key, by an agent on your word, or by a yes in an ask, whichever device
it was given from), its notice stays in your Inbox and is changed to say the device has since been
signed out. The same devices as before can dismiss it. `pill-hub reset-devices` (below) signs out every device still
signed in and puts their notices away. A reviewer link's screens on a review hub are not told of.

The notice that the key a device signs in with was replaced is held in the same way, one notice for each time. While
another device of yours that was paired when the notice came is still signed in, only such a device can put the
notice away: not the device whose key was replaced, nor any paired after the notice. That stays so after the device
is signed out, which leaves the notice as it is. A device let in by the one whose key was replaced, or by another
that one let in, can dismiss the notice only while no other such device is signed in: whoever copied a device's
token could pair one more with it, replace the key and put the notice away from there. With no such device left at
all, any of yours still signed in can dismiss it. The local key, agents and other members are refused as above.

Two limits. Where every other device of yours was let in by the one whose key was replaced, one of those can put the
notice away, or nobody could. And any device of yours can sign your others out, so a copied token can too, which
leaves no other device to hold the notice for.

Which device let another in is the one that said yes to it. For a pairing link made on one device and approved on
another, that is the one that approved it. Where the yes came from no device (your assistant's, or one given with the
hub's local key), it is the one the link was made on. A yes in an ask can make a link, and the link is then made on the
device the yes came from; it never lets in a screen that waits. These count as let in by none, so they can put the
notice away as your other devices can: a device paired with the hub's local key alone, on the hub's machine; one let
in with that key or by your assistant from a link that names no device, such as one made before Pill kept this; and
any device paired before then.

The hub owes that notice from the moment it takes the new key: both are written to `keys.db` in one step. If the
notice cannot be put in your Inbox then, or the hub stops first, the hub tries again each minute and when it next
starts, until it is there. Only a notice your Inbox refuses as not valid, or as about something it does not have, is
given up: the hub writes that in its log and does not try again. "Paired when the notice came" goes by when the notice
reached your Inbox, not by when the key was replaced. So where it came late, a device paired in between counts as
paired before it, unless the one whose key was replaced let it in.

A notification on your phones goes with either notice, but it is not held the same way. It follows your notification
settings: Inbox notices turned off, quiet hours, or another device in use at the time keep it back, and the local key
can change those settings. The notice in the Inbox is there whatever they say.

**All devices lost.** Pair a new one from the hub's machine, then revoke the lost ones from it. Or sign them
all out at once: stop the hub and run `pill-hub reset-devices --data <data folder>` on its machine. It revokes every
paired device, and the hub is then as at its first launch. It refuses while anything answers on the
socket, while `pill-watchdog` holds `<data>/watchdog.lock`, and while any other process has
`record.db` open. The last is a lock the system holds, so deleting the socket's file does not get
past it.

**What this does not do.** It is a check in the hub, not a wall around its user. A program that runs
unconfined as the hub's user can still stop the hub, change its files, or use the local key for what
is not listed here, such as starting work on a thread. An agent also reads what the local key sends it,
so treat what is in such a thread as you would any text from outside. That agent still has the tools its
thread has, reading files on your machines among them, and the local key can read the thread's transcript. To
hold threads to the folders you name, set folder access to fine-grained. Even then, a thread the local key starts
can read and write the `folder` that `thread.create` names for it to run in, whichever that is. The `paths` it
names there give the thread nothing.

`PILL_HUB_DEMO_SEATS=1` in the hub's own environment turns the check off, along with letting the
local key speak as any thread. It is for demos and tests. Nothing Pill ships sets it, the desktop app
never passes it on to its hub, and a hub that has it set says so in its log as it starts.

**The desktop app's update, from another device.** The hub the desktop app starts asks that app a few things
over the loopback: how its own update stands, to download the one it found, to restart into it at once or in a
moment, and to call that restart off. The app listens on
`127.0.0.1` alone, on a port the system picks, and answers only a request that names that very address, comes
from no web page (any `Origin` is refused) and carries a token made afresh at each launch. The app hands the
token to its hub in the environment, and the hub takes it out of there before it starts anything: no node,
plugin or agent inherits it. The app's own watchdog (`pill-watchdog`), which starts the hub again should it stop,
is given the same environment and keeps it. Another program of your own user could still read it from either
process; all it could do with it is take or put off an update the app itself found and checked, and what quitting Pill does.
None of it names a version or an address. These are yours alone (`fleet.desktop_update`, `fleet.desktop_restart`,
`fleet.desktop_cancel_restart`), from the desktop app or a paired device: no thread, no other member and, once a
device is paired, not the local key alone. Auto-update, where you turned it on, asks the same by itself within its
schedule, and never again for a version you called off. The app checks the build's signature and digest again before
it goes in, however the restart was asked for.

**The desktop app's own token.** The desktop app keeps its device token in the system's key store, one
item per data folder. It hands the token to its own page in memory each time the page loads, and never
writes it to the page's storage. What the store protects against differs by system:

- **macOS:** an item in the login keychain (service `pill-desktop-device-token.app`), made by the app
  itself, so macOS lets that signed app read it and asks you before any other program does,
  `/usr/bin/security` included.
- **Linux:** the Secret Service (service `pill-desktop-device-token`), through `secret-tool`.
- **Windows:** a generic credential in the Credential Manager (`pill-desktop-device-token:<data folder>`).

On Linux and Windows the store belongs to your whole session. It keeps the token from someone who reads
your files or a backup, not from another program running as you.

An earlier version kept the token in `<app data>/device-token` and in the page's storage. The app takes
it out of the page's storage, and moves the file into the store, reads it back, then deletes the file.
Where there is no store at all (no session bus, no `secret-tool`, `PILL_KEYCHAIN=0`) the token is kept in
that file, readable by its owner only, and the log says so. A store that is there but locked, or that
refuses, is different: the app writes no file, leaves one that is there already, does not pair, and
opens at its sign-in page. The hub keeps running for your other devices. Unlock the store and open Pill
again.

**A browser's sign-in.** A browser has no such store, and keeps its device token in the page's storage,
which any script running in the page could read and send elsewhere. Where the hub offers
`web_token_hardening` (off for now, on with `PILL_HUB_FEATURES=web_token_hardening`), it holds one or both of
these instead, and the token leaves the page's storage once they were tried:

- **A session, on a page the hub itself serves.** The hub sets a cookie no script can read (`HttpOnly`,
  `SameSite=Strict`, and over https `Secure` with the `__Host-` prefix). A browser sends a cookie to every
  port of a host, so on `localhost` any other server you run there is sent it too. So the cookie is only half:
  the page keeps the other half, and neither opens anything alone. For each line the page trades both, at
  `POST /session/token`, for an access token good for one hello within a minute. The hub answers `/session/`
  only to a page of the very address and port asked. A cookie is replaced after 30 days of use, and ends after
  400 days without any. The one before stays good until its replacement is first used, and 10 minutes more, so an
  answer that never arrived signs nobody out.
- **A key, wherever the page is served over https or on this computer** (`app.pill.link` and the relay
  included). The browser makes an ECDSA P-256 key whose bytes no script can read, and signs a new challenge from
  the hub for each line. The signature names the hub and the device, so it is no use for another. The hub keeps
  the public half. It takes one only with the device's own token: a line signed in by a session or by the key
  before gives a device no new key. The hub's log names every key it keeps, and an Inbox notice says when one took
  another's place.

`keys.db` holds only a digest of each session and the public keys. Every use is checked against the device's
own row, so revoking a device ends all of it at once, wherever it is used from. "Sign out this device" revokes it
and deletes what the browser held. "Sign in again" only deletes what the browser held: the device stays in
Settings, Devices, until you remove it there. Four limits:

- **This protects what the browser stores, not a page that runs someone else's script.** A copy of the page's
  storage no longer signs anyone in. But a script running in the page acts as you for as long as it runs. It can
  read and send what you can, and pair another device, which stays until you remove it: it shows in Settings,
  Devices. It can also send an access token elsewhere, and a connection opened with it there within its minute
  can outlast the page: it ends when it closes, or when you remove the device. The script can't read the cookie or
  a key's bytes. It can sign with the key, or pass the key itself (not its bytes) to another page open in the same
  browser.
- Until this is on for everyone, the browser also keeps the device token encrypted under a second key of that
  kind, to sign in to a hub that was rolled back to an earlier version. A script in the page could have the
  browser decrypt it, and use it from elsewhere, or to have the hub keep a key of the script's own. It goes when
  that fallback does, and until then this risk is reduced, not closed.
- Over plain http to another machine a browser offers neither `Secure` cookies nor keys. The session is all
  there is, and anyone on that network path can read it, as they can the rest of the line.
- With the feature turned off again, the hub starts no new session and takes no key, but a session it gave before
  stays good until it ends or its device is removed. After going back to a release from before this, the app that
  release serves finds no token and says you are signed out: pair the browser again. An app newer than its hub
  (`app.pill.link`) signs in with the encrypted token instead.

## The Vault password

The master key lets the hub open every secret by itself. A Vault password takes that away for the
items in your Vault: cards, logins, one-time codes, API keys and custom secrets. It is optional and
off until you set one. Every hub offers it, unless it is started with
`PILL_HUB_FEATURES=-vault_password` and without `PILL_HUB_VAULT_PASSWORD=1`, which offers it whatever
the first says. A vault that is already locked stays locked, and can still be opened, on a hub that
does not offer it.

**What is locked.** Every Vault item except what the hub itself must read to run: its own secrets,
the sign-ins it holds, and any secret that something you set up signs in with (an account, a
channel, a Git account, a connection, an MCP server, a sandbox provider). Those stay under the
master key alone. A secret you named `lease:...` before the hub reserved that name also stays
outside. Turning the password on in the app says how many of your items were left out; a link that
sets it up does not.

**How it is sealed.** Everything uses published primitives, with nothing of our own design:
- The vault has an X25519 key pair. Each item is sealed to its public key (`PVE2`): a fresh ephemeral
  key for each item, HKDF-SHA256 over the shared secret, then XChaCha20-Poly1305 with the item's name
  and version as associated data, so a sealed value copied to another item or version does not open.
- An item is padded before it is sealed: to 256 bytes, then to the next power of two up to 4 KiB, then
  to the next multiple of 4 KiB. The file shows that size, not the item's own. Items sealed by an
  earlier hub (`PVE1`) are not padded; they still open, and are padded when they are next saved. A
  secret under the master key alone is not padded either. A hub from before padding cannot open a
  `PVE2` item: put back to such a version, it runs, but those items open only once it is updated again.
- That sealed value is sealed again under the hub's master key (`PAE1`), as every secret is. Opening
  an item takes both the master key and the vault's secret key.
- The vault's secret key is stored only wrapped, twice: under a key made from your password with
  Argon2id (64 MiB, three passes, one lane, a random 16-byte salt), and under a key made from your
  recovery key with HKDF-SHA256 (its own salt).
- The recovery key is 256 random bits (`PRK1-...`), shown once when you set the password or ask for a
  new one. Neither it nor the password is ever stored.

Because sealing needs only the public key, the hub can add items while locked (a password manager's
sync, a secret form) without being able to read them back. Turning the password off puts every item
back under the master key alone.

**How an item is used.** With a password on, no standing grant uses an item. A thread asks, and you
type the password in Inbox or on a link. A plain yes is refused. The hub opens that one item, wipes
the vault's secret key, and keeps the value in memory as an unlock:
- It belongs to one ask, one item and one kind of use, and ends unused after four hours. Only the
  thread that asked can use it, with one exception: a card purchase you approve for a project. Any
  thread of that project that can see the ask can pay with it by naming the ask, so the thread that
  asked can hand the purchase on. They share one checkout, in one browser tab, with the limits below.
  This holds only when a thread of that same project asked, or the project asked outside any thread,
  and it ends if the ask moves to another project. A purchase asked for outside a project, and every
  unlock that is not a purchase (a login, a code, a job's variable, a card on its own), stays with
  the thread that asked.
- A one-time code or a job's variable uses it up at once. A card or login fill turns it into one
  checkout or sign-in, at most 10 fields, within five minutes, in the browser tab it was first used in.
  A login typed by computer use is held to what its first field named instead: one app window; one app;
  or, where it names neither, the desktop, which is whatever is in front (a password only with
  `focused: true`, for a system prompt).
- It ends if you take the yes back, the item changes, the password changes or is turned off, or the
  hub restarts. A job that waited is checked again before it is given anything, and never runs if its
  unlock is gone. For a job in a sandbox, that check comes before its folder is sent there: a yes you
  take back during the upload can still be used, once, by that job.

Replacing a locked login that an agent asked for takes the password too, typed in the ask itself. The
hub checks it as any other try and opens that one login only to keep what the ask never shows you: its
label, the addresses it has already, its notes and its one-time code key, and its username where you
leave that blank. It then seals the new one and wipes the vault's secret key. No unlock is made: the
Vault stays locked, and the thread is told only the name the login is kept under. A login that the
asking work may not reach is refused before the password is tried.

Unlocking **Settings → Vault** is separate. It lets that one screen show and change items until 15
minutes pass unused, and never unlocks anything for a thread.

The hub wipes passwords, recovery keys, the vault's secret key and unlocked values from memory when
it is done with them, except for these copies:
- **Some answers, for five minutes.** These can hold a new recovery key (setting or changing the
  password), the token that keeps **Settings → Vault** open, a secret form's link or a one-time code.
  The hub keeps each so that a screen whose connection dropped can ask again and still be shown it.
  It wipes it within about ten seconds of the five minutes ending, counting only the time its
  machine is awake. Until then, another of your screens that knew the command's random id would be
  told the same answer without the password. To recognise the command later, the hub keeps a hash
  made without any password, recovery key, token or item value.
- **Copies made while a message travels.** The code that reads and writes network connections has
  buffers of its own. They are freed or reused, not wiped.
- **A card or login field being typed.** The copy sent to the machine that types it into the page is
  ordinary memory in the hub, freed but not wiped.
- **A job's variable.** The copy handed to a job is ordinary memory, freed but not wiped.

No password, recovery key, Settings token or unlocked item is ever written to the record, a
transcript or a log. A form link or one-time code a thread asks for is in that thread's transcript.

**Links.** A thread can make an unlock link (`secrets.pill.link`) for its own ask. Your assistant can
make one for another thread's ask, and one that sets the password up. What you type is encrypted end
to end to your hub, as on any secret form. An unlock link takes three wrong passwords at most, and
works once. The recovery key of a password set up on a link is shown on that page alone. You can turn
unlock links off, so items are unlocked only in the app: links already sent then stop working and no
longer say what they were for.

**Guessing.** After five wrong passwords in a row each try waits longer, up to 30 seconds. The app and
links share one count, so wrong passwords typed on a link can make you wait in the app too. Passwords
are checked one at a time, and a try is counted in `keys.db` before it is checked, so neither many
tries at once nor a restart gives more of them. These limits hold on the running hub only. Someone who
has both `keys.db` and the master key can guess offline, as fast as Argon2id allows. For items that are
not synced from a password manager, the strength of your password is what protects you there. Synced
items have less protection (see below).

**What is cleaned up.** Turning the password on, changing it or turning it off rewrites `keys.db`:
SQLite's `secure_delete` overwrites the old values, then `VACUUM` and a truncated journal remove what
was left in free pages. If another program is reading `keys.db` at that moment, the clean-up finishes
later, and the hub logs it.

Setting or changing the password also cleans the copies the hub's own updates keep in
`<data>/backups`. A snapshot an update can be rolled back to gets the present `keys.db` and key files
in place of its own; every other folder there loses them. What cannot be done then is tried again,
within minutes at first and then up to an hour apart. The same is done when an item is locked later. A
hub that locked its vault before it did this does it once, soon after it starts.

With or without a Vault password, a secret you delete, one that goes with a password manager you
disconnect, and a value no longer kept because its source is on Live fetch are also removed from
`keys.db`'s free pages and journal and from every copy in `<data>/backups`. Only those are taken out:
each copy keeps the rest as it was, so an update can still be rolled back. This is done before you are
answered where you asked for it, and within minutes otherwise (up to about an hour for keys the hub
made for its own use). One exception: an item mirrored both ways with a password manager is unusable in
Pill as soon as you delete it, but its value stays in `keys.db` and in those copies until the manager
has accepted the delete, or you disconnect it; it is then removed from both within minutes. What cannot
be done then is tried again, up to an hour apart, and the hub logs it. A value you write over, rather
than delete, stays in those copies until later updates replace them.

Such a mirrored item can also come back into use before the manager has accepted the delete. This
happens if Pill gave up on sending the delete, or the item was changed in the manager before the delete
reached it. Pill gives up after five tries, or at once if the manager refuses the delete for good (a
KeePassXC file that Pill can only read, say). The next sync that finds the item there, and can open
Pill's copy of it, puts it back in use with the access you gave before. Pill then shows its delete as
failed, or the item as in conflict. Sync the source yourself to send a failed delete again, or settle
the conflict.

It also happens if the manager stops taking changes from Pill (Bitwarden switched to `bws`, which only
reads). Pill then drops a delete not sent yet, and the item is back in use with the access you gave
before. It shows as synced, not as failed, and Pill does not send that delete again: delete the item in
the manager instead. `bws` lists only what is in Secrets Manager, so the next full sync does not find a
login that came from `bw`: it is then unusable in Pill again, and removed from it 7 days later. If the
source has 20 items or more and over 80% of them are missing from that sync, Pill removes none of them,
and the item stays in use, until you say it may or a later full sync finds that this is no longer so.
Pill does not ask you first in that second case: add enough secrets in Secrets Manager that no more
than 80% are missing, say, and the next full sync makes the missing ones unusable, to be removed 7 days
later.

Copies made outside that folder (your own backups, disk snapshots, a hub you moved) and blocks an SSD
keeps after a rewrite still hold what they held: items under the master key alone, or a vault key
wrapped under your old password. Asking for a new recovery key as you change the password also gives
the vault a new key and seals every item to it, so an old copy and its password open nothing saved
since. Changing the password alone keeps the vault's key. Either way, if you think an old copy and its
password leaked, replace the secrets themselves.

**While the hub moves.** The password cannot be set, changed or turned off while the hub is being
copied to another machine, nor on the old copy afterwards. A change made then could be left behind.

**You are told.** Inbox gets a notice each time the password is set, changed or turned off, saying
whether that was in the app or on a link, and when. The hub notes it in `keys.db` in the same write as the
change itself, and keeps trying, across restarts, until the notice is posted. Only a member can
dismiss it: no agent can, your assistant included. If a recovery key was made and you were not shown
it (the hub restarted, or a link's page closed first), make a new one in **Settings → Vault**.

**What it does not protect against:**
- Someone who controls the running hub, or the device or page you type the password on. They can read
  the password as you type it, or an item while it is unlocked. The form at `secrets.pill.link` is a
  web page, so you also trust who serves it.
- Someone who has both `keys.db` and the master key, for items synced from a password manager:
  - The manager's own sign-in, where the hub keeps one, stays under the master key alone, so the hub
    can sync while locked. Whoever opens it can read the items from the manager itself.
  - The hub keeps a fingerprint of each synced field, the password included, to tell what changed. It
    is an HMAC-SHA256 whose key is also under the master key alone. A weak password can be guessed
    from it far faster than through Argon2id.
- What happens to a value after you unlock it. The job, page or site it is given to has it.
- Names and details. An item's name, kind, label, username and web addresses, and a card's holder,
  brand, last four digits and expiry, are not under the password, so threads can say what they need.
  Nor are the names of items you set access rules for (`vault_policies`), or the labels and scopes of
  the password managers you connected (`vault_sources`). **Settings → Vault** shows neither until it
  is unlocked, but both are still in what the hub sends your signed-in devices.
- Losing both the password and the recovery key. Nothing can open the items then.
