//! Runs what `pill-link-crypto` does with keys, then reads the stack below
//! for what was left there. README.md says when and how to run it.

mod needles;
mod stack;

/// The crate's own `channel.rs`, compiled in: with it, sessions are made from
/// known keys. The handshakes scanned are the built crate's.
#[path = "../../../vendor/pill-link/crates/crypto/src/channel.rs"]
#[allow(dead_code)]
mod channel;
// What `channel.rs` takes from its crate's root.
pub use pill_link_crypto::{CryptoError, KIND_CLOSE, KIND_FINAL, KIND_MORE, MAGIC, MAGIC_V2, MAX_FRAGMENT, TAG_LEN};

use std::hint::black_box;

use needles::{Handshake, Needles, secret_for};
use pill_link_crypto::{EarlyKeys, HubIdentity, Initiator, MAX_FRAGMENT_V2};
use stack::{Shot, scan};

/// The zeros in a row that show a wipe ran. It writes 16 KiB of them
/// (`STACK_WIPE` in `channel.rs`); unwinding on from a panic writes over all
/// but 9 KiB. Without a wipe no case left more than about 1 KiB.
const WIPED: usize = 4 * 1024;

#[derive(Default)]
struct Report {
    left: usize,
    unwiped: usize,
    broken: usize,
}

impl Report {
    /// A case that should leave nothing, though it wipes nothing.
    fn clean(&mut self, name: &str, needles: &Needles, case: impl FnMut()) {
        let shot = scan(case);
        self.line(name, needles.find(&shot), &format!("used {} B", shot.touched()));
    }

    /// A case that should wipe the stack, and leave nothing.
    fn wiped(&mut self, name: &str, needles: &Needles, case: impl FnMut()) {
        let shot = scan(case);
        self.say(name, &shot, needles.find(&shot));
    }

    /// Finding nothing does not show that a wipe ran, so its zeros are looked
    /// for too.
    fn say(&mut self, name: &str, shot: &Shot, found: Option<String>) {
        let zeros = shot.zeros();
        let unwiped = zeros < WIPED;
        self.unwiped += usize::from(unwiped);
        let wiped = if unwiped { "NOT WIPED, zeros" } else { "wiped" };
        self.line(name, found, &format!("used {} B, {wiped} {zeros} B", shot.touched()));
    }

    fn line(&mut self, name: &str, found: Option<String>, stack: &str) {
        self.left += usize::from(found.is_some());
        let result = found.map_or("clean".into(), |found| format!("LEFT   {found}"));
        println!("  {name:<34} {result} ({stack})");
    }

    /// A case that leaves something on purpose: if it is not found, the scan
    /// itself does not work.
    fn control(&mut self, name: &str, needles: &Needles, case: impl FnMut()) {
        self.found(name, needles.find(&scan(case)));
    }

    fn found(&mut self, name: &str, found: Option<String>) {
        self.broken += usize::from(found.is_none());
        let result = found.map_or("NOT FOUND: the scan is broken".into(), |found| {
            format!("found, as it should be: {found}")
        });
        println!("  {name:<34} {result}");
    }
}

/// Leaves copies of `key` over about 8 KiB of stack, and none in aarch64's
/// vector registers: unwinding on from the wipe spills them all to the stack
/// (LLVM's libunwind does), and registers are not what the wipe is for.
#[inline(never)]
fn leave(key: &[u8; 32]) {
    black_box(&[*key; 256]);
    #[cfg(target_arch = "aarch64")]
    // SAFETY: writes only the registers it names.
    unsafe {
        std::arch::asm!(
            "movi v0.2d, #0", "movi v1.2d, #0", "movi v2.2d, #0", "movi v3.2d, #0",
            "movi v4.2d, #0", "movi v5.2d, #0", "movi v6.2d, #0", "movi v7.2d, #0",
            out("v0") _, out("v1") _, out("v2") _, out("v3") _,
            out("v4") _, out("v5") _, out("v6") _, out("v7") _,
        );
    }
}

fn controls(report: &mut Report) {
    println!("controls");
    let key = needles::bytes("control");
    let needles = Needles::default().secret("key", &key);
    report.control("a copy left", &needles, || leave(&key));
    let public = *x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(key)).as_bytes();
    let shot = scan(|| leave(&key));
    report.found("a private key, by its public key", secret_for(&shot, &public));
    let zeros = shot.zeros();
    let few = (zeros < WIPED).then(|| format!("{zeros} zeros in a row"));
    report.found("no wipe, where there was none", few);

    // What the crate does with keys, with nothing to wipe up after it.
    let scalar = Needles::default().scalar("scalar", &key);
    let name = "X25519 public key, no wipe";
    let found = scalar.find(&scan(|| {
        let secret = x25519_dalek::StaticSecret::from(key);
        black_box(x25519_dalek::PublicKey::from(&secret));
    }));
    if found.is_none() && !matches!(env!("LTO"), "false" | "off") {
        println!("  {name:<34} nothing, as LTO may have it: \"device: make\" shows only that it wiped");
    } else {
        report.found(name, found);
    }
    let prk = Needles::default().hmac("key", &key);
    report.control("HKDF expanding, no wipe", &prk, || {
        let mut out = [0; 32];
        hkdf::Hkdf::<sha2::Sha256>::from_prk(&key)
            .unwrap()
            .expand(b"label", &mut out)
            .unwrap();
        black_box(out);
    });
    use aes_gcm::aead::Aead;
    let nonce = [0; 12];
    let aes = Needles::default().aes(&key);
    let mut cipher = None;
    report.control("AES-256-GCM made, no wipe", &aes, || {
        cipher = Some(Box::new(<aes_gcm::Aes256Gcm as aes_gcm::KeyInit>::new((&key).into())));
    });
    let cipher = cipher.unwrap();
    let mut sealed = Vec::new();
    report.control("AES-256-GCM sealing, no wipe", &aes, || {
        sealed = cipher.encrypt((&nonce).into(), &[7u8; 100][..]).unwrap();
    });
    report.control("AES-256-GCM opening, no wipe", &aes, || {
        black_box(cipher.decrypt((&nonce).into(), &sealed[..]).unwrap());
    });

    std::panic::set_hook(Box::new(|_| {}));
    let panics = || {
        leave(&key);
        std::panic::resume_unwind(Box::new(()));
    };
    report.control("a panic, no wipe", &needles, || {
        _ = std::panic::catch_unwind(panics);
    });
    report.wiped("a panic in with_stack_wiped", &needles, || {
        _ = std::panic::catch_unwind(|| channel::with_stack_wiped(panics));
    });
    _ = std::panic::take_hook();
}

fn sessions(report: &mut Report, name: &str, suite: channel::Suite) {
    use channel::{MessageOpener, MessageSealer, Session};
    println!("{name}: a session from known keys");
    let (a, b) = (needles::bytes("a"), needles::bytes("b"));
    let mut needles = Needles::default().secret("key", &a).secret("key", &b);
    if suite != channel::Suite::V1 {
        needles = needles.aes(&a).aes(&b);
    }
    let sender = || Session::with_suite(suite, &a, &b, [0; 16]);
    let receiver = || Session::with_suite(suite, &b, &a, [0; 16]);

    let mut made = None;
    report.wiped("make", &needles, || made = Some(sender()));
    let mut halves = None;
    report.clean("split and move", &needles, || {
        let (sealer, opener) = made.take().unwrap().split();
        halves = Some(black_box((
            MessageSealer::new(sealer),
            MessageOpener::new(opener, 1 << 20),
        )));
    });
    report.clean("drop", &needles, || drop(halves.take()));

    let mut sizes = vec![0, 1, 100, 1000, 2048, 16 * 1024, suite.max_fragment()];
    sizes.dedup();
    for size in sizes {
        let data = vec![7; size];
        let (mut x, mut y) = (sender(), receiver());
        let mut sealed = Vec::new();
        report.wiped(&format!("seal {size}"), &needles, || {
            sealed = x.seal(KIND_FINAL, &data).unwrap()
        });
        report.wiped(&format!("open {size}"), &needles, || {
            drop(black_box(y.open(&sealed).unwrap()))
        });
        sealed[0] ^= 1;
        let mut y = receiver();
        report.wiped(&format!("refuse {size}"), &needles, || {
            assert!(y.open(&sealed).is_err())
        });
    }
}

/// The hub's and the device's clock in version 3's handshakes.
const NOW: u64 = 1_800_000_000_000;
const EARLY: &[&[u8]] = &[b"hello", b"open"];
const EARLY_ID: [u8; 8] = [7; 8];

/// `fragment`: from version 2 on. `early`: version 3, which says something in
/// its hello.
fn handshakes(report: &mut Report, name: &str, v2: Option<usize>, early: bool) {
    println!("{name}: handshakes");
    let seed = needles::bytes("identity");
    let hub = HubIdentity::from_secret_bytes(&seed);
    let (device_secret, hub_secret) = (needles::bytes("device"), needles::bytes("hub"));
    let early_secret = needles::bytes("early key");
    let keys = || EarlyKeys::from_secret(EARLY_ID, early_secret, NOW);
    let to = keys().current();
    let device = || match v2 {
        Some(fragment) if early => {
            Initiator::from_secret_v3(hub.hub_key(), device_secret, fragment, NOW, &to, EARLY).unwrap()
        }
        Some(fragment) => Initiator::from_secret_v2(hub.hub_key(), device_secret, fragment),
        None => Initiator::from_secret(hub.hub_key(), device_secret),
    };
    let fragment = v2.unwrap_or(MAX_FRAGMENT);
    // Made ahead, where a case is not to see them made.
    let answering = std::cell::Cell::new(None);
    let respond = |hello: &[u8]| {
        if !early {
            return pill_link_crypto::respond_limited_with_secret(&hub, hello, hub_secret, fragment);
        }
        // Keys that have read nothing yet: a hello they know is not read, and
        // the session's keys would not be those looked for.
        let keys = answering.take().unwrap_or_else(&keys);
        pill_link_crypto::respond_early_with_secret(&hub, hello, hub_secret, fragment, &keys, NOW).map(|done| {
            assert_eq!(done.early, EARLY);
            (done.session, done.reply)
        })
    };

    let hello = device().hello();
    let (session, reply) = respond(&hello).unwrap();
    let shared = Handshake {
        hub_key: *hub.hub_key().as_bytes(),
        hello: &hello,
        reply: &reply,
        device_secret,
        early: to.key,
    }
    .needles(session.session_id());

    // The test-only entry points take the secret by value, so their caller
    // always holds a copy: the secrets themselves are looked for below, where
    // the crate makes them.
    let of_device = shared.clone().scalar("device secret's scalar", &device_secret);
    let mut of_hub = shared.scalar("hub secret's scalar", &hub_secret).identity(&seed);
    if early {
        of_hub = of_hub.scalar("early key's scalar", &early_secret);
        // As with the ephemeral secrets, `from_secret`'s caller holds a copy.
        report.wiped("hub: make an early key", &of_hub, || drop(black_box(keys())));
        let held = keys();
        let whole = of_hub.clone().secret("early key's secret", &early_secret);
        report.wiped("hub: turn the early keys", &whole, || held.turn_early());
        report.wiped("hub: wipe an early key", &whole, || held.turn_early());
        let mut made = None;
        let shot = scan(|| made = Some(EarlyKeys::new()));
        report.say("hub: make early keys, random", &shot, secret_for(&shot, &made.unwrap().current().key));
        answering.set(Some(keys()));
    }

    let mut made = Some(device());
    let of_finish = of_device.clone().secret("device secret", &device_secret);
    let mut finished = None;
    report.wiped("device: finish", &of_finish, || {
        finished = Some(made.take().unwrap().finish(&reply).unwrap())
    });
    let mut forged = reply.clone();
    *forged.last_mut().unwrap() ^= 1;
    let mut made = Some(device());
    report.wiped("device: refuse a forged reply", &of_finish, || {
        assert!(made.take().unwrap().finish(&forged).is_err());
    });
    report.wiped("device: make", &of_device, || drop(black_box(device())));
    let mut answered = None;
    report.wiped("hub: respond", &of_hub, || answered = Some(respond(&hello).unwrap()));
    // Making a cipher wipes too, which hides whether the handshake's own wipe
    // ran. This is refused once the secret is used, before a cipher is made.
    // A forged reply does the same for `finish`.
    let mut weak = hello.clone();
    weak[5..37].fill(0);
    report.wiped("hub: refuse a weak key", &of_hub, || {
        assert!(matches!(respond(&weak), Err(CryptoError::WeakKey)));
    });
    report.wiped("hub: refuse a weak key, random", &of_hub, || {
        let refused = pill_link_crypto::respond_limited(&hub, &weak, fragment);
        assert!(matches!(refused, Err(CryptoError::WeakKey)));
    });

    let mut opener = finished.unwrap().split().1;
    report.wiped("hub: respond, seal, drop", &of_hub, || {
        let (session, _) = respond(&hello).unwrap();
        let (sealer, _) = session.split();
        let frames = pill_link_crypto::MessageSealer::new(sealer)
            .seal_message(b"hello")
            .unwrap();
        black_box(frames);
    });
    let sealed = answered.unwrap().0.seal(KIND_FINAL, b"hello").unwrap();
    assert_eq!(opener.open(&sealed).unwrap().1, b"hello");

    // The entry points Pill calls, whose secrets are random.
    let mut made = None;
    let shot = scan(|| {
        made = Some(match v2 {
            Some(fragment) if early => Initiator::new_v3(hub.hub_key(), fragment, NOW, &to, EARLY).unwrap(),
            Some(fragment) => Initiator::new_v2(hub.hub_key(), fragment),
            None => Initiator::new(hub.hub_key()),
        });
    });
    let hello = made.as_ref().unwrap().hello();
    report.say(
        "device: make, random secret",
        &shot,
        secret_for(&shot, hello[5..37].try_into().unwrap()),
    );

    let mut reply = Vec::new();
    let shot = scan(|| reply = pill_link_crypto::respond_limited(&hub, &hello, fragment).unwrap().1);
    report.say(
        "hub: respond, random secret",
        &shot,
        secret_for(&shot, reply[5..37].try_into().unwrap()),
    );

    let shot = scan(|| drop(black_box(made.take().unwrap().finish(&reply).unwrap())));
    report.say(
        "device: finish, random secret",
        &shot,
        secret_for(&shot, hello[5..37].try_into().unwrap()),
    );
}

/// The AES code this build uses on this CPU, chosen as `aes` chooses it.
fn aes_backend() -> &'static str {
    if !aes_gcm::aes::hardware_accelerated() {
        return "software";
    }
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("vaes") {
        return if is_x86_feature_detected!("avx512f") {
            "vaes512"
        } else {
            "vaes256"
        };
    }
    "aes"
}

/// Takes the AES backend this run is meant to scan, if it matters which.
fn main() {
    let backend = aes_backend();
    println!(
        "arch {}, opt-level {}, LTO {}, AES backend {backend}",
        std::env::consts::ARCH,
        env!("OPT_LEVEL"),
        env!("LTO")
    );
    if let Some(wanted) = std::env::args().nth(1).filter(|wanted| wanted != backend) {
        println!("WRONG BACKEND: this was to scan {wanted}");
        std::process::exit(2);
    }
    let report = std::thread::Builder::new()
        .stack_size(4 * stack::REGION)
        .spawn(|| {
            let mut report = Report::default();
            controls(&mut report);
            sessions(&mut report, "version 1", channel::Suite::V1);
            sessions(
                &mut report,
                "version 2",
                channel::Suite::V2 {
                    fragment: MAX_FRAGMENT_V2,
                },
            );
            handshakes(&mut report, "version 1", None, false);
            handshakes(&mut report, "version 2", Some(MAX_FRAGMENT_V2), false);
            handshakes(&mut report, "version 3", Some(MAX_FRAGMENT_V2), true);
            report
        })
        .unwrap()
        .join()
        .unwrap();
    println!(
        "{} cases left something, {} were not wiped",
        report.left, report.unwiped
    );
    std::process::exit(match (report.broken, report.left + report.unwiped) {
        (0, 0) => 0,
        (0, _) => 1,
        _ => 2,
    });
}
