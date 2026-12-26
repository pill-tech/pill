//! `release-trust`: `pill-release`'s [`TrustState`], the check every update
//! runs before a byte of it is executed, against an adversary.
//!
//! The release server publishes manifests the test asks for: the next
//! version, the same, or the one before; signed by either root key, a
//! stranger, the rotated key, or the Redpill key; and maybe forged:
//! tampered after signing, served with another release's binary, of the
//! wrong channel, expired, needing a root not yet walked to, or at a
//! sequence already taken (or below it). It also replays any manifest it
//! published, rotates the root (dropping the first key and maybe revoking
//! it) or tries a rotation a stranger signed. The verifier runs what an
//! installer runs, all of it real: [`TrustState::verify`] (with
//! `allow_downgrade` only when the member asked to go back), the artifact's
//! bytes against the manifest ([`verify_bytes`]), [`TrustState::accept`],
//! and [`TrustState::advance_root`]; it saves its state after each and may
//! start again from the file ([`TrustState::load_with`], reconciled
//! against this build's pinned root).
//!
//! The test knows the truth the verifier must find: which keys the root
//! trusts now, which sequence was taken last and with which manifest, what
//! runs and what ran before it. Held:
//!
//! - a release is installed only if a key the root trusts now signed those
//!   very bytes, for `stable`, unexpired, of a root it holds, with the
//!   binary built for that version (`release-installed-authentic`);
//! - the sequence never goes back, no two manifests share one, and the
//!   version never goes back but to the one that ran before, when the
//!   member asked (`release-no-rollback`);
//! - an honest, fresh release of a trusted key is taken, and a rotation
//!   the root signed is walked to while a forged one is not
//!   (`release-honest-taken`).
//!
//! Planted bug `installer-skips-artifact-hash`: the installer takes the
//! manifest and never checks the binary it downloads against it, so a
//! good manifest served with another release's binary installs that.

use std::path::PathBuf;

use pill_release::keys::{self, test};
use pill_release::manifest::{tarball_name, Artifact, Manifest, ProtocolRange};
use pill_release::root::{Root, RootKey, ROOT_NAMESPACE};
use pill_release::sshsig::{sign_ed25519, PublicKey};
use pill_release::trust::{sha256_file, verify_bytes, Check, TrustState, TRUST_FILE};
use pill_release::MANIFEST_NAMESPACE;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use super::{fail, setup};

pub const BUG: &str = "installer-skips-artifact-hash";
const HOST: &str = "verifier";
const CHANNEL: &str = "stable";
/// Unix seconds: the verifier's now, fixed.
const NOW: u64 = 1_800_000_000;
/// The version the verifier runs at the start.
const FIRST: u32 = 1;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Signer {
    Primary,
    Backup,
    /// A key no root names.
    Stranger,
    /// The key the first rotation adds.
    Rotated,
    /// Redpill's key: trusted for `redpill`, never for `stable`.
    Redpill,
}

impl Signer {
    fn openssh(self) -> String {
        match self {
            Signer::Primary => test::openssh(&test::primary()),
            Signer::Backup => test::openssh(&test::backup()),
            Signer::Stranger => test::openssh(&test::stranger()),
            Signer::Rotated => test::openssh(&test::rotated()),
            Signer::Redpill => test::openssh(&test::redpill_primary()),
        }
    }

    fn sign(self, bytes: &[u8], namespace: &str) -> String {
        let key = match self {
            Signer::Primary => test::primary(),
            Signer::Backup => test::backup(),
            Signer::Stranger => test::stranger(),
            Signer::Rotated => test::rotated(),
            Signer::Redpill => test::redpill_primary(),
        };
        sign_ed25519(&key, bytes, namespace)
    }
}

/// Which version a release is.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    Next,
    Same,
    /// The one that ran before (or one below the running one, at first).
    Before,
}

/// Which sequence it carries.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Seq {
    /// One above any the server ever used.
    Fresh,
    /// The one taken last.
    Taken,
    /// One below the one taken last.
    Below,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Forge {
    None,
    /// The manifest's bytes changed after they were signed.
    Tampered,
    /// Served with the binary of another version.
    MixedBinary,
    /// A manifest of the `redpill` channel.
    WrongChannel,
    Expired,
    /// It names a root one past the one the verifier holds.
    NeedsNewerRoot,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RelAct {
    /// A release presented to the verifier; `back`: the member asked to go
    /// back (`--allow-downgrade`).
    Publish { which: Which, seq: Seq, signer: Signer, forge: Forge, back: bool },
    /// A manifest published before, presented again with its signature
    /// and binary.
    Replay { index: usize },
    /// The root walks one version on, the rotated key added: the primary
    /// key dropped, or still listed and `revoke`d; signed by the backup key,
    /// or, if `forged`, by a stranger.
    Rotate { revoke: bool, forged: bool },
    /// The verifier starts again from its saved state.
    Restart,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RelReply {
    /// The release presented: its index among those published.
    pub index: Option<usize>,
    pub version: u32,
    pub seq: u64,
    /// The root the presented manifest names.
    pub manifest_root: u64,
    /// `installed`, `refused:<code>`, `rotated`, `restarted`.
    pub outcome: String,
    /// What runs now, and the bytes installed with it.
    pub running: u32,
    pub binary: String,
    /// The root the verifier holds: its version, and whether it trusts
    /// each key now.
    pub root_version: u64,
    pub trusts: Vec<(Signer, bool)>,
}

/// One manifest the server published.
#[derive(Clone)]
struct Published {
    bytes: Vec<u8>,
    signatures: Vec<String>,
    binary: Vec<u8>,
    version: u32,
    seq: u64,
    root_version: u64,
}

pub struct TrustApp {
    root: PathBuf,
    state: TrustState,
    running: u32,
    /// What ran before what runs: the one version the member may go back
    /// to.
    previous: Option<u32>,
    binary: Vec<u8>,
    published: Vec<Published>,
    /// The highest sequence the server ever used.
    server_seq: u64,
    /// The root the server signs with now.
    server_root: Root,
    bug: bool,
}

fn version(n: u32) -> String {
    format!("1.{n}.0")
}

fn number(version: &str) -> u32 {
    version.split('.').nth(1).and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The binary built for version `n`.
fn built(n: u32) -> Vec<u8> {
    format!("pill {} for linux x86_64", version(n)).into_bytes()
}

impl TrustApp {
    fn trust_path(&self) -> PathBuf {
        self.root.join(TRUST_FILE)
    }

    fn save(&self) -> Result<(), Failure> {
        self.state.save(&self.trust_path()).map_err(setup("the trust state"))
    }

    fn seen_seq(&self) -> Option<u64> {
        self.state.seen.get(CHANNEL).map(|s| s.seq)
    }

    fn artifact(&self, n: u32, body: &[u8]) -> Result<Artifact, Failure> {
        let file = self.root.join("artifact");
        std::fs::write(&file, body).map_err(setup("the artifact"))?;
        let name = tarball_name(&version(n), "linux", "x86_64");
        Ok(Artifact { sha256: sha256_file(&file).map_err(setup("the artifact"))?, size: body.len() as u64, url: format!("https://releases.pill.dev/{name}"), name, os: "linux".into(), arch: "x86_64".into(), kind: "cli".into(), mirrors: Vec::new() })
    }

    fn publish(&mut self, which: Which, seq: Seq, signer: Signer, forge: Forge) -> Result<usize, Failure> {
        let n = match which {
            Which::Next => self.running + 1,
            Which::Same => self.running,
            Which::Before => self.running.saturating_sub(1).max(1),
        };
        let seq = match (seq, self.seen_seq()) {
            (Seq::Taken, Some(taken)) => taken,
            (Seq::Below, Some(taken)) if taken > 0 => taken - 1,
            _ => {
                self.server_seq += 1;
                self.server_seq
            }
        };
        let index = self.published.len();
        let root_version = self.server_root.root_version + u64::from(forge == Forge::NeedsNewerRoot);
        let manifest = Manifest {
            schema: 1,
            channel: if forge == Forge::WrongChannel { keys::REDPILL_CHANNEL.into() } else { CHANNEL.into() },
            version: version(n),
            manifest_seq: seq,
            published_at: NOW - 60,
            expires_at: if forge == Forge::Expired { NOW - 1 } else { NOW + 86_400 },
            root_version,
            // Each manifest its own: two are never the same bytes.
            commit: format!("c{index}"),
            protocol_range: ProtocolRange { min: 1, max: 1 },
            min_node_version: "1.0.0".into(),
            min_native_version: None,
            schema_version: 1,
            notes: String::new(),
            interrupts_threads: Some(false),
            node_version: String::new(),
            artifacts: vec![self.artifact(n, &built(n))?],
        };
        let signed = manifest.render().into_bytes();
        let signatures = vec![signer.sign(&signed, MANIFEST_NAMESPACE)];
        let bytes = if forge == Forge::Tampered { String::from_utf8_lossy(&signed).replacen(&format!("\"{}\"", version(n)), &format!("\"{}\"", version(n + 7)), 1).into_bytes() } else { signed };
        // Another release's binary: the one before or after this one.
        let binary = if forge == Forge::MixedBinary { built(if n > 1 { n - 1 } else { n + 1 }) } else { built(n) };
        self.published.push(Published { bytes, signatures, binary, version: n, seq, root_version });
        Ok(index)
    }

    /// What an installer runs on one release; the outcome.
    fn install(&mut self, index: usize, back: bool) -> String {
        let p = self.published[index].clone();
        let current = version(self.running);
        // The member's go-back asks `--allow-downgrade` for the version
        // that ran before alone, as the hub does.
        let allow_downgrade = back && self.previous == Some(p.version);
        let check = Check { channel: CHANNEL, now: NOW, current: Some(&current), allow_downgrade };
        let manifest = match self.state.verify(&p.bytes, &p.signatures, &check) {
            Ok(m) => m,
            Err(err) => return format!("refused:{}", err.code()),
        };
        let Some(artifact) = manifest.artifact("linux", "x86_64", "cli") else { return "refused:no_artifact".into() };
        if !self.bug {
            if let Err(err) = verify_bytes(&p.binary, artifact) {
                return format!("refused:{}", err.code());
            }
        }
        self.state.accept(&manifest, &p.bytes);
        if let Err(err) = self.save() {
            return format!("refused:save:{}", err.message);
        }
        let installed = number(&manifest.version);
        if installed != self.running {
            self.previous = Some(self.running);
        }
        self.running = installed;
        self.binary = p.binary;
        "installed".into()
    }

    fn rotate(&mut self, revoke: bool, forged: bool) -> Result<String, Failure> {
        let primary = PublicKey::parse_openssh(&Signer::Primary.openssh()).map_err(setup("the primary key"))?.fingerprint();
        let mut next = self.server_root.clone();
        next.root_version += 1;
        next.keys = vec![
            RootKey { id: "fixture-backup".into(), key: Signer::Backup.openssh(), require_uv: false },
            RootKey { id: "fixture-rotated".into(), key: Signer::Rotated.openssh(), require_uv: false },
        ];
        if revoke {
            // Revoked yet still listed: only the revocation refuses it, not
            // its absence from the root.
            next.keys.insert(0, RootKey { id: "fixture-primary".into(), key: Signer::Primary.openssh(), require_uv: false });
            if !next.revoked.contains(&primary) {
                next.revoked.push(primary);
            }
        }
        let bytes = next.to_json().into_bytes();
        let signer = if forged { Signer::Stranger } else { Signer::Backup };
        let signatures = vec![signer.sign(&bytes, ROOT_NAMESPACE)];
        match self.state.advance_root(&bytes, &signatures) {
            Ok(()) => {
                self.server_root = next;
                self.save()?;
                Ok("rotated".into())
            }
            Err(err) => {
                if !forged {
                    // The server's own rotation is its, taken or not.
                    self.server_root = next;
                }
                Ok(format!("refused:{}", err.code()))
            }
        }
    }

    fn apply(&mut self, action: RelAct) -> Result<RelReply, Failure> {
        let mut reply = RelReply::default();
        match action {
            RelAct::Publish { which, seq, signer, forge, back } => {
                let index = self.publish(which, seq, signer, forge)?;
                reply.index = Some(index);
                reply.outcome = self.install(index, back);
            }
            RelAct::Replay { index } => {
                let index = index.min(self.published.len().saturating_sub(1));
                reply.index = Some(index);
                reply.outcome = self.install(index, false);
            }
            RelAct::Rotate { revoke, forged } => reply.outcome = self.rotate(revoke, forged)?,
            RelAct::Restart => {
                self.state = TrustState::load_with(&self.trust_path(), &keys::pinned_root()).map_err(setup("the saved trust state"))?;
                reply.outcome = "restarted".into();
            }
        }
        if let Some(p) = reply.index.map(|i| &self.published[i]) {
            (reply.version, reply.seq, reply.manifest_root) = (p.version, p.seq, p.root_version);
        }
        reply.running = self.running;
        reply.binary = String::from_utf8_lossy(&self.binary).into_owned();
        let root = self.state.root_for(CHANNEL).map_err(setup("the stable root"))?;
        reply.root_version = root.root_version;
        reply.trusts = [Signer::Primary, Signer::Backup, Signer::Stranger, Signer::Rotated, Signer::Redpill]
            .into_iter()
            .map(|s| {
                let probe = b"probe";
                (s, root.check(probe, MANIFEST_NAMESPACE, &[s.sign(probe, MANIFEST_NAMESPACE)]).is_ok())
            })
            .collect();
        Ok(reply)
    }
}

pub struct TrustHost;

impl Host for TrustHost {
    type App = TrustApp;
    type Action = RelAct;
    type Reply = RelReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<TrustApp, Failure> {
        let base = if ctx.data_dir.is_empty() { std::env::temp_dir() } else { PathBuf::from(&ctx.data_dir) };
        let root = base.join("tear-w7-release-trust");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).map_err(setup("the verifier's folder"))?;
        // A verifier under test: the test keys in a root one past the pin.
        let state = test::seeded_trust();
        let server_root = state.root_for(CHANNEL).map_err(setup("the stable root"))?;
        let app = TrustApp { root, state, running: FIRST, previous: None, binary: built(FIRST), published: Vec::new(), server_seq: 0, server_root, bug: ctx.bug.as_deref() == Some(BUG) };
        app.save()?;
        Ok(app)
    }

    fn act(&self, app: &mut TrustApp, action: RelAct, _ctx: &HostCtx) -> Result<RelReply, Failure> {
        app.apply(action)
    }

    fn observe(&self, app: &TrustApp, _ctx: &HostCtx) -> Option<Value> {
        Some(json!({ "running": app.running, "seen": app.state.seen.get(CHANNEL).map(|s| s.seq), "published": app.published.len(), "server_root": app.server_root.root_version }))
    }

    fn close(&self, app: TrustApp, _ctx: &HostCtx) {
        let _ = std::fs::remove_dir_all(&app.root);
    }
}

/// One release the test asked for, as it knows it to be.
#[derive(Clone, Debug, Serialize)]
struct Truth {
    version: u32,
    seq: u64,
    signer: Signer,
    forge: Forge,
    /// The root it names: one the verifier does not hold yet is refused
    /// until it walks there, then may be taken (a replay after rotation).
    root: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrustTruth {
    /// The keys the stable root trusts now, and those it revoked.
    trusted: Vec<Signer>,
    revoked: bool,
    root_rotations: u64,
    /// The release taken last: its index and seq.
    taken: Option<(usize, u64)>,
    running: u32,
    /// What ran before what runs now.
    before: Option<u32>,
    published: Vec<Truth>,
    reached: Vec<(usize, &'static str)>,
}

impl Default for TrustTruth {
    fn default() -> Self {
        TrustTruth { trusted: vec![Signer::Primary, Signer::Backup], revoked: false, root_rotations: 0, taken: None, running: FIRST, before: None, published: Vec::new(), reached: Vec::new() }
    }
}

impl TrustTruth {
    /// Why the release at `index` must be refused by a verifier holding
    /// root `held`, if it must.
    fn refusal(&self, index: usize, back: bool, held: u64) -> Option<&'static str> {
        let t = &self.published[index];
        if !self.trusted.contains(&t.signer) {
            return Some("a key the root does not trust now");
        }
        match t.forge {
            Forge::None | Forge::MixedBinary | Forge::NeedsNewerRoot => {}
            Forge::Tampered => return Some("bytes changed after signing"),
            Forge::WrongChannel => return Some("another channel"),
            Forge::Expired => return Some("expired"),
        }
        if t.root > held {
            return Some("a root not yet held");
        }
        if let Some((taken, seq)) = self.taken {
            if t.seq < seq || (t.seq == seq && taken != index) {
                return Some("a sequence already taken");
            }
        }
        let went_back = t.version < self.running;
        if went_back && !(back && self.before == Some(t.version)) {
            return Some("an older version, unasked");
        }
        if t.forge == Forge::MixedBinary {
            return Some("another release's binary");
        }
        None
    }
}

/// Each label, with its `cover:` floor (%): `tear-cover-calibrate.mjs`'s
/// over seeds 1..12, held on 13..24 (TEAR-W7); a floor it put at 100 is
/// kept at 95, so one trial in 200 that misses it is no failure.
const REACHED: [(&str, f64); 7] = [("installed", 98.0), ("refused-forged", 95.0), ("refused-stale", 84.0), ("refused-mixed-binary", 21.0), ("rotated", 23.0), ("went-back-asked", 5.0), ("replay-refused", 48.0)];

pub struct TrustTest;

impl Test for TrustTest {
    type State = TrustTruth;
    type Action = RelAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "release-trust".to_owned(),
            description: Some("pill-release's TrustState against forged, replayed, tampered, mixed and rotated releases: only authentic, fresh releases install, and nothing goes back unasked".to_owned()),
            max_steps: Some(16),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|(label, floor)| CoverRequirement { label: (*label).to_owned(), min_percent: *floor }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, TrustHost)
    }

    fn state(&self) -> TrustTruth {
        TrustTruth::default()
    }

    fn choices(&self, w: &World<'_, TrustTruth>) -> Vec<Choice<RelAct>> {
        let mut choices = Vec::new();
        // Honest releases most of the time, so versions move on.
        for signer in [Signer::Primary, Signer::Backup, Signer::Rotated] {
            choices.push(Choice::exact(RelAct::Publish { which: Which::Next, seq: Seq::Fresh, signer, forge: Forge::None, back: false }).weight(4));
        }
        for signer in [Signer::Primary, Signer::Backup, Signer::Stranger, Signer::Rotated, Signer::Redpill] {
            for forge in [Forge::None, Forge::Tampered, Forge::MixedBinary, Forge::WrongChannel, Forge::Expired, Forge::NeedsNewerRoot] {
                choices.push(Choice::exact(RelAct::Publish { which: Which::Next, seq: Seq::Fresh, signer, forge, back: false }));
            }
        }
        for which in [Which::Same, Which::Before] {
            for seq in [Seq::Fresh, Seq::Taken, Seq::Below] {
                for back in [false, true] {
                    choices.push(Choice::exact(RelAct::Publish { which, seq, signer: Signer::Backup, forge: Forge::None, back }));
                }
            }
        }
        for seq in [Seq::Taken, Seq::Below] {
            choices.push(Choice::exact(RelAct::Publish { which: Which::Next, seq, signer: Signer::Backup, forge: Forge::None, back: false }));
        }
        for index in 0..w.state.published.len().min(6) {
            choices.push(Choice::exact(RelAct::Replay { index }));
        }
        for revoke in [false, true] {
            choices.push(Choice::exact(RelAct::Rotate { revoke, forged: false }));
        }
        choices.push(Choice::exact(RelAct::Rotate { revoke: false, forged: true }));
        choices.push(Choice::exact(RelAct::Restart).weight(2));
        choices
    }

    fn act(&self, w: &mut World<'_, TrustTruth>, action: RelAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, TrustTruth>, sent: &Sent, reply: Value) -> Result<(), Failure> {
        let action: RelAct = sent.decode()?;
        let r: RelReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        let s = &mut w.state;
        s.reached.retain(|(at, _)| *at == step);
        let presented = match action {
            RelAct::Publish { signer, forge, back, .. } => Some((Some((signer, forge)), back)),
            RelAct::Replay { .. } => Some((None, false)),
            _ => None,
        };
        match action {
            RelAct::Publish { .. } | RelAct::Replay { .. } => {
                let (Some((published, back)), Some(index)) = (presented, r.index) else {
                    return fail("decode", "a release presented with no index");
                };
                if let Some((signer, forge)) = published {
                    if index != s.published.len() {
                        return fail("decode", format!("published {index}, the test counted {}", s.published.len()));
                    }
                    s.published.push(Truth { version: r.version, seq: r.seq, signer, forge, root: r.manifest_root });
                }
                // Only a rotation moves the root held: the same before and after.
                let refusal = s.refusal(index, back, r.root_version);
                let installed = r.outcome == "installed";
                let t = s.published[index].clone();
                match (installed, refusal) {
                    (true, Some(why)) => {
                        let name = match why {
                            "a sequence already taken" | "an older version, unasked" => "release-no-rollback",
                            _ => "release-installed-authentic",
                        };
                        return fail(name, format!("installed {} (seq {}, {:?}, {:?}): {why}", version(t.version), t.seq, t.signer, t.forge));
                    }
                    (false, None) => {
                        return fail("release-honest-taken", format!("refused {} (seq {}, {:?}) with {}: an honest, fresh release of a trusted key", version(t.version), t.seq, t.signer, r.outcome));
                    }
                    (true, None) => {
                        if r.running != t.version || r.binary.as_bytes() != built(t.version).as_slice() {
                            return fail("release-installed-authentic", format!("installed {} but runs {} with {:?}", version(t.version), r.running, r.binary));
                        }
                        if t.version < s.running {
                            s.reached.push((step, "went-back-asked"));
                        }
                        if t.version != s.running {
                            s.before = Some(s.running);
                        }
                        s.running = t.version;
                        s.taken = Some((index, t.seq));
                        s.reached.push((step, "installed"));
                    }
                    (false, Some(why)) => {
                        let label = match why {
                            "a sequence already taken" | "an older version, unasked" => "refused-stale",
                            "another release's binary" => "refused-mixed-binary",
                            _ => "refused-forged",
                        };
                        s.reached.push((step, label));
                        if let RelAct::Replay { .. } = action {
                            s.reached.push((step, "replay-refused"));
                        }
                    }
                }
            }
            RelAct::Rotate { revoke, forged } => {
                let taken = r.outcome == "rotated";
                if taken == forged {
                    return fail("release-honest-taken", format!("a rotation {} was {}", if forged { "a stranger signed" } else { "the root signed" }, r.outcome));
                }
                if taken {
                    s.trusted = vec![Signer::Backup, Signer::Rotated];
                    s.revoked |= revoke;
                    s.root_rotations += 1;
                    s.reached.push((step, "rotated"));
                }
            }
            _ => {}
        }
        // The verifier trusts exactly the keys the test knows it does,
        // after a restart too.
        for (signer, trusted) in &r.trusts {
            if *trusted != s.trusted.contains(signer) {
                return fail("release-installed-authentic", format!("the verifier's root (version {}) trusts {signer:?}: {trusted}; it should not be {trusted}", r.root_version));
            }
        }
        if r.running != s.running {
            return fail("release-no-rollback", format!("{} runs; the last release installed was {}", version(r.running), version(s.running)));
        }
        Ok(())
    }

    fn check(&self, w: &World<'_, TrustTruth>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        Ok(())
    }
}
