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
use pill_link_crypto::{HubIdentity, Initiator, MAX_FRAGMENT_V2};
use stack::scan;

#[derive(Default)]
struct Report {
    left: usize,
    broken: usize,
}

impl Report {
    /// A case that should leave nothing.
    fn clean(&mut self, name: &str, needles: &Needles, case: impl FnMut()) {
        let shot = scan(case);
        let found = needles.find(&shot);
        self.say(name, shot.touched(), found);
    }

    fn say(&mut self, name: &str, touched: usize, found: Option<String>) {
        self.left += usize::from(found.is_some());
        let result = found.map_or("clean".into(), |found| format!("LEFT   {found}"));
        println!("  {name:<34} {result} (used {touched} B)");
    }

    /// A case that leaves something on purpose: if it is not found, the scan
    /// itself does not work.
    fn control(&mut self, name: &str, needles: &Needles, case: impl FnMut()) {
        let found = needles.find(&scan(case)).is_some();
        self.broken += usize::from(!found);
        println!(
            "  {name:<34} {}",
            if found {
                "found, as it should be"
            } else {
                "NOT FOUND: the scan is broken"
            }
        );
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
    let found = secret_for(&scan(|| leave(&key)), &public).is_some();
    report.broken += usize::from(!found);
    println!(
        "  a private key, by its public key   {}",
        if found {
            "found, as it should be"
        } else {
            "NOT FOUND: the scan is broken"
        }
    );

    // The ciphers themselves, with nothing to wipe up after them.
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
    report.clean("a panic in with_stack_wiped", &needles, || {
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
    report.clean("make", &needles, || made = Some(sender()));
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
        report.clean(&format!("seal {size}"), &needles, || {
            sealed = x.seal(KIND_FINAL, &data).unwrap()
        });
        report.clean(&format!("open {size}"), &needles, || {
            drop(black_box(y.open(&sealed).unwrap()))
        });
        sealed[0] ^= 1;
        let mut y = receiver();
        report.clean(&format!("refuse {size}"), &needles, || {
            assert!(y.open(&sealed).is_err())
        });
    }
}

fn handshakes(report: &mut Report, name: &str, v2: Option<usize>) {
    println!("{name}: handshakes");
    let seed = needles::bytes("identity");
    let hub = HubIdentity::from_secret_bytes(&seed);
    let (device_secret, hub_secret) = (needles::bytes("device"), needles::bytes("hub"));
    let device = || match v2 {
        Some(fragment) => Initiator::from_secret_v2(hub.hub_key(), device_secret, fragment),
        None => Initiator::from_secret(hub.hub_key(), device_secret),
    };
    let fragment = v2.unwrap_or(MAX_FRAGMENT);
    let respond = |hello: &[u8]| pill_link_crypto::respond_limited_with_secret(&hub, hello, hub_secret, fragment);

    let hello = device().hello();
    let (session, reply) = respond(&hello).unwrap();
    let shared = Handshake {
        hub_key: *hub.hub_key().as_bytes(),
        hello: &hello,
        reply: &reply,
        device_secret,
    }
    .needles(session.session_id());

    // The test-only entry points take the secret by value, so their caller
    // always holds a copy: the secrets themselves are looked for below, where
    // the crate makes them.
    let of_device = shared.clone().digits("device secret's digits", &device_secret);
    let of_hub = shared.digits("hub secret's digits", &hub_secret).identity(&seed);

    let mut made = Some(device());
    let of_finish = of_device.clone().secret("device secret", &device_secret);
    let mut finished = None;
    report.clean("device: finish", &of_finish, || {
        finished = Some(made.take().unwrap().finish(&reply).unwrap())
    });
    let mut forged = reply.clone();
    *forged.last_mut().unwrap() ^= 1;
    let mut made = Some(device());
    report.clean("device: refuse a forged reply", &of_finish, || {
        assert!(made.take().unwrap().finish(&forged).is_err());
    });
    report.clean("device: make", &of_device, || drop(black_box(device())));
    let mut answered = None;
    report.clean("hub: respond", &of_hub, || answered = Some(respond(&hello).unwrap()));

    let mut opener = finished.unwrap().split().1;
    report.clean("hub: respond, seal, drop", &of_hub, || {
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
            Some(fragment) => Initiator::new_v2(hub.hub_key(), fragment),
            None => Initiator::new(hub.hub_key()),
        });
    });
    let hello = made.as_ref().unwrap().hello();
    report.say(
        "device: make, random secret",
        shot.touched(),
        secret_for(&shot, hello[5..37].try_into().unwrap()),
    );

    let mut reply = Vec::new();
    let shot = scan(|| reply = pill_link_crypto::respond_limited(&hub, &hello, fragment).unwrap().1);
    report.say(
        "hub: respond, random secret",
        shot.touched(),
        secret_for(&shot, reply[5..37].try_into().unwrap()),
    );

    let shot = scan(|| drop(black_box(made.take().unwrap().finish(&reply).unwrap())));
    report.say(
        "device: finish, random secret",
        shot.touched(),
        secret_for(&shot, hello[5..37].try_into().unwrap()),
    );
}

fn main() {
    println!("arch {}, opt-level {}", std::env::consts::ARCH, env!("OPT_LEVEL"));
    #[cfg(target_arch = "x86_64")]
    println!(
        "aes {}, vaes {}, avx512f {}",
        is_x86_feature_detected!("aes"),
        is_x86_feature_detected!("vaes"),
        is_x86_feature_detected!("avx512f"),
    );
    let hardware = aes_gcm::aes::hardware_accelerated();
    println!("AES in {}", if hardware { "hardware" } else { "software" });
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
            handshakes(&mut report, "version 1", None);
            handshakes(&mut report, "version 2", Some(MAX_FRAGMENT_V2));
            report
        })
        .unwrap()
        .join()
        .unwrap();
    println!("{} cases left something", report.left);
    std::process::exit(match (report.broken, report.left) {
        (0, 0) => 0,
        (0, _) => 1,
        _ => 2,
    });
}
