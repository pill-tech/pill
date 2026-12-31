//! pill.dev releases: how a release is described, signed and checked.
//!
//! - [`manifest`]: `release-manifest.json`, one release's version, channel,
//!   sequence, expiry, protocol range and artifacts with their SHA-256.
//! - [`sshsig`]: SSH signatures (`ssh-keygen -Y`), by a YubiKey's
//!   `sk-ssh-ed25519` key or a test key.
//! - [`webauthn`]: the same YubiKeys' ES256 signatures made in a browser
//!   (`pill-release-sign`), of a `webauthn-es256` key.
//! - [`root`]: `root.json`, the release keys (1-of-2 YubiKeys), rotated
//!   offline and revoked by fingerprint.
//! - [`keys`]: the roots baked into the build, one per channel (`stable`:
//!   the YubiKeys; `redpill`: the internal track's software key).
//! - [`keygen`]: which `ssh-keygen` signs with a YubiKey (`PILL_SSH_KEYGEN`,
//!   Homebrew's OpenSSH on macOS).
//! - [`trust`]: what a verifier remembers, and the check every install and
//!   update runs before it executes a byte.
//! - [`slsa`]: where a `stable` release was built: its SLSA provenance, a
//!   Sigstore bundle ([`sigstore`]) checked with no network and no `gh`.
//! - [`whats_new`]: the channel's What's New feed (`changelog/<channel>.json`),
//!   checked for plain words and rendered into a manifest's notes.
//! - [`github_notes`]: a GitHub Release's body, a Download & Install block
//!   (the release's own installers) above its What's New.
//!
//! No private release key is ever read here or held by CI: a release is
//! signed by `ssh-keygen -Y sign` on the maintainer's machine
//! (`pill-release sign`) or by a browser's WebAuthn (`pill-release-sign`),
//! with the YubiKey touched and its PIN given either way.

pub mod github_notes;
pub mod keygen;
pub mod keys;
pub mod manifest;
pub mod programs;
pub mod root;
pub mod sigstore;
pub mod slsa;
pub mod sshsig;
pub mod trust;
pub mod version;
pub mod webauthn;
pub mod whats_new;

pub use manifest::{Artifact, Manifest, ProtocolRange, MANIFEST_NAMESPACE};
pub use root::{Root, RootKey, ROOT_NAMESPACE};
pub use trust::{verify_bytes, verify_file, Check, TrustState};
pub use version::Version;
pub use webauthn::{WebAuthnKey, WebAuthnSig};
pub use whats_new::{check_feed_size, WhatsNewFeed, WhatsNewItem, WhatsNewRelease, WhatsNewSection, WHATS_NEW_MOST, WHATS_NEW_NAMESPACE, WHATS_NEW_SCHEMA, WHATS_NEW_WARN};

/// The armored signatures in a `.sig` file, of either kind, each exactly as
/// its bytes are there, its last line's ending with it: a WebAuthn signature
/// has one layout, and a copy tidied up here (`\r\n` made `\n`, say) could
/// pass where every other reader refuses the file. What is around them is
/// left out, as is one that is not closed.
pub fn split_signatures(text: &str) -> Vec<&str> {
    const KINDS: [(&str, &str); 2] = [(sshsig::BEGIN, sshsig::END), (webauthn::BEGIN, webauthn::END)];
    let mut out = Vec::new();
    let mut open: Option<(usize, &str)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if let Some((_, end)) = KINDS.iter().find(|(begin, _)| line.starts_with(begin)) {
            open = Some((at, end));
        }
        at += line.len();
        if let Some((from, _)) = open.filter(|(_, end)| line.starts_with(end)) {
            out.push(&text[from..at]);
            open = None;
        }
    }
    out
}

/// Why a release, a root or an artifact was refused. Each says it plainly:
/// an update that fails verification is refused loudly.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not readable: {0}")]
    Malformed(String),
    #[error("the signature is not valid: {0}")]
    BadSignature(String),
    #[error("signed by a key the release root does not name ({0})")]
    UnknownKey(String),
    #[error("signed by a revoked key ({0})")]
    RevokedKey(String),
    #[error("the manifest expired at {expires_at} (now {now})")]
    Expired { expires_at: u64, now: u64 },
    #[error("the manifest's sequence {got} is older than {highest}, the newest already taken")]
    StaleSeq { got: u64, highest: u64 },
    #[error("{to} is older than {from}, the version running; pass --allow-downgrade to go back")]
    Downgrade { to: String, from: String },
    #[error("the manifest is for the `{got}` channel, not `{want}`")]
    WrongChannel { got: String, want: String },
    #[error("no release root is pinned for the `{0}` channel")]
    UnknownChannel(String),
    #[error("the manifest needs root {manifest}; this verifier holds root {held}")]
    NeedsNewerRoot { manifest: u64, held: u64 },
    #[error("{name}: its SHA-256 is {got}, the manifest says {want}")]
    HashMismatch { name: String, got: String, want: String },
    #[error("{name}: {got} bytes, the manifest says {want}")]
    SizeMismatch { name: String, got: u64, want: u64 },
    /// The release's provenance could not be had.
    #[error("{name}: nothing says where it was built: {why}")]
    NoProvenance { name: String, why: String },
    /// It was had, and does not say what it must.
    #[error("{name}: its provenance does not verify: {why}")]
    BadProvenance { name: String, why: String },
    #[error("{0}")]
    Io(String),
}

impl Error {
    /// A short code for each refusal, as the hub and the e2e name it.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Malformed(_) => "malformed",
            Error::BadSignature(_) => "bad_signature",
            Error::UnknownKey(_) => "unknown_key",
            Error::RevokedKey(_) => "revoked_key",
            Error::Expired { .. } => "expired",
            Error::StaleSeq { .. } => "stale_seq",
            Error::Downgrade { .. } => "downgrade",
            Error::WrongChannel { .. } => "wrong_channel",
            Error::UnknownChannel(_) => "unknown_channel",
            Error::NeedsNewerRoot { .. } => "needs_newer_root",
            Error::HashMismatch { .. } => "hash_mismatch",
            Error::SizeMismatch { .. } => "size_mismatch",
            Error::NoProvenance { .. } => "no_provenance",
            Error::BadProvenance { .. } => "bad_provenance",
            Error::Io(_) => "io",
        }
    }
}
