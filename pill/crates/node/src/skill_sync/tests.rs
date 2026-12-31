use super::*;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use pill_proto::{skill_bundle_hash, SkillId};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-skill-sync-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A stand-in hub's blobs: by hash, and how many pieces were asked.
#[derive(Default)]
struct Blobs {
    bytes: Mutex<HashMap<String, Vec<u8>>>,
    asked: AtomicUsize,
    /// Answers the next read as busy.
    busy_next: std::sync::atomic::AtomicBool,
}

impl Blobs {
    fn keep(&self, bytes: &[u8]) -> String {
        let sha = sha256_hex(bytes);
        self.bytes.lock().unwrap().insert(sha.clone(), bytes.to_vec());
        sha
    }

    /// As the hub answers a read: at most a piece, from the offset.
    fn answer(&self, req: ReadSkillBlob) -> Result<SkillBlobPiece, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.busy_next.swap(false, Ordering::SeqCst) {
            return Ok(SkillBlobPiece { id: req.id, busy: true, error: Some("busy".into()), ..SkillBlobPiece::default() });
        }
        let Some(bytes) = self.bytes.lock().unwrap().get(&req.sha256).cloned() else {
            return Ok(SkillBlobPiece { id: req.id, sha256: req.sha256, offset: req.offset, error: Some("no skill given to a turn on this machine holds that file".into()), ..SkillBlobPiece::default() });
        };
        let start = (req.offset as usize).min(bytes.len());
        let end = (start + req.length.clamp(1, SKILL_BLOB_PIECE_MOST) as usize).min(bytes.len());
        Ok(SkillBlobPiece { id: req.id, sha256: req.sha256, offset: start as u64, size: bytes.len() as u64, length: (end - start) as u64, base64: pill_proto::sandbox_tunnel::b64_encode(&bytes[start..end]), error: None, busy: false })
    }
}

fn entry(path: &str, bytes: &[u8], executable: bool) -> SkillFileEntry {
    SkillFileEntry { path: path.into(), sha256: sha256_hex(bytes), size: bytes.len() as u64, executable }
}

fn skill(slug: &str, files: Vec<SkillFileEntry>) -> ResolvedSkill {
    ResolvedSkill { id: SkillId::parse("skl_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap(), slug: slug.into(), bundle_hash: skill_bundle_hash(&files), files }
}

/// A bundle of a `SKILL.md`, a script that runs, and a file over a piece.
fn bundle(blobs: &Blobs) -> (ResolvedSkill, Vec<u8>) {
    let md = b"---\nname: notes\ndescription: Notes.\n---\n# Notes\n".to_vec();
    let script = b"#!/bin/sh\necho tidy\n".to_vec();
    let big: Vec<u8> = (0..(SKILL_BLOB_PIECE_MOST as usize + 777)).map(|n| (n % 241) as u8).collect();
    for bytes in [&md, &script, &big] {
        blobs.keep(bytes);
    }
    let files = vec![entry(SKILL_MD, &md, false), entry("scripts/tidy.sh", &script, true), entry("references/data.bin", &big, false)];
    (skill("notes", files), big)
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[tokio::test]
async fn a_bundle_is_fetched_once_checked_and_kept_read_only_with_its_runnable_bits() {
    let dir = scratch("fetch");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let (notes, big) = bundle(&blobs);
    let at = cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(at, dir.join(SKILL_CACHE).join(skill_cache_name(&notes.bundle_hash).unwrap()));
    assert!(!at.to_string_lossy().contains("sha256:"), "no `:` in the cache's names");
    assert_eq!(std::fs::read(at.join("references/data.bin")).unwrap(), big);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "the big file in two pieces, the others in one each");
    assert_eq!(mode(&at.join("scripts/tidy.sh")), 0o555, "runnable, read only");
    assert_eq!(mode(&at.join(SKILL_MD)), 0o444, "read only");
    assert_eq!(std::fs::read_to_string(at.join(CACHE_MARK)).unwrap().trim(), notes.bundle_hash);
    // Kept: never fetched again.
    cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "a cache hit asks the hub nothing");
    // No stage left beside it; each file kept by its hash, the node's alone.
    let names: Vec<String> = std::fs::read_dir(dir.join(SKILL_CACHE)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|name| name != BLOBS).collect();
    assert_eq!(names.len(), 1, "{names:?}");
    let kept = dir.join(SKILL_CACHE).join(BLOBS);
    assert_eq!(mode(&kept), 0o700);
    for file in &notes.files {
        // One that does not run is the bundle's own file, linked.
        assert_eq!(mode(&kept.join(&file.sha256)), if file.executable { 0o600 } else { 0o444 }, "{}", file.path);
    }
    // A file in it swapped for a link, or taken away: not whole, made
    // whole again from the files the node keeps, nothing asked of the hub.
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_file(at.join(SKILL_MD)).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", at.join(SKILL_MD)).unwrap();
    let (again, fetched) = cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();
    assert!(std::fs::symlink_metadata(again.join(SKILL_MD)).unwrap().file_type().is_file(), "made whole again");
    assert!(!fetched, "from what the node keeps");
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4);
    // A kept file changed under the node (its size the same): the bundle
    // is never put together from it; that file alone is fetched again, at once.
    std::fs::set_permissions(&again, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::remove_dir_all(&again).unwrap();
    let script = notes.files.iter().find(|file| file.executable).unwrap();
    std::fs::write(kept.join(&script.sha256), vec![b'x'; script.size as usize]).unwrap();
    let again = cache.ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 5, "that file alone fetched again");
    assert_eq!(sha256_hex(&std::fs::read(again.join("scripts/tidy.sh")).unwrap()), script.sha256);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn turns_fetching_the_same_bundle_at_once_fetch_it_once() {
    let dir = scratch("dedupe");
    let cache = Arc::new(Cache::new(dir.join(SKILL_CACHE)));
    let blobs = Arc::new(Blobs::default());
    let (notes, _) = bundle(&blobs);
    let one = |cache: Arc<Cache>, blobs: Arc<Blobs>, notes: ResolvedSkill| async move {
        cache
            .ensure(&notes, |req| {
                let blobs = blobs.clone();
                async move {
                    tokio::task::yield_now().await;
                    blobs.answer(req)
                }
            })
            .await
    };
    let runs: Vec<_> = (0..6).map(|_| tokio::spawn(one(cache.clone(), blobs.clone(), notes.clone()))).collect();
    let mut dirs = BTreeSet::new();
    for run in runs {
        dirs.insert(run.await.unwrap().unwrap());
    }
    assert_eq!(dirs.len(), 1);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "fetched once for all six");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bytes_or_bundles_that_are_not_what_they_say_are_refused_and_leave_nothing() {
    let dir = scratch("refused");
    let root = dir.join(SKILL_CACHE);
    let cache = Cache::new(root.clone());
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let empty = |root: &Path| std::fs::read_dir(root).map(|dir| dir.count()).unwrap_or(0) == 0;

    // A bundle hash its files do not make: refused before anything is asked.
    let mut forged = notes.clone();
    forged.bundle_hash = format!("sha256:{}", "0".repeat(64));
    assert!(cache.ensure(&forged, |req| std::future::ready(blobs.answer(req))).await.unwrap_err().contains("bundle hash"));
    // Paths out of the folder, into `.git`, twins, a mark of the node's: refused before anything is asked.
    for path in ["../escape.sh", "/etc/passwd", ".git/hooks/post-checkout", "a/../../b", "x\\y", "Scripts/TIDY.sh", ".pill-hub-skill", "refs/.pill-skill"] {
        let mut files = notes.files.clone();
        files.push(entry(path, b"x", false));
        let bad = skill("notes", files);
        assert!(cache.ensure(&bad, |req| std::future::ready(blobs.answer(req))).await.is_err(), "{path}");
    }
    let slug = skill("../notes", notes.files.clone());
    assert!(cache.ensure(&slug, |req| std::future::ready(blobs.answer(req))).await.is_err());
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 0, "nothing asked of the hub for any of these");
    assert!(empty(&root));

    // The hub sends other bytes than the hash names: refused, nothing kept.
    let liar = Blobs::default();
    let md = b"# Real\n".to_vec();
    // As long as the real bytes, so every piece is what was asked.
    liar.bytes.lock().unwrap().insert(sha256_hex(&md), b"# Fake\n".to_vec());
    let honest = skill("real", vec![entry(SKILL_MD, &md, false)]);
    assert!(cache.ensure(&honest, |req| std::future::ready(liar.answer(req))).await.unwrap_err().contains("other bytes"));
    assert!(empty(&root), "no stage, no bundle");

    // The hub refuses: the error is said, nothing kept.
    let unknown = skill("gone", vec![entry(SKILL_MD, b"# never kept\n", false)]);
    assert!(cache.ensure(&unknown, |req| std::future::ready(blobs.answer(req))).await.unwrap_err().contains("no skill given"));
    assert!(empty(&root));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_busy_hub_is_asked_again() {
    let dir = scratch("busy");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    blobs.busy_next.store(true, Ordering::SeqCst);
    let md = b"# Busy\n".to_vec();
    blobs.keep(&md);
    let busy = skill("busy", vec![entry(SKILL_MD, &md, false)]);
    let at = cache.ensure(&busy, |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(std::fs::read(at.join(SKILL_MD)).unwrap(), md);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 2, "busy once, then answered");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_piece_must_be_what_was_asked() {
    let sha = "ab".repeat(32);
    let req = ReadSkillBlob { id: "r".into(), sha256: sha.clone(), offset: 4, length: 4 };
    let good = SkillBlobPiece { id: "r".into(), sha256: sha.clone(), offset: 4, size: 8, length: 4, base64: pill_proto::sandbox_tunnel::b64_encode(b"abcd"), error: None, busy: false };
    assert_eq!(checked_piece(&req, &good, 8).unwrap(), b"abcd");
    let bad = |change: &dyn Fn(&mut SkillBlobPiece)| {
        let mut piece = good.clone();
        change(&mut piece);
        checked_piece(&req, &piece, 8).unwrap_err()
    };
    assert!(bad(&|p| p.sha256 = "cd".repeat(32)).contains("another file"));
    assert!(bad(&|p| p.offset = 0).contains("another file"));
    assert!(bad(&|p| p.size = 9).contains("another file"));
    assert!(bad(&|p| p.length = 5).contains("length"));
    assert!(bad(&|p| p.length = 0).contains("length"), "nothing while there is more");
    assert!(bad(&|p| p.base64 = pill_proto::sandbox_tunnel::b64_encode(&[0; 64])).contains("more than"));
    assert!(bad(&|p| p.base64 = pill_proto::sandbox_tunnel::b64_encode(b"abc")).contains("another length"));
    assert!(bad(&|p| p.error = Some("refused".into())).contains("refused"));
}

/// A large skill (hundreds of files): up to [`BLOB_FETCH_AT_ONCE`] of its
/// files fetched at once, never more; a fetch cut off part way (a turn's
/// time up) keeps every file that came whole, and the next fetch asks only
/// for the rest; a file two skills share is fetched once.
#[tokio::test]
async fn a_large_skill_is_fetched_a_few_files_at_once_and_goes_on_from_where_it_was_cut_off() {
    let dir = scratch("large");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Arc::new(Blobs::default());
    let md = b"---\nname: big\ndescription: Big.\n---\n# Big\n".to_vec();
    blobs.keep(&md);
    let mut files = vec![entry(SKILL_MD, &md, false)];
    for n in 0..460 {
        let bytes = format!("reference {n}\n").into_bytes();
        blobs.keep(&bytes);
        files.push(entry(&format!("refs/r{n:03}.md"), &bytes, false));
    }
    let big = skill("big", files);
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    // A hub that answers slowly, `answers` pieces at most, then never
    // again (a line gone quiet).
    let slow = |blobs: Arc<Blobs>, now: Arc<AtomicUsize>, most: Arc<AtomicUsize>, answers: usize| {
        let served = Arc::new(AtomicUsize::new(0));
        move |req: ReadSkillBlob| {
            let (blobs, now, most, served) = (blobs.clone(), now.clone(), most.clone(), served.clone());
            async move {
                if served.fetch_add(1, Ordering::SeqCst) >= answers {
                    std::future::pending::<()>().await;
                }
                let at = now.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(at, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(3)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                blobs.answer(req)
            }
        }
    };
    let kept = |dir: &Path| std::fs::read_dir(dir.join(SKILL_CACHE).join(BLOBS)).map(|entries| entries.flatten().filter(|entry| pill_proto::sha256_hex_ok(&entry.file_name().to_string_lossy())).count()).unwrap_or(0);
    // Cut off part way, as a turn's time runs out: once the hub's 100
    // answers are all kept (the line has gone quiet), not after a fixed
    // time, which a busy machine may not have reached them in.
    let quiet = async {
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while kept(&dir) < 100 {
            assert!(std::time::Instant::now() < until, "the hub's answers were never all kept: {}", kept(&dir));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        _ = cache.ensure(&big, slow(blobs.clone(), now.clone(), most.clone(), 100)) => panic!("whole, though the hub went quiet before it was"),
        () = quiet => {}
    }
    let before = kept(&dir);
    assert_eq!(before, 100, "every file that came whole is kept");
    let asked_before = blobs.asked.load(Ordering::SeqCst);
    assert_eq!(asked_before, 100);
    // Again: only the rest is asked for.
    let (at, fetched) = cache.ensure_fetched(&big, slow(blobs.clone(), now.clone(), most.clone(), usize::MAX), never, up).await.unwrap();
    assert!(fetched);
    assert_eq!(blobs.asked.load(Ordering::SeqCst) - asked_before, big.files.len() - before, "never a file kept already");
    assert_eq!(std::fs::read_to_string(at.join("refs/r459.md")).unwrap(), "reference 459\n");
    assert_eq!(cached_bundle_files(&at), big.files.len());
    let most = most.load(Ordering::SeqCst);
    assert!(most > 1 && most <= BLOB_FETCH_AT_ONCE, "files fetched at once: {most}");
    // Another skill sharing all but one file: that one alone is fetched.
    let extra = b"# Extra\n".to_vec();
    blobs.keep(&extra);
    let mut shared = big.files.clone();
    shared.push(entry("extra.md", &extra, false));
    let asked = blobs.asked.load(Ordering::SeqCst);
    cache.ensure(&skill("bigger", shared), |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst) - asked, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Turns fetching large skills at once ask the hub for no more than
/// [`PIECES_AT_ONCE`] pieces at once, all of them together.
#[tokio::test]
async fn turns_fetching_at_once_ask_the_hub_a_few_pieces_at_once_in_all() {
    let dir = scratch("pieces");
    let cache = Arc::new(Cache::new(dir.join(SKILL_CACHE)));
    let blobs = Arc::new(Blobs::default());
    let skills: Vec<ResolvedSkill> = (0..3)
        .map(|k| {
            let md = format!("# Skill {k}\n").into_bytes();
            blobs.keep(&md);
            let mut files = vec![entry(SKILL_MD, &md, false)];
            for n in 0..40 {
                let bytes = format!("skill {k} file {n}\n").into_bytes();
                blobs.keep(&bytes);
                files.push(entry(&format!("refs/f{n}.md"), &bytes, false));
            }
            let mut skill = skill(&format!("s{k}"), files);
            skill.id = SkillId::parse(&format!("skl_01ARZ3NDEKTSV4RRFFQ69G5F1{k}")).unwrap();
            skill
        })
        .collect();
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let runs: Vec<_> = skills
        .into_iter()
        .map(|skill| {
            let (cache, blobs, now, most) = (cache.clone(), blobs.clone(), now.clone(), most.clone());
            tokio::spawn(async move {
                cache
                    .ensure(&skill, move |req| {
                        let (blobs, now, most) = (blobs.clone(), now.clone(), most.clone());
                        async move {
                            let at = now.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(at, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(2)).await;
                            now.fetch_sub(1, Ordering::SeqCst);
                            blobs.answer(req)
                        }
                    })
                    .await
            })
        })
        .collect();
    for run in runs {
        run.await.unwrap().unwrap();
    }
    let most = most.load(Ordering::SeqCst);
    assert!(most > BLOB_FETCH_AT_ONCE && most <= PIECES_AT_ONCE, "pieces asked at once, every turn together: {most}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line to the hub that stands, and brings bytes all the while.
fn up() -> Option<Instant> {
    Some(Instant::now())
}

/// A hub that is never to be asked for a bundle whole.
fn never(req: ReadSkillBundle) -> std::future::Ready<Result<SkillBundlePiece, String>> {
    panic!("asked for a bundle whole: {req:?}")
}

/// A file as an archive says it: its path, bytes, mode and kind.
type Said = (String, Vec<u8>, u32, tar::EntryType);

/// What the archive of `skill` says, its files' bytes from `blobs`.
fn said(skill: &ResolvedSkill, blobs: &Blobs) -> Vec<Said> {
    let bytes = blobs.bytes.lock().unwrap();
    let mut files: Vec<Said> = skill.files.iter().map(|file| (file.path.clone(), bytes[&file.sha256].clone(), if file.executable { 0o555 } else { 0o444 }, tar::EntryType::Regular)).collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// An archive of `files`, whatever they say: the name written as it is, so
/// one out of the folder too.
fn archive(files: &[Said]) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for (path, bytes, mode, kind) in files {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(*kind);
        header.set_size(bytes.len() as u64);
        header.set_mode(*mode);
        if kind.is_symlink() {
            header.set_link_name("/etc/passwd").unwrap();
        }
        if path.len() < 100 {
            header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
            header.set_cksum();
            tar.append(&header, bytes.as_slice()).unwrap();
        } else {
            tar.append_data(&mut header, path, bytes.as_slice()).unwrap();
        }
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// A stand-in hub's archive, as the hub answers a read of it, and how many
/// pieces of it were asked.
struct Packed {
    bytes: Vec<u8>,
    asked: AtomicUsize,
}

impl Packed {
    fn new(bytes: Vec<u8>) -> Packed {
        Packed { bytes, asked: AtomicUsize::new(0) }
    }

    fn answer(&self, req: ReadSkillBundle) -> Result<SkillBundlePiece, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let start = (req.offset as usize).min(self.bytes.len());
        let end = (start + req.length.clamp(1, SKILL_BLOB_PIECE_MOST) as usize).min(self.bytes.len());
        Ok(SkillBundlePiece { id: req.id, bundle_hash: req.bundle_hash, offset: start as u64, size: self.bytes.len() as u64, length: (end - start) as u64, base64: pill_proto::sandbox_tunnel::b64_encode(&self.bytes[start..end]), error: None, busy: false })
    }
}

/// Bytes that do not pack.
fn noise(len: usize, mut seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.extend_from_slice(&seed.to_le_bytes());
    }
    out.truncate(len);
    out
}

/// The archive pill-hub packs (`hub_skills::tests::GOLDEN`, held there to
/// what it packs today): these very bytes are unpacked here.
#[test]
fn an_archive_as_the_hub_packs_it_is_unpacked() {
    const GOLDEN: &str = "H4sIAAAAAAAE/+1VwW6DMAz1uV/B1POICYRcd5um5bYv2CAraF2okvb/Z1NtU1Wpt6RI5CmJHxGKrRcefnt9Mab87iEikNA0zVUG2j6PqoIzmVfmqq1rQEiAUzi++6JIkGmRKbbF87TvrdtAxhoVKEUpnszkdmZ0X5EEYFe35H+ONNnfFPA3oqyaP46IzLXWCCZSPRfHrtz/3n5ab11ng9hPbvd4h0X01h4it6CLK88P/wqkuH8k3Oz/qNjz9NY8iEtdVy0gJMDK/c/ey70/wXe20BSh8+PhGIQ/uTIMcYpkVyulrg7n/XlKSZ6fGS/MtWw1ZP9DdGwfxMfoRBg2thumYhjzzyC65ktKkGvJCmQF1qvAD6bN0U8AFAAA";
    let long = format!("references/{}/deep.md", "long-".repeat(24));
    let golden = skill("golden", vec![entry("scripts/run.sh", b"#!/bin/sh\necho hi\n", true), entry(SKILL_MD, b"# Golden\n", false), entry(&long, b"deep\n", false)]);
    let files = unpack(&golden, &pill_proto::sandbox_tunnel::b64_decode(GOLDEN).unwrap()).unwrap();
    let bytes: Vec<&[u8]> = files.iter().map(|(_, bytes)| bytes.as_slice()).collect();
    assert_eq!(bytes, [b"# Golden\n".as_slice(), b"deep\n", b"#!/bin/sh\necho hi\n"]);
}

/// A bundle lacking several files comes whole, in as few pieces as hold it,
/// and no file of it by itself; it lands as one fetched file by file does,
/// each file that does not run sharing its blob's place on the disk. One
/// lacking a single file has it fetched by itself, and a hub that did not
/// say it packs is never asked to.
#[cfg(unix)]
#[tokio::test]
async fn a_bundle_comes_whole_from_a_hub_that_packs_it() {
    use std::os::unix::fs::MetadataExt;
    let dir = scratch("packed");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let (md, tool, big) = (b"# Whole\n".to_vec(), b"#!/bin/sh\necho\n".to_vec(), noise(SKILL_BLOB_PIECE_MOST as usize + 777, 3));
    for bytes in [&md, &tool, &big] {
        blobs.keep(bytes);
    }
    let long = format!("refs/{}/deep.md", "long-".repeat(30));
    // The same bytes under two names, running under one of them alone.
    let whole = skill("whole", vec![entry(SKILL_MD, &md, false), entry("run.sh", &tool, true), entry("run.txt", &tool, false), entry(&long, &md, false), entry("data.bin", &big, false)]);
    let packed = Packed::new(archive(&said(&whole, &blobs)));
    cache.hub_packs(true);
    let (at, fetched) = cache.ensure_fetched(&whole, |req| std::future::ready(blobs.answer(req)), |req| std::future::ready(packed.answer(req)), up).await.unwrap();
    assert!(fetched);
    assert_eq!((blobs.asked.load(Ordering::SeqCst), packed.asked.load(Ordering::SeqCst)), (0, packed.bytes.len().div_ceil(PACKED_PIECE as usize)), "one archive a piece at a time, no file");
    assert!(packed.asked.load(Ordering::SeqCst) > 1);
    for file in &whole.files {
        assert_eq!(sha256_hex(&std::fs::read(at.join(&file.path)).unwrap()), file.sha256, "{}", file.path);
        assert_eq!(mode(&at.join(&file.path)), if file.executable { 0o555 } else { 0o444 }, "{}", file.path);
    }
    let inode = |at: &Path| std::fs::symlink_metadata(at).unwrap().ino();
    let blob = |bytes: &[u8]| dir.join(SKILL_CACHE).join(BLOBS).join(sha256_hex(bytes));
    assert_eq!(inode(&at.join("data.bin")), inode(&blob(&big)), "linked, not copied");
    assert_eq!(inode(&at.join(&long)), inode(&at.join(SKILL_MD)), "both the one blob");
    assert_eq!(inode(&at.join("run.txt")), inode(&blob(&tool)));
    assert_ne!(inode(&at.join("run.sh")), inode(&blob(&tool)), "one that runs is a file of its own");
    // Kept: nothing asked again.
    cache.ensure_fetched(&whole, |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();

    // The next version, one file new: that file by itself.
    let fresh = b"# Fresh\n".to_vec();
    blobs.keep(&fresh);
    let mut files = whole.files.clone();
    files.push(entry("fresh.md", &fresh, false));
    cache.ensure_fetched(&skill("whole", files.clone()), |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 1);
    // The one after, two small files new in a large skill: those alone too.
    for (path, bytes) in [("a.md", b"# A\n"), ("b.md", b"# B\n")] {
        blobs.keep(bytes);
        files.push(entry(path, bytes, false));
    }
    cache.ensure_fetched(&skill("whole", files), |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 3);

    // A hub from before: never asked for one whole.
    let older = Cache::new(dir.join("older"));
    older.ensure_fetched(&whole, |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 3 + 4, "its three distinct files, the big one in two pieces");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole archive is worth it for half the skill's bytes, or for many of
/// its files with little beside them; never for one file, nor for small ones
/// of a large skill, few or many.
#[test]
fn an_archive_is_asked_for_only_when_enough_of_it_is_lacking() {
    let sized = |sizes: &[u64]| -> Vec<SkillFileEntry> { sizes.iter().enumerate().map(|(n, size)| SkillFileEntry { path: format!("f{n}"), sha256: format!("{n:064}"), size: *size, executable: false }).collect() };
    let mut large = vec![10_000_000];
    large.extend([1_000; 9]);
    let large = sized(&large);
    assert!(packed_pays(&large, &large), "all of it");
    assert!(!packed_pays(&large[..1], &large), "one file, most of it as it is");
    assert!(packed_pays(&large[..2], &large), "most of its bytes");
    assert!(!packed_pays(&large[1..3], &large), "two small ones");
    assert!(!packed_pays(&large[1..=PACKED_MANY], &large), "many small ones, ten megabytes beside them");
    // Many, with as much beside them as they spare asking for, and more.
    let beside = |more: u64| sized(&[vec![1_000; PACKED_MANY], vec![PACKED_SPARED; PACKED_MANY - 1], vec![PACKED_SPARED + more]].concat());
    let (enough, over) = (beside(0), beside(1));
    assert!(packed_pays(&enough[..PACKED_MANY], &enough), "many");
    assert!(!packed_pays(&enough[..PACKED_MANY - 1], &enough), "one short of many");
    assert!(!packed_pays(&over[..PACKED_MANY], &over), "a byte too many beside them");
    let even = sized(&[10; 6]);
    assert!(!packed_pays(&even[..2], &even) && packed_pays(&even[..3], &even), "from half its bytes on");
    assert!(!packed_pays(&[], &even));
}

/// An archive that is not exactly the skill's files is refused whole:
/// nothing of it is kept, nothing is written outside the cache, and the
/// files are fetched one by one instead.
#[tokio::test]
async fn an_archive_that_is_not_the_skill_is_refused_whole() {
    let dir = scratch("packed-bad");
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let good = said(&notes, &blobs);
    // By path: `SKILL.md`, `references/data.bin`, `scripts/tidy.sh`.
    assert!(unpack(&notes, &archive(&good)).is_ok());
    let with = |change: &dyn Fn(&mut Vec<Said>)| {
        let mut files = good.clone();
        change(&mut files);
        archive(&files)
    };
    let extra = |path: &str| (path.to_owned(), b"x".to_vec(), 0o444, tar::EntryType::Regular);
    let whole = archive(&good);
    let mut broken: Vec<(&str, Vec<u8>)> = vec![
        ("a path out of the folder", with(&|files| files[0].0 = "../escape.md".into())),
        ("a path from the root", with(&|files| files[0].0 = "/tmp/escape.md".into())),
        ("a path into .git", with(&|files| files[0].0 = ".git/config".into())),
        ("a file more, out of the folder", with(&|files| files.push(extra("../escape.md")))),
        ("a file more", with(&|files| files.insert(0, extra("A.md")))),
        ("a file twice", with(&|files| files.insert(1, files[0].clone()))),
        ("a file less", with(&|files| drop(files.pop()))),
        ("in another order", with(&|files| files.reverse())),
        ("a link", with(&|files| files[0] = (SKILL_MD.into(), Vec::new(), 0o444, tar::EntryType::Symlink))),
        ("a hard link", with(&|files| files[0].3 = tar::EntryType::Link)),
        ("a folder", with(&|files| files[0].3 = tar::EntryType::Directory)),
        ("a script that does not run", with(&|files| files[2].2 = 0o444)),
        ("a file that runs", with(&|files| files[0].2 = 0o555)),
        ("other bytes, as long", with(&|files| files[0].1[0] ^= 1)),
        ("bytes more", with(&|files| files[0].1.push(b'x'))),
        ("bytes less", with(&|files| {
            let _ = files[0].1.pop();
        })),
        ("a last file far too big", with(&|files| files[2].1 = vec![0; 32 * 1024 * 1024])),
        ("no archive", b"not a gzip".to_vec()),
        ("an empty one", archive(&[])),
    ];
    for keep in [whole.len() / 3, whole.len() - 9, whole.len() - 1] {
        broken.push(("cut short", whole[..keep].to_vec()));
    }
    for (n, (what, bytes)) in broken.into_iter().enumerate() {
        assert!(unpack(&notes, &bytes).is_err(), "{what}");
        let root = dir.join(format!("{n}")).join(SKILL_CACHE);
        let cache = Cache::new(root.clone());
        cache.hub_packs(true);
        // With no file to be had by itself: nothing of the archive was kept.
        let none = Blobs::default();
        let packed = Packed::new(bytes);
        assert!(cache.ensure_fetched(&notes, |req| std::future::ready(none.answer(req)), |req| std::future::ready(packed.answer(req)), up).await.is_err(), "{what}");
        assert!(!root.exists() || std::fs::read_dir(root.join(BLOBS)).map(|kept| kept.count()).unwrap_or(0) == 0, "{what}: something of it is kept");
        // Asked again: file by file at once, the archive not tried again.
        cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap_or_else(|why| panic!("{what}: {why}"));
        assert!(!dir.join(format!("{n}")).join("escape.md").exists() && !root.join("escape.md").exists() && !Path::new("/tmp/escape.md").exists(), "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A hub that refuses the archive, does not answer, or answers with a piece
/// not asked: the files are fetched one by one in the same call. Busy, it
/// is asked again.
#[tokio::test]
async fn a_bundle_a_hub_will_not_send_whole_is_fetched_file_by_file() {
    let dir = scratch("packed-refused");
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let packed = Packed::new(archive(&said(&notes, &blobs)));
    let most = skill_archive_most(&notes.files);
    type Change = Box<dyn Fn(SkillBundlePiece) -> Result<SkillBundlePiece, String>>;
    let wrong: Vec<(&str, Change)> = vec![
        ("not given", Box::new(|p| Ok(SkillBundlePiece { error: Some("no skill given".into()), size: 0, length: 0, base64: String::new(), ..p }))),
        ("no answer", Box::new(|_| Err("the hub did not answer".into()))),
        ("another bundle", Box::new(|p| Ok(SkillBundlePiece { bundle_hash: "sha256:0".into(), ..p }))),
        ("another place", Box::new(|p| Ok(SkillBundlePiece { offset: 1, ..p }))),
        ("a size of nothing", Box::new(|p| Ok(SkillBundlePiece { size: 0, ..p }))),
        ("a size past any archive of it", Box::new(move |p| Ok(SkillBundlePiece { size: most + 1, ..p }))),
        ("a size with no end", Box::new(|p| Ok(SkillBundlePiece { size: u64::MAX, ..p }))),
        ("a shorter piece", Box::new(|p| Ok(SkillBundlePiece { length: p.length - 1, ..p }))),
        ("other bytes than it says", Box::new(|p| Ok(SkillBundlePiece { base64: "AAAA".into(), ..p }))),
        ("no base64", Box::new(|p| Ok(SkillBundlePiece { base64: "!".repeat(p.base64.len()), ..p }))),
    ];
    for (n, (what, change)) in wrong.iter().enumerate() {
        let cache = Cache::new(dir.join(n.to_string()));
        cache.hub_packs(true);
        let (packs, files) = (packed.asked.load(Ordering::SeqCst), blobs.asked.load(Ordering::SeqCst));
        let (at, _) = cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), |req| std::future::ready(packed.answer(req).and_then(change)), up).await.unwrap_or_else(|why| panic!("{what}: {why}"));
        assert_eq!(cached_bundle_files(&at), notes.files.len(), "{what}");
        assert_eq!(packed.asked.load(Ordering::SeqCst) - packs, 1, "{what}: never asked twice");
        assert_eq!(blobs.asked.load(Ordering::SeqCst) - files, 4, "{what}: each file by itself");
    }
    let busy = std::sync::atomic::AtomicBool::new(true);
    let cache = Cache::new(dir.join("busy"));
    cache.hub_packs(true);
    let files = blobs.asked.load(Ordering::SeqCst);
    let answer = |req: ReadSkillBundle| std::future::ready(if busy.swap(false, Ordering::SeqCst) { Ok(SkillBundlePiece { id: req.id, busy: true, error: Some("busy".into()), ..SkillBundlePiece::default() }) } else { packed.answer(req) });
    cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), answer, up).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), files, "busy, then whole");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An archive cut off with its turn's time leaves nothing to go on from, so
/// the next turn fetches the files, each kept as it comes: a line too slow
/// for the archive in one turn still gets there. Once here, the next
/// version of the skill may come whole again.
#[tokio::test]
async fn an_archive_cut_off_is_not_waited_for_again() {
    let dir = scratch("packed-slow");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    cache.hub_packs(true);
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let quiet = |_: ReadSkillBundle| std::future::pending::<Result<SkillBundlePiece, String>>();
    let cut = tokio::time::timeout(Duration::from_millis(200), cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), quiet, up)).await;
    assert!(cut.is_err() && blobs.asked.load(Ordering::SeqCst) == 0);
    cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4);
    assert!(cache.unpacked().asked.is_empty(), "forgotten once it is here");
    // Noted, though it is here (its turn given up as it landed): forgotten
    // as it is found.
    let name = skill_cache_name(&notes.bundle_hash).unwrap();
    cache.unpacked().asked.insert(name.clone(), true);
    cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), never, up).await.unwrap();
    assert!(cache.unpacked().asked.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Once the hub welcomes the node anew, an archive cut off with the line,
/// refused, or given up before it had its time is asked for again; one the
/// line was too slow for is not, however often it comes back.
#[tokio::test(start_paused = true)]
async fn only_an_archive_the_line_was_too_slow_for_is_not_asked_for_on_the_next() {
    let dir = scratch("packed-redialled");
    let blobs = Blobs::default();
    // Its archive is two pieces.
    let (md, big) = (b"# Notes\n".to_vec(), noise(PACKED_PIECE as usize + 777, 5));
    for bytes in [&md, &big] {
        blobs.keep(bytes);
    }
    let notes = skill("notes", vec![entry(SKILL_MD, &md, false), entry("data.bin", &big, false)]);
    let name = skill_cache_name(&notes.bundle_hash).unwrap();
    let packed = Packed::new(archive(&said(&notes, &blobs)));
    // No file to be had by itself, so that the bundle is not here after.
    let none = Blobs::default();
    // How the line does from when the archive is asked for: whether it is
    // known to stand, and when it goes silent, if it does.
    let (line, silent) = (AtomicBool::new(true), Mutex::new(None::<Instant>));
    let heard = || line.load(Ordering::SeqCst).then(|| silent.lock().unwrap().map_or_else(Instant::now, |at| at.min(Instant::now())));
    let cut_in = |after: Duration| {
        silent.lock().unwrap().get_or_insert(Instant::now() + after);
    };
    type Asked = std::pin::Pin<Box<dyn Future<Output = Result<SkillBundlePiece, String>>>>;
    type Hub<'a> = Box<dyn Fn(&Cache, ReadSkillBundle) -> Asked + 'a>;
    let quiet = || -> Asked { Box::pin(std::future::pending()) };
    let says = |said: Result<SkillBundlePiece, String>| -> Asked { Box::pin(std::future::ready(said)) };
    // As [`ask`] ends a read not answered.
    let late = || -> Asked {
        Box::pin(async {
            tokio::time::sleep(PIECE_WITHIN).await;
            Err("the hub did not answer within 20 s".into())
        })
    };
    let (turn, soon) = (LAY_OUT_WITHIN, Duration::from_millis(900));
    // How the hub answers and what becomes of the line meanwhile, how long
    // the turn waits, and whether the archive is asked for again on the next
    // line.
    let ways: Vec<(&str, Hub, Duration, bool)> = vec![
        ("given up with its turn, the line standing", Box::new(|_, _| quiet()), turn, false),
        ("not answered in time, the line standing", Box::new(|_, _| late()), turn, false),
        ("its first piece alone in time", Box::new(|_, req| if req.offset == 0 { says(packed.answer(req)) } else { late() }), turn, false),
        ("not answered in time, the hub last heard some way in", Box::new(|_, _| {
            cut_in(Duration::from_secs(15));
            late()
        }), turn, false),
        ("not answered, the line silent since it was asked", Box::new(|_, _| {
            cut_in(Duration::ZERO);
            late()
        }), turn, true),
        ("given up with its turn, the line silent since its first piece", Box::new(|_, req| if req.offset == 0 { says(packed.answer(req)) } else {
            cut_in(Duration::from_secs(1));
            quiet()
        }), turn, true),
        ("its turn stopped soon after", Box::new(|_, _| quiet()), soon, true),
        ("its turn stopped just short of its time", Box::new(|_, _| quiet()), PIECE_WITHIN - Duration::from_millis(100), true),
        ("given up, the line gone", Box::new(|_, _| {
            line.store(false, Ordering::SeqCst);
            quiet()
        }), turn, true),
        ("not answered, the line gone", Box::new(|_, _| {
            line.store(false, Ordering::SeqCst);
            late()
        }), turn, true),
        ("given up, the line gone and back meanwhile", Box::new(|cache, _| {
            cache.hub_packs(true);
            quiet()
        }), turn, true),
        ("refused", Box::new(|_, req| says(Ok(SkillBundlePiece { id: req.id, bundle_hash: req.bundle_hash, error: Some("not kept whole".into()), ..SkillBundlePiece::default() }))), turn, true),
    ];
    for (n, (what, hub, within, again)) in ways.iter().enumerate() {
        let cache = Cache::new(dir.join(n.to_string()));
        cache.hub_packs(true);
        line.store(true, Ordering::SeqCst);
        *silent.lock().unwrap() = None;
        let cut = tokio::time::timeout(*within, cache.ensure_fetched(&notes, |req| std::future::ready(none.answer(req)), |req| hub(&cache, req), heard)).await;
        assert!(!matches!(cut, Ok(Ok(_))), "{what}");
        line.store(true, Ordering::SeqCst);
        // Welcomed anew, before every turn.
        for _ in 0..3 {
            cache.hub_packs(true);
        }
        assert_eq!(!cache.unpacked().asked.contains_key(&name), *again, "{what}");
        let (packs, files) = (packed.asked.load(Ordering::SeqCst), blobs.asked.load(Ordering::SeqCst));
        cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), |req| std::future::ready(packed.answer(req)), up).await.unwrap();
        assert_eq!((packed.asked.load(Ordering::SeqCst) > packs, blobs.asked.load(Ordering::SeqCst) == files), (*again, *again), "{what}");
        assert!(cache.unpacked().asked.is_empty(), "{what}: forgotten once it is here");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An archive's time runs from when it is first asked for: one that waited
/// long for its turn to ask, other fetches' pieces ahead of it, and was given
/// up soon after (or never asked for at all) is not taken for too slow.
#[tokio::test(start_paused = true)]
async fn an_archive_waiting_for_its_turn_to_ask_is_not_taken_for_slow() {
    let dir = scratch("packed-waiting");
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let name = skill_cache_name(&notes.bundle_hash).unwrap();
    for (n, (what, held_for, asks)) in [("asked for late", LAY_OUT_WITHIN - Duration::from_secs(1), 1), ("never asked for", LAY_OUT_WITHIN * 2, 0)].into_iter().enumerate() {
        let cache = Cache::new(dir.join(n.to_string()));
        cache.hub_packs(true);
        let asked = AtomicUsize::new(0);
        let quiet = |_: ReadSkillBundle| {
            asked.fetch_add(1, Ordering::SeqCst);
            std::future::pending::<Result<SkillBundlePiece, String>>()
        };
        let others = async {
            let held = cache.pieces.acquire_many(PIECES_AT_ONCE as u32).await.unwrap();
            tokio::time::sleep(held_for).await;
            drop(held);
        };
        let turn = tokio::time::timeout(LAY_OUT_WITHIN, cache.ensure_fetched(&notes, |req| std::future::ready(blobs.answer(req)), quiet, up));
        let ((), cut) = tokio::join!(others, turn);
        assert!(cut.is_err(), "{what}");
        assert_eq!(asked.load(Ordering::SeqCst), asks, "{what}");
        assert_eq!(cache.unpacked().asked.get(&name), Some(&false), "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line that brings one answer every so often, `answers` of them, and
/// then nothing more.
struct Trickle {
    every: Duration,
    answers: AtomicUsize,
    line: tokio::sync::Mutex<()>,
}

impl Trickle {
    fn new(every: Duration, answers: usize) -> Trickle {
        Trickle { every, answers: AtomicUsize::new(answers), line: tokio::sync::Mutex::new(()) }
    }

    async fn bring<P>(&self, answer: P) -> P {
        let _one = self.line.lock().await;
        if self.answers.load(Ordering::SeqCst) == 0 {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(self.every).await;
        self.answers.fetch_sub(1, Ordering::SeqCst);
        answer
    }
}

/// A skill of `count` small files, kept by `blobs`.
fn small_files(blobs: &Blobs, slug: &str, count: usize) -> ResolvedSkill {
    let files = (0..count)
        .map(|n| {
            let bytes = format!("{slug} {n}\n").into_bytes();
            blobs.keep(&bytes);
            entry(&if n == 0 { SKILL_MD.to_owned() } else { format!("refs/f{n}.md") }, &bytes, false)
        })
        .collect();
    skill(slug, files)
}

/// How many files `cache` keeps by their hash.
fn blobs_kept(cache: &Cache) -> usize {
    std::fs::read_dir(cache.root().join(BLOBS)).map(|entries| entries.flatten().filter(|entry| pill_proto::sha256_hex_ok(&entry.file_name().to_string_lossy())).count()).unwrap_or(0)
}

/// A turn's skills that keep coming are waited for past [`LAY_OUT_WITHIN`],
/// file by file and as an archive, which keeps no file until it is whole: a
/// node with none of them has them in its first turn.
#[tokio::test(start_paused = true)]
async fn skills_that_keep_coming_are_waited_for() {
    let dir = scratch("steady");
    let every = Duration::from_secs(10);
    let blobs = Blobs::default();

    let cache = Cache::new(dir.join("files"));
    let notes = small_files(&blobs, "notes", 8);
    let (began, line) = (Instant::now(), Trickle::new(every, usize::MAX));
    let got = fetch_all(&cache, std::slice::from_ref(&notes), |req| line.bring(blobs.answer(req)), never, up).await;
    let (at, fetched) = got[0].1.as_ref().unwrap();
    assert!(*fetched);
    assert_eq!(cached_bundle_files(at), 8);
    assert!(began.elapsed() >= every * 8 && began.elapsed() > LAY_OUT_WITHIN * 2, "{:?}", began.elapsed());

    let cache = Cache::new(dir.join("archive"));
    cache.hub_packs(true);
    // Five pieces of bytes that do not pack, and a sixth for what the archive
    // adds, in files no larger than one may be.
    let mut files = vec![(SKILL_MD.to_owned(), b"# Large\n".to_vec())];
    files.extend([2, 2, 1].into_iter().enumerate().map(|(n, pieces)| (format!("data{n}.bin"), noise(PACKED_PIECE as usize * pieces, 7 + n as u64))));
    for (_, bytes) in &files {
        blobs.keep(bytes);
    }
    let large = skill("large", files.iter().map(|(path, bytes)| entry(path, bytes, false)).collect());
    let packed = Packed::new(archive(&said(&large, &blobs)));
    let none = Blobs::default();
    let (began, line) = (Instant::now(), Trickle::new(every, usize::MAX));
    let got = fetch_all(&cache, std::slice::from_ref(&large), |req| std::future::ready(none.answer(req)), |req| line.bring(packed.answer(req)), up).await;
    assert_eq!(cached_bundle_files(&got[0].1.as_ref().unwrap().0), 4);
    assert_eq!((none.asked.load(Ordering::SeqCst), packed.asked.load(Ordering::SeqCst)), (0, 6), "as an archive alone");
    assert!(began.elapsed() > LAY_OUT_WITHIN, "{:?}", began.elapsed());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A hub that stops sending is waited for no longer than [`LAY_OUT_WITHIN`]
/// after what it last sent, one that only says it is busy or refuses no
/// longer than if it said nothing; what came is kept, and the next turn asks
/// only for the rest.
#[tokio::test(start_paused = true)]
async fn skills_that_stop_coming_are_given_up_and_gone_on_from() {
    let dir = scratch("stalled");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let notes = small_files(&blobs, "notes", 20);
    let (began, line) = (Instant::now(), Trickle::new(Duration::from_secs(1), 5));
    let got = fetch_all(&cache, std::slice::from_ref(&notes), |req| line.bring(blobs.answer(req)), never, up).await;
    assert!(got[0].1.as_ref().unwrap_err().contains("nothing of the turn's skills came"), "{:?}", got[0].1);
    let took = began.elapsed();
    assert!(took >= LAY_OUT_WITHIN + Duration::from_secs(5) && took < LAY_OUT_WITHIN + Duration::from_secs(6), "{took:?}");
    assert_eq!(blobs_kept(&cache), 5, "what came is kept");

    let before = blobs.asked.load(Ordering::SeqCst);
    let got = fetch_all(&cache, std::slice::from_ref(&notes), |req| std::future::ready(blobs.answer(req)), never, up).await;
    assert_eq!(cached_bundle_files(&got[0].1.as_ref().unwrap().0), 20);
    assert_eq!(blobs.asked.load(Ordering::SeqCst) - before, 15, "only the rest");

    // A hub busy, or refusing, each time it answers: one skill's answers
    // never keep another, which gets none, waited for.
    let (quiet, told) = (small_files(&blobs, "quiet", 1), small_files(&blobs, "told", 60));
    for busy in [true, false] {
        let cache = Cache::new(dir.join(format!("busy-{busy}")));
        let began = Instant::now();
        let got = fetch_all(&cache, &[quiet.clone(), told.clone()], |req| {
            let silent = req.sha256 == quiet.files[0].sha256;
            async move {
                if silent {
                    std::future::pending::<()>().await;
                }
                tokio::time::sleep(Duration::from_secs(8)).await;
                Ok(SkillBlobPiece { id: req.id, busy, error: Some("not now".into()), ..SkillBlobPiece::default() })
            }
        }, never, up).await;
        assert!(got.iter().all(|(_, came)| came.is_err()), "busy {busy}");
        assert!(began.elapsed() < LAY_OUT_WITHIN + Duration::from_secs(1), "busy {busy}: {:?}", began.elapsed());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// However steadily they come, a turn waits for its skills no longer than
/// [`LAY_OUT_MAX_WITHIN`]: one whole by then is laid out, one that is not
/// keeps what came of it.
#[tokio::test(start_paused = true)]
async fn skills_that_come_too_slowly_are_given_up_at_the_most_a_turn_waits() {
    let dir = scratch("ceiling");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let (small, large) = (small_files(&blobs, "small", 1), small_files(&blobs, "large", 40));
    // Eleven answers by the 88th second, the next past the end.
    let (began, line) = (Instant::now(), Trickle::new(Duration::from_secs(8), usize::MAX));
    let got = fetch_all(&cache, &[small, large], |req| line.bring(blobs.answer(req)), never, up).await;
    assert!(got[0].1.is_ok(), "{:?}", got[0].1);
    assert!(got[1].1.as_ref().unwrap_err().contains("did not all come"), "{:?}", got[1].1);
    let took = began.elapsed();
    assert!(took >= LAY_OUT_MAX_WITHIN && took < LAY_OUT_MAX_WITHIN + Duration::from_secs(1), "{took:?}");
    assert!(took + Duration::from_secs(29) < Duration::from_secs(120), "well under the hub's `ghost_turn_ms`: {took:?}");
    assert_eq!(blobs_kept(&cache), 11, "what came is kept");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A skill still coming holds back none after it, and one skill that keeps
/// coming keeps the others waited for; they are handed on in the order
/// given, though they came in another.
#[tokio::test(start_paused = true)]
async fn skills_come_as_they_can_and_are_handed_on_in_order() {
    let dir = scratch("order");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let mut given = vec![small_files(&blobs, "late", 1)];
    given.extend((0..7).map(|n| small_files(&blobs, &format!("s{n}"), 1)));
    let late = given[0].files[0].sha256.clone();
    let (came, line) = (Mutex::new(Vec::new()), Trickle::new(Duration::from_secs(10), usize::MAX));
    // Past the time a hub that sends nothing is given, after all the others,
    // whichever is found missing, and so asked for, first.
    let late_at = Instant::now() + Duration::from_secs(75);
    let got = fetch_all(&cache, &given, |req| {
        let (sha, answer) = (req.sha256.clone(), blobs.answer(req));
        let (late, line, came) = (&late, &line, &came);
        async move {
            if sha == *late {
                tokio::time::sleep_until(late_at).await;
            } else {
                line.bring(()).await;
            }
            came.lock().unwrap().push(sha);
            answer
        }
    }, never, up).await;
    assert!(got.iter().all(|(_, came)| came.is_ok()), "{got:?}");
    assert_eq!(got.iter().map(|(skill, _)| skill.slug.as_str()).collect::<Vec<_>>(), given.iter().map(|skill| skill.slug.as_str()).collect::<Vec<_>>());
    assert_eq!(came.lock().unwrap().last(), Some(&late), "the first given came last, holding back none");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line shared by all that is asked of the hub, bringing its answers one
/// after another at `rate` bytes a second: each asked behind those before it.
struct Slow {
    rate: u64,
    free_at: Mutex<Instant>,
}

impl Slow {
    /// Brings `piece` to the read of `waiting` that asked for it, in its turn.
    fn bring(&self, waiting: &Arc<Waiting>, piece: SkillBundlePiece) {
        let at = {
            let mut free = self.free_at.lock().unwrap();
            *free = (*free).max(Instant::now()) + Duration::from_millis(piece.base64.len() as u64 * 1000 / self.rate);
            *free
        };
        let waiting = waiting.clone();
        tokio::spawn(async move {
            tokio::time::sleep_until(at).await;
            waiting.answered_bundle(piece);
        });
    }
}

/// Three large skills asked for at once over a line others slow to 80 KB a
/// second (as measured 2026-12-31, each about 800 KB packed) come as the
/// archives they were asked for as, each read waited for while the others
/// come: none is given up part way, to come file by file all over again.
#[tokio::test(start_paused = true)]
async fn archives_on_a_slow_line_are_waited_for_while_they_come() {
    let dir = scratch("slow-line");
    let (cache, blobs) = (Cache::new(dir.join(SKILL_CACHE)), Blobs::default());
    cache.hub_packs(true);
    let mut packs = HashMap::new();
    let skills: Vec<ResolvedSkill> = ["taste", "video", "stage"]
        .iter()
        .enumerate()
        .map(|(n, slug)| {
            let (md, data) = (format!("# {slug}\n").into_bytes(), noise(800_000, 11 + n as u64));
            blobs.keep(&md);
            blobs.keep(&data);
            let one = skill(slug, vec![entry(SKILL_MD, &md, false), entry("data.bin", &data, false)]);
            packs.insert(one.bundle_hash.clone(), Packed::new(archive(&said(&one, &blobs))));
            one
        })
        .collect();
    let (waiting, line, began) = (Arc::new(Waiting::default()), Slow { rate: 80_000, free_at: Mutex::new(Instant::now()) }, Instant::now());
    let file = |req: ReadSkillBlob| -> std::future::Ready<Result<SkillBlobPiece, String>> { panic!("asked for a file: {req:?}") };
    let whole = |req: ReadSkillBundle| {
        let (waiting, line, piece) = (&waiting, &line, packs[&req.bundle_hash].answer(req.clone()).unwrap());
        async move { answer_to(waiting, |all| &all.bundles, req.id, || line.bring(waiting, piece)).await }
    };
    let got = fetch_all(&cache, &skills, file, whole, up).await;
    assert!(got.iter().all(|(_, came)| came.as_ref().is_ok_and(|(_, fetched)| *fetched)), "{got:?}");
    assert!(began.elapsed() > PIECE_WITHIN * 2 && began.elapsed() < LAY_OUT_MAX_WITHIN, "{:?}", began.elapsed());
    assert!(waiting.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A read is given up [`PIECE_WITHIN`] after it was asked where nothing
/// comes, or after the last piece of any read did; and at
/// [`PIECE_MOST_WITHIN`] however steadily others come.
#[tokio::test(start_paused = true)]
async fn a_read_is_waited_for_while_others_are_answered_but_not_for_good() {
    let every = Duration::from_secs(15);
    for (others, had) in [(0, PIECE_WITHIN), (1, every + PIECE_WITHIN), (100, PIECE_MOST_WITHIN)] {
        let waiting = Waiting::default();
        let answers = async {
            for n in 0..others {
                tokio::time::sleep(every).await;
                // One nobody waits for says nothing of the others.
                assert!(!waiting.answered(SkillBlobPiece { id: "nobody's".into(), ..Default::default() }));
                let (to, _from) = oneshot::channel();
                open(&waiting.blobs).insert(n.to_string(), to);
                assert!(waiting.answered(SkillBlobPiece { id: n.to_string(), ..Default::default() }));
            }
            std::future::pending::<()>().await;
        };
        let began = Instant::now();
        let why = tokio::select! {
            got = answer_to(&waiting, |all| &all.bundles, "lost".into(), || ()) => got.unwrap_err(),
            () = answers => unreachable!(),
        };
        assert_eq!(began.elapsed().as_secs(), had.as_secs(), "{others}");
        assert!(why.contains(&format!("within {} s", had.as_secs())), "{why}");
        assert!(waiting.is_empty());
    }
}

/// Turns that wait for one skill at once are all waited for while it comes,
/// file by file or as an archive, though only one of them asks for it; when
/// it stops coming, all are given up in the time one alone is.
#[tokio::test(start_paused = true)]
async fn what_comes_of_a_fetch_is_heard_by_every_turn_that_waits_for_it() {
    let dir = scratch("shared");
    let blobs = Blobs::default();
    let notes = small_files(&blobs, "notes", 7);
    let turn = std::slice::from_ref(&notes);
    // How many answers come, ten seconds apart.
    for (what, answers) in [("comes whole", usize::MAX), ("stops coming", 5)] {
        let cache = Cache::new(dir.join(what));
        let (began, line) = (Instant::now(), Trickle::new(Duration::from_secs(10), answers));
        let none = |req: ReadSkillBlob| -> std::future::Ready<Result<SkillBlobPiece, String>> { panic!("asked for again: {req:?}") };
        let (first, second) = tokio::join!(fetch_all(&cache, turn, |req| line.bring(blobs.answer(req)), never, up), fetch_all(&cache, turn, none, never, up));
        let took = began.elapsed();
        if answers == usize::MAX {
            assert!(first[0].1.as_ref().unwrap().1, "{what}: fetched by the first");
            assert!(!second[0].1.as_ref().unwrap().1, "{what}: found by the second");
            assert!(took >= Duration::from_secs(70), "{what}: {took:?}");
        } else {
            for got in [first, second] {
                assert!(got[0].1.as_ref().unwrap_err().contains("nothing of the turn's skills came"), "{what}: {:?}", got[0].1);
            }
            assert!(took >= LAY_OUT_WITHIN + Duration::from_secs(50) && took < LAY_OUT_WITHIN + Duration::from_secs(51), "{what}: {took:?}");
        }
    }

    // An archive of five pieces or more, which keeps nothing until it is whole.
    let cache = Cache::new(dir.join("archive"));
    cache.hub_packs(true);
    let mut files = vec![(SKILL_MD.to_owned(), b"# Large\n".to_vec())];
    files.extend((0..5).map(|n| (format!("data{n}.bin"), noise(PACKED_PIECE as usize, 7 + n))));
    for (_, bytes) in &files {
        blobs.keep(bytes);
    }
    let large = skill("large", files.iter().map(|(path, bytes)| entry(path, bytes, false)).collect());
    let turn = std::slice::from_ref(&large);
    let packed = Packed::new(archive(&said(&large, &blobs)));
    let none = |req: ReadSkillBlob| -> std::future::Ready<Result<SkillBlobPiece, String>> { panic!("asked for a file: {req:?}") };
    let (began, line) = (Instant::now(), Trickle::new(Duration::from_secs(10), usize::MAX));
    let (first, second) = tokio::join!(fetch_all(&cache, turn, none, |req| line.bring(packed.answer(req)), up), fetch_all(&cache, turn, none, never, up));
    assert!(first[0].1.is_ok() && second[0].1.is_ok(), "{first:?} {second:?}");
    assert!(began.elapsed() > LAY_OUT_WITHIN, "{:?}", began.elapsed());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Once a turn has given up, nothing more is asked of the hub for it: not by
/// the files that waited for those given up first to let go of the line.
#[tokio::test(start_paused = true)]
async fn a_turn_that_has_given_up_asks_the_hub_for_nothing_more() {
    let dir = scratch("given-up");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let given = ["one", "two"].map(|slug| small_files(&blobs, slug, BLOB_FETCH_AT_ONCE));
    const { assert!(2 * BLOB_FETCH_AT_ONCE > PIECES_AT_ONCE, "some wait") };
    let (asked, first_asked) = (AtomicUsize::new(0), tokio::sync::Notify::new());
    let silent = |_: ReadSkillBlob| {
        if asked.fetch_add(1, Ordering::SeqCst) + 1 == BLOB_FETCH_AT_ONCE {
            first_asked.notify_one();
        }
        std::future::pending::<Result<SkillBlobPiece, String>>()
    };
    // Two turns out of time at once, the clock standing still while the first
    // asks: the one that holds the most of the line is always given up first
    // (`join`, unlike `tokio::join!`, looks at them in this order each time).
    let (first, second) = futures::future::join(fetch_all(&cache, &given[..1], silent, never, up), async {
        first_asked.notified().await;
        fetch_all(&cache, &given[1..], silent, never, up).await
    })
    .await;
    for (_, came) in first.iter().chain(&second) {
        assert!(came.as_ref().is_err_and(|why| why.contains("nothing of the turn's skills came")), "{came:?}");
    }
    assert_eq!(asked.load(Ordering::SeqCst), PIECES_AT_ONCE);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A skill still queued behind ones that do not come as the time runs out is
/// handed on when another turn has put it on the disk meanwhile, and gives
/// those no more time. Only one this process has checked, and still whole, is.
#[tokio::test(start_paused = true)]
async fn a_queued_skill_another_turn_put_on_the_disk_is_not_left_out() {
    let dir = scratch("queued");
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let blobs = Blobs::default();
    let given: Vec<ResolvedSkill> = (0..FETCH_AT_ONCE + 1).map(|n| small_files(&blobs, &format!("s{n}"), 2)).collect();
    const { assert!(2 * FETCH_AT_ONCE < PIECES_AT_ONCE, "the other turn may ask too") };
    let asked = Mutex::new(BTreeSet::new());
    let silent = |req: ReadSkillBlob| {
        asked.lock().unwrap().insert(req.sha256);
        std::future::pending::<Result<SkillBlobPiece, String>>()
    };
    let (began, line) = (Instant::now(), Trickle::new(Duration::from_secs(10), usize::MAX));
    let (first, second) = futures::future::join(fetch_all(&cache, &given, silent, never, up), async {
        // The clock moves only once every skill was looked for: the one not
        // asked for by then is queued.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let queued: Vec<ResolvedSkill> = given.iter().filter(|skill| !asked.lock().unwrap().contains(&skill.files[0].sha256)).cloned().collect();
        assert_eq!(queued.len(), 1, "{queued:?}");
        fetch_all(&cache, &queued, |req| line.bring(blobs.answer(req)), never, up).await
    })
    .await;
    let took = began.elapsed();
    let (queued, put) = &second[0];
    let put = put.as_ref().unwrap();
    assert!(put.1, "fetched by the other turn");
    for (skill, came) in &first {
        if skill.bundle_hash == queued.bundle_hash {
            assert_eq!(came.as_ref().unwrap(), &(put.0.clone(), false));
        } else {
            assert!(came.as_ref().is_err_and(|why| why.contains("nothing of the turn's skills came")), "{came:?}");
        }
    }
    let over = Duration::from_secs(21) + LAY_OUT_WITHIN;
    assert!(took >= over && took < over + Duration::from_secs(1), "{took:?}");

    assert!(Cache::new(dir.join(SKILL_CACHE)).kept_now(queued).await.is_none(), "not checked by that process");
    assert_eq!(cache.kept_now(queued).await.as_ref(), Some(&put.0));
    std::fs::remove_dir_all(&put.0).unwrap();
    assert!(cache.kept_now(queued).await.is_none(), "no longer there");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A piece that comes in the very instant the time runs out still has the
/// next one asked for, of a file and of an archive.
#[tokio::test(start_paused = true)]
async fn a_piece_that_comes_as_the_time_runs_out_has_the_next_asked_for() {
    let dir = scratch("instant");
    let blobs = Blobs::default();
    let (md, data) = (b"# Large\n".to_vec(), noise(SKILL_BLOB_PIECE_MOST as usize * 2, 7));
    blobs.keep(&md);
    blobs.keep(&data);
    let large = skill("large", vec![entry(SKILL_MD, &md, false), entry("data.bin", &data, false)]);
    let packed = Packed::new(archive(&said(&large, &blobs)));
    for packs in [false, true] {
        let cache = Cache::new(dir.join(packs.to_string()));
        cache.hub_packs(packs);
        let began = Instant::now();
        let file = |req| {
            assert!(!packs, "asked for a file: {req:?}");
            let answer = blobs.answer(req);
            async move {
                tokio::time::sleep(LAY_OUT_WITHIN).await;
                answer
            }
        };
        let whole = |req| {
            let answer = packed.answer(req);
            async move {
                tokio::time::sleep(LAY_OUT_WITHIN).await;
                answer
            }
        };
        let got = fetch_all(&cache, std::slice::from_ref(&large), file, whole, up).await;
        assert!(got[0].1.as_ref().is_ok_and(|(_, fetched)| *fetched), "packs: {packs}: {:?}", got[0].1);
        assert_eq!(began.elapsed().as_secs(), 2 * LAY_OUT_WITHIN.as_secs(), "packs: {packs}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Skills on the disk already are found though more than are fetched at once
/// never come, given before them, and are handed on in the order given (two
/// of one name too): by the process that put them there, and by the next,
/// which reads them through first.
#[tokio::test(start_paused = true)]
async fn skills_already_here_never_wait_behind_ones_that_do_not_come() {
    let dir = scratch("kept-first");
    let blobs = Blobs::default();
    let here: Vec<ResolvedSkill> = [("twice", 2), ("other", 1), ("twice", 3)].into_iter().map(|(slug, count)| small_files(&blobs, slug, count)).collect();
    let cache = Cache::new(dir.join(SKILL_CACHE));
    let got = fetch_all(&cache, &here, |req| std::future::ready(blobs.answer(req)), never, up).await;
    assert!(got.iter().all(|(_, came)| came.is_ok()), "{got:?}");

    let mut given: Vec<ResolvedSkill> = (0..FETCH_AT_ONCE + 1).map(|n| small_files(&blobs, &format!("gone{n}"), 1)).collect();
    given.extend(here);
    for (what, cache) in [("this process", cache), ("the next", Cache::new(dir.join(SKILL_CACHE)))] {
        let began = Instant::now();
        let asked = AtomicUsize::new(0);
        let silent = |_: ReadSkillBlob| {
            asked.fetch_add(1, Ordering::SeqCst);
            std::future::pending::<Result<SkillBlobPiece, String>>()
        };
        let got = fetch_all(&cache, &given, silent, never, up).await;
        assert_eq!(asked.load(Ordering::SeqCst), FETCH_AT_ONCE, "{what}");
        assert!(began.elapsed() >= LAY_OUT_WITHIN && began.elapsed() < LAY_OUT_WITHIN + Duration::from_secs(1), "{what}: {:?}", began.elapsed());
        assert_eq!(got.iter().map(|(skill, _)| &skill.bundle_hash).collect::<Vec<_>>(), given.iter().map(|skill| &skill.bundle_hash).collect::<Vec<_>>(), "{what}");
        for (n, (skill, came)) in got.iter().enumerate() {
            if n <= FETCH_AT_ONCE {
                assert!(came.is_err(), "{what}: {}", skill.slug);
            } else {
                let (at, fetched) = came.as_ref().unwrap_or_else(|why| panic!("{what}: {}: {why}", skill.slug));
                assert_eq!((cached_bundle_files(at), *fetched), (skill.files.len(), false), "{what}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A kept file found not to be what it names is left for the right one to be
/// moved onto, never taken away: a bundle that finds it so never takes away
/// the right one another bundle has just put there.
#[test]
fn a_bad_kept_file_is_replaced_never_taken_away() {
    let dir = scratch("bad-blob");
    let kept = dir.join(BLOBS);
    let bytes = noise(64 * 1024, 11);
    let file = entry("data.bin", &bytes, false);
    let spoilt = vec![0; bytes.len()];
    put_blob(&kept, &file.sha256, &spoilt).unwrap();
    assert!(!blob_whole(&kept, &file));
    assert_eq!(std::fs::read(kept.join(&file.sha256)).unwrap(), spoilt, "left where it is");
    put_blob(&kept, &file.sha256, &bytes).unwrap();
    assert!(blob_whole(&kept, &file));

    // One bundle looks at it all the while another puts the right one there.
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                blob_whole(&kept, &file);
            }
        });
        let lost = (0..300).filter(|_| {
            put_blob(&kept, &file.sha256, &spoilt).unwrap();
            std::thread::sleep(Duration::from_micros(100));
            put_blob(&kept, &file.sha256, &bytes).unwrap();
            std::thread::sleep(Duration::from_micros(100));
            !blob_whole(&kept, &file)
        });
        let lost = lost.count();
        done.store(true, Ordering::SeqCst);
        assert_eq!(lost, 0, "the right one was taken away");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a crash can leave (nothing is flushed file by file): a blob empty,
/// short, or as long as it should be but not its bytes, a half-written one,
/// a stage, a bundle without its mark, or one marked whole with a file of
/// its size but not its bytes. None of it is ever put in a bundle, or given
/// to a turn: what is not whole is fetched again in the same call.
#[tokio::test]
async fn what_a_crash_leaves_is_never_taken_for_whole() {
    let dir = scratch("crash");
    let root = dir.join(SKILL_CACHE);
    let blobs = Blobs::default();
    let (notes, _) = bundle(&blobs);
    let kept = root.join(BLOBS);
    std::fs::create_dir_all(&kept).unwrap();
    let [md, script, big] = [0, 1, 2].map(|n| notes.files[n].clone());
    std::fs::write(kept.join(&md.sha256), b"").unwrap();
    std::fs::write(kept.join(&script.sha256), vec![0; script.size as usize]).unwrap();
    std::fs::write(kept.join(&big.sha256), vec![1; 10]).unwrap();
    std::fs::write(kept.join(format!("{BLOB_STAGE}{}.1.1", md.sha256)), b"half").unwrap();
    let name = skill_cache_name(&notes.bundle_hash).unwrap();
    std::fs::create_dir_all(root.join(format!("{CACHE_STAGE}{name}.1.1"))).unwrap();
    std::fs::create_dir_all(root.join(&name)).unwrap();
    std::fs::write(root.join(&name).join(SKILL_MD), b"half").unwrap();
    let ensure = || async { Cache::new(root.clone()).ensure(&notes, |req| std::future::ready(blobs.answer(req))).await.unwrap() };
    let whole = |at: &Path| {
        for file in &notes.files {
            assert_eq!(sha256_hex(&std::fs::read(at.join(&file.path)).unwrap()), file.sha256, "{}", file.path);
        }
    };
    let at = ensure().await;
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 4, "every one of them fetched again");
    whole(&at);

    // Marked whole, each file of its size, but not its bytes: the script in
    // the bundle alone, the big file in what is kept of it too.
    let spoil = |at: PathBuf, file: &SkillFileEntry| {
        pill_platform::sealed_root::set_path_mode(&at, 0o600).unwrap();
        std::fs::remove_file(&at).unwrap();
        std::fs::write(&at, vec![0; file.size as usize]).unwrap();
    };
    spoil(at.join(&script.path), &script);
    spoil(at.join(&big.path), &big);
    spoil(kept.join(&big.sha256), &big);
    assert!(cached_whole(&at, &notes.bundle_hash, &notes.files), "whole by its looks");
    // The next process finds it, and repairs it at once: the script from
    // what is kept, the big file alone from the hub, in two pieces.
    assert_eq!(ensure().await, at);
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 6);
    whole(&at);
    // The one after finds nothing to do.
    ensure().await;
    assert_eq!(blobs.asked.load(Ordering::SeqCst), 6);

    // Nor is such a bundle kept for the whole one put in its place.
    spoil(at.join(&script.path), &script);
    put_bundle(&root, &name, &notes, &kept).unwrap();
    whole(&at);
    // One that is whole is.
    std::fs::write(at.join("still-here"), b"").unwrap();
    put_bundle(&root, &name, &notes, &kept).unwrap();
    assert!(at.join("still-here").exists(), "not replaced");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where a file cannot be linked (here its place is taken; another disk is
/// refused the same way), it is copied, read only all the same.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_linked_is_copied() {
    use std::os::unix::fs::MetadataExt;
    let dir = scratch("copied");
    let (blob, to) = (dir.join("blob"), dir.join("to"));
    std::fs::write(&blob, b"kept").unwrap();
    std::fs::write(&to, b"there before").unwrap();
    link_or_copy(&blob, &to, false).unwrap();
    assert_eq!((std::fs::read(&to).unwrap().as_slice(), mode(&to)), (b"kept".as_slice(), 0o444));
    assert_eq!(std::fs::metadata(&blob).unwrap().nlink(), 1, "a copy");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 500 files and 10 MB laid in the cache, whole and file by file, from a
/// hub 5 ms away. The time is held to a budget in an optimised build
/// (`cargo test --profile quick`), and only printed in any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_bundle_is_here_in_well_under_a_second() {
    const AWAY: Duration = Duration::from_millis(5);
    let dir = scratch("timing");
    let blobs = Blobs::default();
    let md = b"# Large\n".to_vec();
    blobs.keep(&md);
    let mut files = vec![entry(SKILL_MD, &md, false)];
    for n in 0..499u64 {
        // Half of it packs, as text does; half does not.
        let mut bytes = noise(10_240, n + 1);
        bytes.extend(format!("line {n} of a reference\n").into_bytes().iter().cycle().take(10_240));
        blobs.keep(&bytes);
        files.push(entry(&format!("refs/{}/r{n:03}.md", n % 20), &bytes, false));
    }
    let large = skill("large", files);
    let total: u64 = large.files.iter().map(|file| file.size).sum();
    assert!(large.files.len() == 500 && total > 10_000_000, "{total}");
    let packed = Packed::new(archive(&said(&large, &blobs)));
    let mut times = Vec::new();
    for (run, packs) in [(0, true), (1, true), (2, true), (3, false)] {
        let cache = Cache::new(dir.join(run.to_string()));
        cache.hub_packs(packs);
        let (blobs, packed) = (&blobs, &packed);
        let began = std::time::Instant::now();
        let file = |req| async move {
            tokio::time::sleep(AWAY).await;
            blobs.answer(req)
        };
        let whole = |req| async move {
            tokio::time::sleep(AWAY).await;
            packed.answer(req)
        };
        let (at, _) = cache.ensure_fetched(&large, file, whole, up).await.unwrap();
        times.push(began.elapsed());
        assert_eq!(cached_bundle_files(&at), 500);
    }
    let best = times[..3].iter().min().unwrap();
    eprintln!("500 files, {total} bytes ({} packed): whole {:?}, file by file {:?}", packed.bytes.len(), &times[..3], times[3]);
    if cfg!(not(debug_assertions)) {
        assert!(*best < Duration::from_secs(1), "{times:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The files in a cached bundle's folder, its mark aside.
fn cached_bundle_files(at: &Path) -> usize {
    fn walk(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().flatten().map(|entry| if entry.file_type().unwrap().is_dir() { walk(&entry.path()) } else { 1 }).sum()
    }
    walk(at) - 1
}

/// The files the cache keeps by hash are let go once unused for long, a
/// file left half written once its few minutes are past, and past the cap
/// those used longest ago first, never one used within those minutes;
/// anything not the cache's own is left.
#[test]
fn the_files_kept_by_hash_are_let_go_oldest_first_within_their_cap() {
    let dir = scratch("blobs");
    let blobs = dir.join(BLOBS);
    std::fs::create_dir_all(&blobs).unwrap();
    let ago = |secs: u64| std::time::SystemTime::now() - Duration::from_secs(secs);
    let put = |name: &str, len: usize, at: std::time::SystemTime| {
        std::fs::write(blobs.join(name), vec![0u8; len]).unwrap();
        std::fs::File::options().write(true).open(blobs.join(name)).unwrap().set_modified(at).unwrap();
    };
    let (stale, old, older, fresh) = ("a".repeat(64), "b".repeat(64), "c".repeat(64), "d".repeat(64));
    put(&stale, 10, ago(40 * 24 * 3600));
    put(&older, 1000, ago(3 * 3600));
    put(&old, 1000, ago(2 * 3600));
    put(&fresh, 1000, ago(1));
    put(&format!("{BLOB_STAGE}{}.1.2", "e".repeat(64)), 10, ago(3600));
    put(&format!("{BLOB_STAGE}{}.1.3", "f".repeat(64)), 10, ago(1));
    put("notes.txt", 10, ago(40 * 24 * 3600));
    sweep_blobs(&blobs, CACHE_KEPT, STAGE_KEPT, 1_500);
    let mut left: Vec<String> = std::fs::read_dir(&blobs).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    let mut wanted = vec![fresh.clone(), "notes.txt".to_owned(), format!("{BLOB_STAGE}{}.1.3", "f".repeat(64))];
    wanted.sort();
    // Unused past kept: gone; past the cap, the one used longest ago, then
    // the next, until what is left fits; a stage left long ago gone.
    assert_eq!(left, wanted);
    // A file used within its minutes stays even over the cap.
    sweep_blobs(&blobs, CACHE_KEPT, STAGE_KEPT, 0);
    assert!(blobs.join(&fresh).exists(), "used just now");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cache_lets_go_only_of_old_bundles_and_stages_of_its_own() {
    let dir = scratch("sweep");
    let root = dir.join(SKILL_CACHE);
    let (old, young, theirs) = (format!("sha256-{}", "a".repeat(64)), format!("sha256-{}", "b".repeat(64)), "notes".to_owned());
    for name in [&old, &young, &theirs] {
        std::fs::create_dir_all(root.join(name)).unwrap();
        std::fs::write(root.join(name).join(CACHE_MARK), "x").unwrap();
    }
    let stage = root.join(format!("{CACHE_STAGE}{young}.1.2"));
    std::fs::create_dir_all(&stage).unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(40 * 24 * 60 * 60);
    std::fs::File::options().write(true).open(root.join(&old).join(CACHE_MARK)).unwrap().set_modified(long_ago).unwrap();
    std::fs::File::options().write(true).open(root.join(&theirs).join(CACHE_MARK)).unwrap().set_modified(long_ago).unwrap();
    sweep_cache(&root, CACHE_KEPT, STAGE_KEPT, CACHE_MAX_BYTES, &BTreeSet::new());
    assert!(!root.join(&old).exists(), "unused for longer than kept");
    assert!(root.join(&young).exists(), "used lately");
    assert!(root.join(&theirs).exists(), "not one of ours");
    assert!(stage.exists(), "a stage made just now");
    sweep_cache(&root, Duration::ZERO, Duration::ZERO, CACHE_MAX_BYTES, &BTreeSet::from([young.clone()]));
    assert!(root.join(&young).exists() && stage.exists(), "held by a fetch now");
    // A stage older than its few minutes goes, the bundle used lately stays.
    let earlier = std::time::SystemTime::now() - STAGE_KEPT - Duration::from_secs(60);
    crate::test_files::set_dir_modified(&stage, earlier);
    sweep_cache(&root, CACHE_KEPT, STAGE_KEPT, CACHE_MAX_BYTES, &BTreeSet::new());
    assert!(!stage.exists() && root.join(&young).exists(), "a stage a fetch left is let go within minutes");
    sweep_cache(&root, Duration::ZERO, STAGE_KEPT, CACHE_MAX_BYTES, &BTreeSet::new());
    assert!(!root.join(&young).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Past its byte cap, the cache lets go of the bundles used longest ago
/// first, never one a fetch holds; and it is the node's alone (`0700`).
#[cfg(unix)]
#[tokio::test]
async fn the_cache_keeps_to_its_bytes_used_longest_ago_first_and_is_the_nodes_alone() {
    let dir = scratch("lru");
    let root = dir.join(SKILL_CACHE);
    let bundles: Vec<String> = ["c", "d", "e", "f"].iter().map(|x| format!("sha256-{}", x.repeat(64))).collect();
    for (n, name) in bundles.iter().enumerate() {
        std::fs::create_dir_all(root.join(name).join("refs")).unwrap();
        std::fs::write(root.join(name).join("refs/data.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(root.join(name).join(CACHE_MARK), "x").unwrap();
        // c used longest ago, f most lately.
        let at = std::time::SystemTime::now() - Duration::from_secs(3600 * (4 - n as u64));
        std::fs::File::options().write(true).open(root.join(name).join(CACHE_MARK)).unwrap().set_modified(at).unwrap();
    }
    // Room for one and a half of the three not held: the two used longest
    // ago go; the held one is never counted nor let go.
    sweep_cache(&root, CACHE_KEPT, STAGE_KEPT, 1_500, &BTreeSet::from([bundles[0].clone()]));
    let left: Vec<bool> = bundles.iter().map(|name| root.join(name).exists()).collect();
    assert_eq!(left, [true, false, false, true], "held c stays; d and e go; f stays");
    // A bundle fetched makes the cache's folder the node's alone.
    let cache = Cache::new(root.clone());
    let blobs = Blobs::default();
    let md = b"# Mine\n".to_vec();
    blobs.keep(&md);
    cache.ensure(&skill("mine", vec![entry(SKILL_MD, &md, false)]), |req| std::future::ready(blobs.answer(req))).await.unwrap();
    assert_eq!(mode(&root), 0o700);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A look at the node's own skill folders stops once its time is up, with
/// what it found by then.
#[test]
fn the_look_at_the_nodes_own_folders_stops_in_time() {
    let dir = scratch("detect-deadline");
    let (home, data) = (dir.join("home"), dir.join("data"));
    std::fs::create_dir_all(home.join(".claude/skills/one")).unwrap();
    std::fs::write(home.join(".claude/skills/one/SKILL.md"), "x").unwrap();
    let paths = crate::harness_tools::Paths::with_home(&data, home);
    assert!(detect_within(&paths, &pill_proto::wire::Settings::default(), Duration::ZERO).is_empty(), "no time: nothing");
    assert_eq!(detect_within(&paths, &pill_proto::wire::Settings::default(), DETECT_WITHIN).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn row(thread: &str, folder: &Path, parent: Option<&str>, harness: &str) -> crate::store::ThreadRow {
    crate::store::ThreadRow {
        thread: pill_proto::ThreadId::parse(thread).unwrap(),
        chat: format!("chat-{thread}"),
        title: "t".into(),
        harness: harness.into(),
        model: None,
        folder: folder.to_string_lossy().into_owned(),
        parent: parent.map(|p| pill_proto::ThreadId::parse(p).unwrap()),
        token: None,
        merge: String::new(),
        quiet_after_ms: None,
        created_at: 1,
        ask_before: Default::default(),
        effort: None,
        run_auth: None,
    }
}

/// Where a turn's skills land (#S2 P1-2, P2-1, P2-4c): in the thread's own
/// working folder; in a cloud sandbox's workspace (`sandbox_server`) for
/// the thread it was made for; but for a thread that shares its working
/// folder (a member's checkout, the folder of the thread that started it,
/// a sandbox's workspace for a helper) in its own folder of them, read
/// only, and the shared folder is never written in nor pruned: a helper
/// never takes its parent's skills away.
#[cfg(unix)]
#[test]
fn a_turns_skills_land_in_its_own_folder_whenever_its_working_folder_is_shared() {
    let dir = scratch("lay-out-where");
    let paths = crate::harness_tools::Paths::with_home(&dir.join("data"), dir.join("home"));
    let cache = Cache::new(dir.join("data").join(SKILL_CACHE));
    let settings = pill_proto::wire::Settings::default();
    let given = |slug: &str| -> Vec<(ResolvedSkill, Option<PathBuf>)> {
        let at = dir.join("cached").join(slug);
        std::fs::create_dir_all(&at).unwrap();
        let text = format!("# {slug}\n");
        std::fs::write(at.join(SKILL_MD), &text).unwrap();
        vec![(skill(slug, vec![entry(SKILL_MD, text.as_bytes(), false)]), Some(at))]
    };
    let active = PathBuf::from(crate::harness_tools::HUB_SKILL_DIR_DEFAULT);
    let (parent, helper) = ("thr_01JD0000000000000000000001", "thr_01JD0000000000000000000002");
    let parent_folder = paths.data.join("threads").join(parent);
    std::fs::create_dir_all(&parent_folder).unwrap();

    // Its own folder: laid out there.
    let own = row(parent, &parent_folder, None, "mock");
    assert!(lay_out_on_disk(&given("parents"), false, &own, &settings, &paths, false, false, &cache, Some(&[][..]), None).changed);
    assert!(parent_folder.join(&active).join("parents/SKILL.md").is_file());

    // A helper in its parent's folder: in its own folder of them, read only;
    // the parent's are never taken away.
    let help = row(helper, &parent_folder, Some(parent), "mock");
    assert!(shares_folder(&paths, &help, false));
    lay_out_on_disk(&given("helpers"), false, &help, &settings, &paths, false, false, &cache, Some(&[][..]), None);
    let helper_own = crate::harness_tools::hub_skills_own(&paths, helper);
    assert!(helper_own.join(&active).join("helpers/SKILL.md").is_file());
    assert_eq!(mode(&helper_own.join(&active).join("helpers/SKILL.md")), 0o444);
    assert!(parent_folder.join(&active).join("parents/SKILL.md").is_file(), "the parent's stay");
    assert!(!parent_folder.join(&active).join("helpers").exists(), "never in the folder it shares");

    // A member's checkout: the same, nothing written there.
    let members = dir.join("members-checkout");
    std::fs::create_dir_all(&members).unwrap();
    let reader = row("thr_01JD0000000000000000000003", &members, None, "mock");
    lay_out_on_disk(&given("readers"), false, &reader, &settings, &paths, false, false, &cache, Some(&[][..]), None);
    assert!(std::fs::read_dir(&members).unwrap().next().is_none(), "the member's checkout untouched");
    assert!(crate::harness_tools::hub_skills_own(&paths, "thr_01JD0000000000000000000003").join(&active).join("readers/SKILL.md").is_file());

    // A cloud sandbox: the workspace is its thread's, laid out and pruned
    // there; a helper sharing it gets its own folder, and never prunes it.
    let workspace = dir.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    let boxed = row("thr_01JD0000000000000000000004", &workspace, None, "mock");
    lay_out_on_disk(&given("boxed"), false, &boxed, &settings, &paths, true, false, &cache, Some(&[][..]), None);
    assert!(workspace.join(&active).join("boxed/SKILL.md").is_file());
    let boxed_helper = row("thr_01JD0000000000000000000005", &workspace, Some("thr_01JD0000000000000000000004"), "mock");
    lay_out_on_disk(&[], false, &boxed_helper, &settings, &paths, true, false, &cache, Some(&[][..]), None);
    assert!(workspace.join(&active).join("boxed/SKILL.md").is_file(), "a helper given none never prunes the workspace");
    let changed = lay_out_on_disk(&[], false, &boxed, &settings, &paths, true, false, &cache, Some(&[][..]), None);
    assert!(changed.changed && !workspace.join(&active).join("boxed").exists(), "its own thread's next turn, given none, does");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A turn given no skill is passed over only where nothing is left to take
/// away: never after a turn that was given one, nor while anything stands
/// in a place skills may be, whoever put it there and whenever; and never a
/// thread that shares its folder. Where it is passed over, laying out none
/// would change nothing.
#[cfg(unix)]
#[test]
fn a_turn_given_no_skill_is_passed_over_only_where_none_is_left() {
    let dir = scratch("lay-out-none");
    let paths = crate::harness_tools::Paths::with_home(&dir.join("data"), dir.join("home"));
    let cache = Cache::new(dir.join("data").join(SKILL_CACHE));
    let settings = pill_proto::wire::Settings {
        harnesses: vec![pill_proto::wire::HarnessSettings {
            harness: "mock".into(),
            tools: Some(pill_proto::wire::HarnessTools { skills: Some("{home}/skills".into()), project_skills: Some(".mock/skills".into()), mcp: None }),
            ..Default::default()
        }],
        ..Default::default()
    };
    let thread = "thr_01JD0000000000000000000001";
    let folder = paths.data.join("threads").join(thread);
    std::fs::create_dir_all(&folder).unwrap();
    let own = row(thread, &folder, None, "mock");
    let passed = |row: &crate::store::ThreadRow| nothing_to_lay_out(row, &settings, &paths, false, true);
    let lay = |skills: &[(ResolvedSkill, Option<PathBuf>)]| lay_out_on_disk(skills, false, &own, &settings, &paths, false, true, &cache, Some(&[][..]), None);

    // Made a moment ago: nothing there, nothing to do, and doing it anyway
    // changes nothing.
    assert!(passed(&own), "a thread with none ever");
    let before = listing(&folder);
    assert!(!lay(&[]).changed);
    assert_eq!(listing(&folder), before, "laying out none is the same as passing it over");

    // Given one, then none: looked at, and taken away.
    let cached = dir.join("cached/notes");
    std::fs::create_dir_all(&cached).unwrap();
    std::fs::write(cached.join(SKILL_MD), "# notes\n").unwrap();
    assert!(lay(&[(skill("notes", vec![entry(SKILL_MD, b"# notes\n", false)]), Some(cached))]).changed);
    let laid = folder.join(".mock/skills/notes");
    assert!(laid.join(SKILL_MD).is_file());
    assert!(!passed(&own), "one laid out before is never passed over");
    // Nor on another harness, whose own folder of skills is elsewhere.
    assert!(!passed(&row(thread, &folder, None, "other")), "nor once the thread switched harness");
    assert!(lay(&[]).changed && !laid.exists(), "taken away");
    assert!(passed(&own), "and then there is none left");

    // Anything in a place they may be, or that names them, is looked at.
    let record = folder.join(crate::harness_tools::HUB_RECORD);
    std::fs::write(&record, "{}").unwrap();
    assert!(!passed(&own), "a record of some laid out");
    std::fs::remove_file(&record).unwrap();
    let home = paths.write_target("mock", "{home}/skills").unwrap();
    for at in [
        folder.join(crate::harness_tools::HUB_OVERLAYS),
        folder.join(crate::harness_tools::HUB_SKILLS_OWN).join(".agents"),
        folder.join(crate::harness_tools::HUB_SKILL_DIR_DEFAULT).join(".pill-hub-new.1"),
        home.join("linked-before"),
    ] {
        std::fs::create_dir_all(&at).unwrap();
        assert!(!passed(&own), "{}", at.display());
        std::fs::remove_dir(&at).unwrap();
        assert!(passed(&own), "gone again: {}", at.display());
    }
    // A link in the place of one of those folders is never taken for none.
    std::fs::remove_dir_all(folder.join(".mock/skills")).unwrap();
    std::os::unix::fs::symlink(dir.join("nowhere"), folder.join(".mock/skills")).unwrap();
    assert!(!passed(&own), "a link, even to nothing");
    std::fs::remove_file(folder.join(".mock/skills")).unwrap();
    // What the node linked before stays on a hub that keeps no skills:
    // nothing of the home is to be done then.
    std::fs::create_dir_all(home.join("linked-before")).unwrap();
    assert!(nothing_to_lay_out(&own, &settings, &paths, false, false) && !passed(&own));

    // A thread in a folder it shares has one of its own made each turn.
    std::fs::remove_dir_all(&home).unwrap();
    let helper = row("thr_01JD0000000000000000000002", &folder, Some(thread), "mock");
    assert!(passed(&own) && !passed(&helper));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn the_skill_folders_on_a_machine_are_listed_bounded_and_never_changed() {
    let dir = scratch("detect");
    let (home, data) = (dir.join("home"), dir.join("data"));
    let paths = crate::harness_tools::Paths::with_home(&data, home.clone());
    let write = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(home.join(".claude/skills/Review Kit/SKILL.md"), "---\nname: review\n---\n");
    write(home.join(".claude/skills/Review Kit/scripts/run.sh"), "echo 1\n");
    write(home.join(".agents/skills/no-md/README.md"), "nothing\n");
    write(home.join(".claude/skills/.hidden/SKILL.md"), "x");
    write(dir.join("outside/secret/a.txt"), "0123456789");
    // A link inside a skill's folder, out of it: never followed.
    std::os::unix::fs::symlink(dir.join("outside"), home.join(".claude/skills/Review Kit/escape")).unwrap();
    // The node's own entry, a link to a folder of the member's, and a home's
    // link to it: listed once, followed once.
    write(dir.join("mine/kit/SKILL.md"), "# kit\n");
    std::fs::create_dir_all(data.join("skills")).unwrap();
    std::os::unix::fs::symlink(dir.join("mine/kit"), data.join("skills/kit")).unwrap();
    std::fs::create_dir_all(data.join("homes/claude-code/skills")).unwrap();
    std::os::unix::fs::symlink(data.join("skills/kit"), data.join("homes/claude-code/skills/kit")).unwrap();
    let before = listing(&dir);

    let found = detect(&paths, &pill_proto::wire::Settings::default());
    let by: HashMap<&str, &LocalSkillDetected> = found.iter().map(|skill| (skill.slug.as_str(), skill)).collect();
    assert_eq!(found.len(), 3, "{found:?}");
    let review = by["review-kit"];
    assert!(review.has_skill_md && review.path.ends_with(".claude/skills/Review Kit"));
    assert_eq!((review.file_count, review.total_bytes), (2, 21 + 7), "the link out of it is not walked");
    assert!(!by["no-md"].has_skill_md);
    assert!(by["kit"].has_skill_md && by["kit"].file_count == 1);
    assert!(found.iter().all(|skill| !skill.already_on_hub), "the hub's to say");
    assert_eq!(listing(&dir), before, "nothing changed on the disk");
    assert_eq!(slug_of("Hello World!"), Some("hello-world-".into()));
    assert_eq!(slug_of("__"), None);
    assert_eq!(slug_of(&"x".repeat(100)).unwrap().len(), 64);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every path under `dir`, with its size and mode, links not followed.
#[cfg(unix)]
fn listing(dir: &Path) -> Vec<(PathBuf, u64, u32)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).unwrap().flatten() {
            let meta = std::fs::symlink_metadata(entry.path()).unwrap();
            out.push((entry.path(), meta.len(), meta.permissions().mode()));
            if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    out.sort();
    out
}
