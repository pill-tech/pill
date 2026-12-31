//! What to look for: a secret and the forms the code keeps it in, cut into
//! 8-byte pieces, so half a key left in a spilled register is found too.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::{MaybeUninit, size_of};

use aes_gcm::aes::Aes256;
use aes_gcm::aes::cipher::BlockCipherEncrypt;
use aes_gcm::{Aes256Gcm, Key, KeyInit};
use hkdf::Hkdf;
use sha2::{Digest, Sha256, Sha512};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::stack::Shot;

/// 32 bytes that look random and are the same on every run.
pub fn bytes(label: &str) -> [u8; 32] {
    Sha256::digest(label).into()
}

/// Whether bytes vary enough not to turn up by chance.
fn varied(bytes: &[u8], least: usize) -> bool {
    bytes.iter().collect::<HashSet<_>>().len() >= least
}

#[derive(Default, Clone)]
pub struct Needles(HashMap<[u8; 8], &'static str>);

impl Needles {
    fn add(mut self, name: &'static str, bytes: &[u8]) -> Self {
        let pieces = bytes.as_chunks::<8>().0.iter().copied();
        // Not zeros or the like, which would turn up anywhere.
        self.0
            .extend(pieces.filter(|piece| varied(piece, 4)).map(|piece| (piece, name)));
        self
    }

    /// `bytes` as they are, and as SHA-256 holds them: big-endian words, in
    /// order or (its SHA-NI code) in swapped pairs.
    pub fn secret(self, name: &'static str, bytes: &[u8]) -> Self {
        let words: Vec<u8> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|w| [w[3], w[2], w[1], w[0]])
            .collect();
        let pairs: Vec<u8> = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .flat_map(|p| p.iter().rev().copied().collect::<Vec<_>>())
            .collect();
        let swapped: Vec<u8> = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .flat_map(|p| [&p[4..], &p[..4]].concat())
            .collect();
        self.add(name, bytes)
            .add(name, &words)
            .add(name, &pairs)
            .add(name, &swapped)
    }

    /// AES-256-GCM's round keys and GHASH key, as the backend this machine
    /// picks keeps them: whatever a cipher's memory holds that depends on its
    /// key alone. In software, also the round keys as sealing and opening
    /// spread them out on the stack.
    pub fn aes(self, key: &[u8; 32]) -> Self {
        fn memory<C: KeyInit>(key: &Key<C>, fill: u8) -> Vec<[u8; 8]> {
            let mut cipher = Box::new(MaybeUninit::<C>::uninit());
            let at = cipher.as_mut_ptr();
            // SAFETY: within the box. Its padding is read too, hence volatile.
            unsafe {
                at.cast::<u8>().write_bytes(fill, size_of::<C>());
                at.write(C::new(key));
                let words = at.cast::<[u8; 8]>();
                let kept = (0..size_of::<C>() / 8).map(|i| words.add(i).read_volatile()).collect();
                at.drop_in_place();
                kept
            }
        }
        fn kept<C: KeyInit>(key: &Key<C>, other: &Key<C>) -> Vec<u8> {
            let other: HashSet<_> = memory::<C>(other, 0).into_iter().collect();
            let pairs = memory::<C>(key, 0).into_iter().zip(memory::<C>(key, 0xFF));
            // Not an address either, which the cipher's padding may hold.
            pairs
                .filter(|(a, b)| a == b && !other.contains(a) && u64::from_ne_bytes(*a) >> 48 != 0)
                .flat_map(|(a, _)| a)
                .collect()
        }
        let other = bytes("another key");
        let mut hash_key = aes_gcm::aes::Block::default();
        Aes256::new(key.into()).encrypt_block(&mut hash_key);
        let backwards: Vec<u8> = hash_key.iter().rev().copied().collect();
        let mut needles = self
            .add("AES/GHASH", &kept::<Aes256Gcm>(key.into(), (&other).into()))
            .add("AES/GHASH", &hash_key)
            .add("AES/GHASH", &backwards);
        if !aes_gcm::aes::hardware_accelerated() {
            let round_keys = kept::<Aes256>(key.into(), (&other).into());
            let wide = round_keys.as_chunks::<2>().0.iter().map(|word| spread(*word));
            // Their bytes are 00, 0F, F0 or FF alone, so few differ.
            needles.0.extend(
                wide.filter(|piece| varied(piece, 3))
                    .map(|piece| (piece, "AES, spread out")),
            );
        }
        needles
    }

    /// An X25519 secret as making its public key holds it: clamped, and as 64
    /// signed base-16 digits (curve25519-dalek's `as_radix_16`). Of the
    /// clamped form only what clamping changed, so that a copy of the secret
    /// itself, which a caller may hold, is not taken for it.
    pub fn scalar(self, name: &'static str, secret: &[u8; 32]) -> Self {
        let scalar = clamped(secret);
        let pieces = scalar.as_chunks::<8>().0.iter().zip(secret.as_chunks::<8>().0);
        let changed: Vec<u8> = pieces.filter(|(a, b)| a != b).flat_map(|(a, _)| *a).collect();
        let mut digits: Vec<i8> = scalar.iter().flat_map(|b| [(b & 15) as i8, (b >> 4) as i8]).collect();
        for i in 0..63 {
            let carry = (digits[i] + 8) >> 4;
            digits[i] -= carry << 4;
            digits[i + 1] += carry;
        }
        let digits: Vec<u8> = digits.into_iter().map(|d| d as u8).collect();
        self.add(name, &changed).add(name, &digits)
    }

    /// A key HMAC-SHA256 is keyed with, as it is and as HMAC keeps it: padded
    /// (the key XOR `0x36` or `0x5C`), and SHA-256's state once it has taken
    /// that in.
    pub fn hmac(self, name: &'static str, key: &[u8; 32]) -> Self {
        [0x36, 0x5C].into_iter().fold(self.secret(name, key), |needles, pad| {
            let block = padded(key, pad);
            needles
                .secret("HMAC padded key", &block)
                .secret(name, &state_after(block))
        })
    }

    /// The hub's long-term key: its seed, and what signing expands it to.
    pub fn identity(self, seed: &[u8; 32]) -> Self {
        let expanded = Sha512::digest(seed);
        let scalar = clamped(expanded[..32].try_into().unwrap());
        // SHA-512 holds its input and output as big-endian 64-bit words.
        let words = |bytes: &[u8]| {
            bytes
                .as_chunks::<8>()
                .0
                .iter()
                .flat_map(|w| w.iter().rev().copied().collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let name = "identity";
        self.add(name, seed)
            .add(name, &words(seed))
            .add(name, &expanded)
            .add(name, &words(&expanded))
            .add(name, &scalar)
    }

    /// What of this is in `shot`: how many pieces of each secret, and how far
    /// down the first and the last are.
    pub fn find(&self, shot: &Shot) -> Option<String> {
        let mut found: BTreeMap<&str, HashSet<[u8; 8]>> = BTreeMap::new();
        let (mut nearest, mut deepest) = (usize::MAX, 0);
        for (at, piece) in shot.0.windows(8).enumerate() {
            let piece: [u8; 8] = piece.try_into().unwrap();
            if let Some(name) = self.0.get(&piece) {
                found.entry(name).or_default().insert(piece);
                let depth = shot.0.len() - at;
                (nearest, deepest) = (nearest.min(depth), deepest.max(depth));
            }
        }
        let parts: Vec<_> = found
            .iter()
            .map(|(name, pieces)| format!("{name}: {} B", 8 * pieces.len()))
            .collect();
        (!parts.is_empty()).then(|| format!("{}, {nearest} to {deepest} B down", parts.join(", ")))
    }
}

/// A word of a software round key with each of its bits four times over, for
/// four blocks at once (`quad_bits_16_to_64` in `aes`'s `word.rs`).
fn spread(word: [u8; 2]) -> [u8; 8] {
    let word = u16::from_ne_bytes(word);
    let bits = (0..16).filter(|bit| word >> bit & 1 == 1);
    bits.fold(0u64, |wide, bit| wide | 0xF << (4 * bit)).to_ne_bytes()
}

fn clamped(secret: &[u8; 32]) -> [u8; 32] {
    let mut scalar = *secret;
    scalar[0] &= 248;
    scalar[31] = (scalar[31] & 127) | 64;
    scalar
}

/// Looks for the whole X25519 secret behind `public`, when only the crate
/// knew it, by trying every 32 bytes there are.
pub fn secret_for(shot: &Shot, public: &[u8; 32]) -> Option<String> {
    let at = shot.0.windows(32).position(|window| {
        let window: [u8; 32] = window.try_into().unwrap();
        varied(&window, 12) && PublicKey::from(&StaticSecret::from(window)).as_bytes() == public
    })?;
    Some(format!("the secret, {} B down", shot.0.len() - at))
}

/// One handshake with known secrets.
pub struct Handshake<'a> {
    pub hub_key: [u8; 32],
    pub hello: &'a [u8],
    pub reply: &'a [u8],
    pub device_secret: [u8; 32],
    /// The hub's key early data was sealed to (version 3's).
    pub early: [u8; 32],
}

impl Handshake<'_> {
    /// Everything secret the handshake derives (the crate docs' `dh`, `c2h`
    /// and `h2c`, HKDF's state between them, and version 3's `es` and the key
    /// of its early data). `sid` checks the sums.
    pub fn needles(&self, sid: [u8; 16]) -> Needles {
        let v3 = self.hello.starts_with(pill_link_crypto::MAGIC_V3);
        let v2 = v3 || self.hello.starts_with(pill_link_crypto::MAGIC_V2);
        let hub_public: [u8; 32] = self.reply[5..37].try_into().unwrap();
        let version = if v3 {
            "v3"
        } else if v2 {
            "v2"
        } else {
            "v1"
        };
        let hashed = Sha256::digest(self.hello);
        let th = Sha256::new()
            .chain_update(format!("pill-link/{version}/e2e-transcript"))
            .chain_update(self.hub_key)
            .chain_update(if v3 {
                hashed.as_slice()
            } else if v2 {
                self.hello
            } else {
                &self.hello[5..37]
            })
            .chain_update(hub_public)
            .chain_update(if v3 {
                &self.reply[37..42]
            } else if v2 {
                &self.reply[37..41]
            } else {
                &[]
            })
            .finalize();
        let device = StaticSecret::from(self.device_secret);
        let dh = device.diffie_hellman(&PublicKey::from(hub_public));
        let mut needles = Needles::default().secret("dh", dh.as_bytes());
        let mut ikm = dh.as_bytes().to_vec();
        if v3 {
            let es = device.diffie_hellman(&PublicKey::from(self.early));
            ikm.extend_from_slice(es.as_bytes());
            let head = &self.hello[..pill_link_crypto::HELLO_V3_LEN];
            let salt = Sha256::new()
                .chain_update("pill-link/v3/e2e-early")
                .chain_update(self.hub_key)
                .chain_update(self.early)
                .chain_update(head)
                .finalize();
            let (prk, hk) = Hkdf::<Sha256>::extract(Some(&salt), es.as_bytes());
            let mut key = [0; 32];
            hk.expand(b"pill-link/v3 early", &mut key).unwrap();
            needles = needles
                .secret("es", es.as_bytes())
                .hmac("early HKDF state", &prk.into())
                .secret("early seal key", &key)
                .aes(&key);
        }
        let (prk, hk) = Hkdf::<Sha256>::extract(Some(&th), &ikm);
        let expand = |label: &str, out: &mut [u8]| {
            hk.expand(format!("pill-link/{version} {label}").as_bytes(), out)
                .unwrap();
        };
        let (mut c2h, mut h2c, mut got) = ([0; 32], [0; 32], [0; 16]);
        expand("c2h", &mut c2h);
        expand("h2c", &mut h2c);
        expand("sid", &mut got);
        assert_eq!(got, sid, "this no longer derives what the crate does");

        needles = needles.hmac("HKDF state", &prk.into());
        for key in [c2h, h2c] {
            needles = needles.secret("key", &key);
            if v2 {
                needles = needles.aes(&key);
            }
        }
        needles
    }
}

/// The first block HMAC-SHA256 hashes, inside (`0x36`) or outside (`0x5C`).
fn padded(key: &[u8; 32], pad: u8) -> [u8; 64] {
    let mut block = [pad; 64];
    block.iter_mut().zip(key).for_each(|(b, k)| *b ^= k);
    block
}

/// SHA-256's state after its first block, as big-endian words. After HMAC's
/// padded key it is as good as the key.
fn state_after(block: [u8; 64]) -> Vec<u8> {
    let mut state = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    sha2::compress256(&mut state, &[block.into()]);
    state.iter().flat_map(|word| word.to_be_bytes()).collect()
}
