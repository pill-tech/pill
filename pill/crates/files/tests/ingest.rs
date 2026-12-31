//! Attachments taken in: the content-addressed layout, the byte cap, links
//! and names that try to lead elsewhere, sniffing and image dimensions.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pill_files::ingest::{class_of, image_dims, ingest, ingest_file, ingest_staged_file, make_media_preview, make_media_preview_with, make_preview, Cancel, MediaPreview, safe_name, sniff, wants_media_preview, IngestError, IngestOptions, MAX_PIXELS, MEDIA_PREVIEW_MOST};
#[cfg(unix)]
use pill_files::ingest::make_preview_using;
use pill_proto::{AttachmentClass, AttachmentId, IdGen};
use sha2::{Digest, Sha256};

// ----------------------------------------------------------------- helpers

/// A folder of its own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pill-ingest-{name}-{}-{}-{nanos}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(std::fs::canonicalize(dir).unwrap())
    }
    fn uploads(&self) -> PathBuf {
        self.0.join("uploads")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn id() -> AttachmentId {
    IdGen::new().id::<AttachmentId>(1_700_000_000_000)
}

fn opts<'a>(uploads: &'a Path, max: u64, name: Option<&'a str>) -> IngestOptions<'a> {
    IngestOptions { uploads, max_bytes: max, declared_mime: None, name, id: id(), runs_at: None, allow_oversized_images: false }
}

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What is left in `<uploads>/.incoming`.
fn incoming(uploads: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(uploads.join(".incoming")) {
        Ok(dir) => dir.map(|e| e.unwrap().path()).collect(),
        Err(_) => vec![],
    }
}

/// Every plain file under `dir`.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(read) = std::fs::read_dir(dir) {
        for e in read {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                out.extend(files_under(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend_from_slice(&13u32.to_be_bytes());
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0, 0xDE, 0xAD, 0xBE, 0xEF]);
    b.extend_from_slice(&[0u8; 64]);
    b
}

fn gif(w: u16, h: u16, version: &[u8; 6]) -> Vec<u8> {
    let mut b = version.to_vec();
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0x3B]);
    b
}

fn jpeg(w: u16, h: u16) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8];
    // APP0 JFIF, then an APP1 that holds bytes looking like a frame header.
    b.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
    b.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    b.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x0A, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00]);
    // DQT, then a fill byte before SOF0.
    b.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x04, 0x00, 0x01]);
    b.extend_from_slice(&[0xFF, 0xFF, 0xC0, 0x00, 0x11, 0x08]);
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    b.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
    b
}

fn riff(kind: &[u8; 4], chunk: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&((4 + 8 + body.len()) as u32).to_le_bytes());
    b.extend_from_slice(kind);
    b.extend_from_slice(chunk);
    b.extend_from_slice(&(body.len() as u32).to_le_bytes());
    b.extend_from_slice(body);
    b
}

fn webp_vp8(w: u16, h: u16) -> Vec<u8> {
    let mut body = vec![0x10, 0x02, 0x00, 0x9D, 0x01, 0x2A];
    body.extend_from_slice(&w.to_le_bytes());
    body.extend_from_slice(&h.to_le_bytes());
    body.extend_from_slice(&[0; 8]);
    riff(b"WEBP", b"VP8 ", &body)
}

fn webp_vp8l(w: u32, h: u32) -> Vec<u8> {
    let mut body = vec![0x2F];
    body.extend_from_slice(&((w - 1) | (h - 1) << 14).to_le_bytes());
    body.extend_from_slice(&[0; 8]);
    riff(b"WEBP", b"VP8L", &body)
}

fn webp_vp8x(w: u32, h: u32) -> Vec<u8> {
    let mut body = vec![0x10, 0, 0, 0];
    body.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
    body.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
    riff(b"WEBP", b"VP8X", &body)
}

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((8 + body.len()) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(body);
    b
}

fn ftyp(major: &[u8; 4], compat: &[&[u8; 4]]) -> Vec<u8> {
    let mut body = major.to_vec();
    body.extend_from_slice(&[0, 0, 0, 0]);
    for c in compat {
        body.extend_from_slice(*c);
    }
    bx(b"ftyp", &body)
}

fn ispe(w: u32, h: u32) -> Vec<u8> {
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&w.to_be_bytes());
    body.extend_from_slice(&h.to_be_bytes());
    bx(b"ispe", &body)
}

/// A HEIF-family file: `ftyp`, then `meta` with a thumbnail's `ispe` before
/// the primary image's.
fn heif(major: &[u8; 4], compat: &[&[u8; 4]], dims: &[(u32, u32)]) -> Vec<u8> {
    let mut ipco_body = bx(b"colr", b"nclx\0\x01\0\x0d\0\x06\x80");
    for (w, h) in dims {
        ipco_body.extend(ispe(*w, *h));
    }
    let iprp = bx(b"iprp", &[bx(b"ipco", &ipco_body), bx(b"ipma", &[0; 8])].concat());
    let mut meta_body = vec![0, 0, 0, 0];
    meta_body.extend(bx(b"hdlr", b"\0\0\0\0\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0"));
    meta_body.extend(bx(b"pitm", &[0, 0, 0, 0, 0, 1]));
    meta_body.extend(iprp);
    let mut b = ftyp(major, compat);
    b.extend(bx(b"meta", &meta_body));
    b.extend(bx(b"mdat", &[0xAB; 32]));
    b
}

fn zip(names: &[&str]) -> Vec<u8> {
    let mut b = vec![];
    for name in names {
        b.extend_from_slice(b"PK\x03\x04");
        b.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        b.extend_from_slice(&[0; 4]); // crc
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&(name.len() as u16).to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(name.as_bytes());
        b.extend_from_slice(b"hi");
    }
    b.extend_from_slice(b"PK\x05\x06");
    b.extend_from_slice(&[0; 18]);
    b
}

/// A reader that hands out a few bytes at a time and is sometimes
/// interrupted.
struct Dribble {
    data: Vec<u8>,
    at: usize,
    calls: usize,
}

impl Read for Dribble {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.calls.is_multiple_of(5) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "again"));
        }
        let n = (self.calls % 7 + 1).min(buf.len()).min(self.data.len() - self.at);
        buf[..n].copy_from_slice(&self.data[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// A reader that never ends, counting what it handed out.
struct Endless {
    given: u64,
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        buf.fill(b'a');
        self.given += buf.len() as u64;
        Ok(buf.len())
    }
}

/// A reader that fails partway.
struct Broken {
    left: usize,
}

impl Read for Broken {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::other("the connection dropped"));
        }
        let n = self.left.min(buf.len());
        buf[..n].fill(b'x');
        self.left -= n;
        Ok(n)
    }
}

// ------------------------------------------------------------------ layout

#[test]
fn a_file_is_stored_under_its_sha_in_two_levels() {
    let s = Scratch::new("layout");
    let up = s.uploads();
    let body = b"hello attachments".to_vec();
    let meta = ingest(&mut body.as_slice(), &opts(&up, 1 << 20, Some("note.txt"))).unwrap();
    let sha = sha_hex(&body);
    assert_eq!(meta.sha256, sha);
    assert_eq!(meta.size, body.len() as u64);
    let root = std::fs::canonicalize(&up).unwrap();
    let want = root.join(&sha[..2]).join(&sha).join("note.txt");
    assert_eq!(PathBuf::from(&meta.path), want);
    assert!(Path::new(&meta.path).is_absolute());
    assert_eq!(std::fs::read(&want).unwrap(), body);
    assert_eq!(meta.name, "note.txt");
    assert_eq!(meta.mime, "text/plain");
    assert_eq!(meta.class, AttachmentClass::Text);
    assert_eq!(meta.declared_mime, None);
    assert_eq!(meta.dims, None);
    assert!(meta.derivatives.is_empty());
    assert!(incoming(&up).is_empty());
}

#[test]
fn sha_matches_the_known_vector() {
    let s = Scratch::new("vector");
    let up = s.uploads();
    let meta = ingest(&mut &b"abc"[..], &opts(&up, 10, None)).unwrap();
    assert_eq!(meta.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(meta.name, "file.txt");
}

#[test]
fn a_large_file_hashes_across_chunks() {
    let s = Scratch::new("chunks");
    let up = s.uploads();
    let body: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let meta = ingest(&mut body.as_slice(), &opts(&up, 1 << 20, Some("blob"))).unwrap();
    assert_eq!(meta.sha256, sha_hex(&body));
    assert_eq!(meta.size, 300_000);
    assert_eq!(std::fs::read(&meta.path).unwrap(), body);
}

#[test]
fn a_reader_that_dribbles_is_streamed_whole() {
    let s = Scratch::new("dribble");
    let up = s.uploads();
    let mut body = png(10, 20);
    body.extend((0..5000u32).map(|i| i as u8));
    let mut reader = Dribble { data: body.clone(), at: 0, calls: 0 };
    let meta = ingest(&mut reader, &opts(&up, 1 << 20, Some("p.png"))).unwrap();
    assert_eq!(meta.sha256, sha_hex(&body));
    assert_eq!(meta.mime, "image/png");
    assert_eq!(meta.dims, Some((10, 20)));
    assert_eq!(std::fs::read(&meta.path).unwrap(), body);
}

#[cfg(unix)]
#[test]
fn files_are_0600_and_folders_0700() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("modes");
    let up = s.uploads().join("deeper");
    let meta = ingest(&mut &b"private"[..], &opts(&up, 100, Some("p.txt"))).unwrap();
    let mode = |p: &Path| std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777;
    let file = PathBuf::from(&meta.path);
    assert_eq!(mode(&file), 0o600);
    let sha_dir = file.parent().unwrap();
    assert_eq!(mode(sha_dir), 0o700);
    assert_eq!(mode(sha_dir.parent().unwrap()), 0o700);
    assert_eq!(mode(&up.join(".incoming")), 0o700);
    assert_eq!(mode(&up), 0o700);
}

#[test]
fn the_same_bytes_and_name_are_kept_once() {
    let s = Scratch::new("dedupe");
    let up = s.uploads();
    let a = ingest(&mut &b"same bytes"[..], &opts(&up, 100, Some("a.txt"))).unwrap();
    let b = ingest(&mut &b"same bytes"[..], &opts(&up, 100, Some("a.txt"))).unwrap();
    assert_eq!(a.path, b.path);
    assert_eq!(a.sha256, b.sha256);
    assert_eq!(files_under(&up).len(), 1);
    assert!(incoming(&up).is_empty());
}

#[test]
fn the_same_bytes_under_another_name_share_the_sha_folder() {
    let s = Scratch::new("twonames");
    let up = s.uploads();
    let a = ingest(&mut &b"same bytes"[..], &opts(&up, 100, Some("a.txt"))).unwrap();
    let b = ingest(&mut &b"same bytes"[..], &opts(&up, 100, Some("b.txt"))).unwrap();
    assert_ne!(a.path, b.path);
    assert_eq!(Path::new(&a.path).parent(), Path::new(&b.path).parent());
    assert_eq!(files_under(&up).len(), 2);
}

#[test]
fn something_else_at_the_final_path_is_not_touched() {
    let s = Scratch::new("occupied");
    let up = s.uploads();
    let body = b"the real bytes";
    let sha = sha_hex(body);
    let dir = up.join(&sha[..2]).join(&sha);
    std::fs::create_dir_all(&dir).unwrap();

    // A different file of another size.
    std::fs::write(dir.join("x.txt"), b"short").unwrap();
    let err = ingest(&mut &body[..], &opts(&up, 100, Some("x.txt"))).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");
    assert_eq!(std::fs::read(dir.join("x.txt")).unwrap(), b"short");

    // A folder.
    std::fs::create_dir(dir.join("d.txt")).unwrap();
    let err = ingest(&mut &body[..], &opts(&up, 100, Some("d.txt"))).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");

    #[cfg(unix)]
    {
        let outside = s.0.join("outside.txt");
        std::fs::write(&outside, b"untouched").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("l.txt")).unwrap();
        let err = ingest(&mut &body[..], &opts(&up, 100, Some("l.txt"))).unwrap_err();
        assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");
        assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    }
    assert!(incoming(&up).is_empty());
}

// --------------------------------------------------------------------- cap

#[test]
fn exactly_the_cap_is_taken_and_one_byte_more_is_not() {
    let s = Scratch::new("cap");
    let up = s.uploads();
    let body = vec![b'z'; 1000];
    let meta = ingest(&mut body.as_slice(), &opts(&up, 1000, Some("z.txt"))).unwrap();
    assert_eq!(meta.size, 1000);

    let over = vec![b'y'; 1001];
    let err = ingest(&mut over.as_slice(), &opts(&up, 1000, Some("y.txt"))).unwrap_err();
    assert_eq!(err, IngestError::TooLarge { max: 1000 });
    assert!(incoming(&up).is_empty());
    assert_eq!(files_under(&up).len(), 1);
}

#[test]
fn an_endless_reader_stops_at_the_cap() {
    let s = Scratch::new("endless");
    let up = s.uploads();
    let mut reader = Endless { given: 0 };
    let max = 200_000;
    let err = ingest(&mut reader, &opts(&up, max, None)).unwrap_err();
    assert_eq!(err, IngestError::TooLarge { max });
    assert!(reader.given <= max + 1, "read {} bytes", reader.given);
    assert!(incoming(&up).is_empty());
    assert!(files_under(&up).is_empty());
}

#[test]
fn a_reader_that_fails_leaves_nothing() {
    let s = Scratch::new("broken");
    let up = s.uploads();
    let err = ingest(&mut Broken { left: 100_000 }, &opts(&up, 1 << 20, None)).unwrap_err();
    assert!(matches!(err, IngestError::Io(ref m) if m.contains("connection dropped")), "{err:?}");
    assert!(incoming(&up).is_empty());
    assert!(files_under(&up).is_empty());
}

#[test]
fn an_empty_file_is_refused() {
    let s = Scratch::new("empty");
    let up = s.uploads();
    assert_eq!(ingest(&mut &b""[..], &opts(&up, 100, Some("e.txt"))).unwrap_err(), IngestError::Empty);
    assert!(incoming(&up).is_empty());
    assert!(files_under(&up).is_empty());
}

// ----------------------------------------------------------- links, names

#[cfg(unix)]
#[test]
fn a_linked_sha_folder_is_refused_and_nothing_is_written_outside() {
    let s = Scratch::new("linkattack");
    let up = s.uploads();
    std::fs::create_dir_all(&up).unwrap();
    let outside = s.0.join("outside");
    std::fs::create_dir(&outside).unwrap();
    let body = b"payload";
    let sha = sha_hex(body);
    std::os::unix::fs::symlink(&outside, up.join(&sha[..2])).unwrap();
    let err = ingest(&mut &body[..], &opts(&up, 100, Some("p.txt"))).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");
    assert!(files_under(&outside).is_empty());
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
    assert!(incoming(&up).is_empty());

    // The second level too.
    std::fs::remove_file(up.join(&sha[..2])).unwrap();
    std::fs::create_dir(up.join(&sha[..2])).unwrap();
    std::os::unix::fs::symlink(&outside, up.join(&sha[..2]).join(&sha)).unwrap();
    let err = ingest(&mut &body[..], &opts(&up, 100, Some("p.txt"))).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn a_linked_incoming_folder_is_refused() {
    let s = Scratch::new("linkincoming");
    let up = s.uploads();
    std::fs::create_dir_all(&up).unwrap();
    let outside = s.0.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, up.join(".incoming")).unwrap();
    let err = ingest(&mut &b"x"[..], &opts(&up, 100, None)).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
}

#[test]
fn names_cannot_lead_out_of_the_sha_folder() {
    let s = Scratch::new("traversal");
    let up = s.uploads();
    let root = {
        std::fs::create_dir_all(&up).unwrap();
        std::fs::canonicalize(&up).unwrap()
    };
    let cases: &[(&str, &str)] = &[
        ("../../etc/passwd", "passwd"),
        ("..\\..\\x", "x"),
        ("a/b/../c", "c"),
        ("..", "file.txt"),
        ("/", "file.txt"),
        ("a\0b\nc.txt", "abc.txt"),
        ("\u{0}\u{1}\u{7f}", "file.txt"),
    ];
    for (i, (name, want)) in cases.iter().enumerate() {
        let body = format!("body {i}");
        let meta = ingest(&mut body.as_bytes(), &opts(&up, 100, Some(name))).unwrap();
        assert_eq!(meta.name, *want, "{name:?}");
        let path = PathBuf::from(&meta.path);
        assert_eq!(path.parent().unwrap(), root.join(&meta.sha256[..2]).join(&meta.sha256), "{name:?}");
        assert_eq!(path.file_name().unwrap().to_str().unwrap(), *want);
    }
    let long = format!("{}.pdf", "ü".repeat(400));
    let meta = ingest(&mut &b"%PDF-1.7\n"[..], &opts(&up, 100, Some(&long))).unwrap();
    assert!(meta.name.len() <= 120);
    assert!(meta.name.ends_with(".pdf"));
    assert_eq!(safe_name(Some("照片 (1).HEIC"), "image/heic"), "照片 (1).HEIC");
}

#[cfg(unix)]
#[test]
fn ingest_file_refuses_links_folders_and_pipes() {
    let s = Scratch::new("sources");
    let up = s.uploads();
    let real = s.0.join("real.txt");
    std::fs::write(&real, b"real file").unwrap();
    let meta = ingest_file(&real, &opts(&up, 100, Some("real.txt"))).unwrap();
    assert_eq!(meta.sha256, sha_hex(b"real file"));

    let link = s.0.join("link.txt");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let err = ingest_file(&link, &opts(&up, 100, Some("link.txt"))).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");

    let dir = s.0.join("dir");
    std::fs::create_dir(&dir).unwrap();
    let err = ingest_file(&dir, &opts(&up, 100, None)).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");

    // A pipe with no writer: refused at once, not waited on.
    let fifo = s.0.join("fifo");
    let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let err = ingest_file(&fifo, &opts(&up, 100, None)).unwrap_err();
    assert!(matches!(err, IngestError::Unsafe(_)), "{err:?}");

    let big = s.0.join("big.bin");
    std::fs::write(&big, vec![1u8; 101]).unwrap();
    assert_eq!(ingest_file(&big, &opts(&up, 100, None)).unwrap_err(), IngestError::TooLarge { max: 100 });
    assert!(incoming(&up).is_empty());
}

// -------------------------------------------------------- sniffing, dims

#[test]
fn the_declared_type_is_kept_but_not_trusted() {
    let s = Scratch::new("declared");
    let up = s.uploads();
    let mut o = opts(&up, 1 << 20, Some("report.pdf"));
    o.declared_mime = Some("application/pdf");
    let meta = ingest(&mut png(64, 48).as_slice(), &o).unwrap();
    assert_eq!(meta.mime, "image/png");
    assert_eq!(meta.declared_mime.as_deref(), Some("application/pdf"));
    assert_eq!(meta.class, AttachmentClass::Image);
    assert_eq!(meta.dims, Some((64, 48)));
    assert_eq!(meta.name, "report.pdf");
}

#[test]
fn ids_and_places_are_carried() {
    let s = Scratch::new("carried");
    let up = s.uploads();
    let place = pill_proto::RunsAt::Place(IdGen::new().id(1_700_000_000_000));
    let mut o = opts(&up, 100, None);
    o.runs_at = Some(place.clone());
    let want = o.id.clone();
    let meta = ingest(&mut &b"x"[..], &o).unwrap();
    assert_eq!(meta.id, want);
    assert_eq!(meta.runs_at, Some(place));
}

#[test]
fn every_format_is_sniffed_and_classed() {
    let mut tar = vec![0u8; 1024];
    tar[..5].copy_from_slice(b"a.txt");
    tar[257..263].copy_from_slice(b"ustar\0");
    let mut wav = riff(b"WAVE", b"fmt ", &[0; 16]);
    wav.extend_from_slice(b"data\0\0\0\0");
    let mut bmp = b"BM".to_vec();
    bmp.extend_from_slice(&[0; 12]);
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&7i32.to_le_bytes());
    bmp.extend_from_slice(&9i32.to_le_bytes());
    let mut stl_bin = vec![0u8; 84];
    stl_bin[80] = 1;
    stl_bin.extend_from_slice(&[0u8; 50]);

    use AttachmentClass::*;
    let cases: Vec<(Vec<u8>, Option<&str>, &str, AttachmentClass)> = vec![
        (png(1, 1), None, "image/png", Image),
        (jpeg(1, 1), None, "image/jpeg", Image),
        (gif(1, 1, b"GIF87a"), None, "image/gif", Image),
        (gif(1, 1, b"GIF89a"), None, "image/gif", Image),
        (webp_vp8(1, 1), None, "image/webp", Image),
        (bmp, None, "image/bmp", Image),
        (b"II*\0\x08\0\0\0\0\0".to_vec(), None, "image/tiff", Image),
        (b"MM\0*\0\0\0\x08\0\0".to_vec(), None, "image/tiff", Image),
        (heif(b"heic", &[b"mif1", b"heic"], &[(1, 1)]), None, "image/heic", Image),
        (heif(b"mif1", &[b"mif1", b"heic"], &[(1, 1)]), None, "image/heif", Image),
        (heif(b"avif", &[b"mif1", b"miaf"], &[(1, 1)]), None, "image/avif", Image),
        (heif(b"mif1", &[b"mif1", b"avif", b"miaf"], &[(1, 1)]), None, "image/avif", Image),
        (ftyp(b"qt  ", &[b"qt  "]), None, "video/quicktime", Video),
        (ftyp(b"M4A ", &[b"M4A ", b"mp42", b"isom"]), None, "audio/mp4", Audio),
        (ftyp(b"isom", &[b"isom", b"iso2", b"avc1", b"mp41"]), None, "video/mp4", Video),
        (ftyp(b"mp42", &[b"mp42", b"isom"]), None, "video/mp4", Video),
        (ftyp(b"3gp4", &[b"3gp4"]), None, "video/3gpp", Video),
        (b"caff\0\x01\0\0desc".to_vec(), None, "audio/x-caf", Audio),
        (b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(), None, "application/pdf", Pdf),
        (zip(&["[Content_Types].xml", "_rels/.rels", "word/document.xml"]), Some("a.docx"), "application/vnd.openxmlformats-officedocument.wordprocessingml.document", Binary),
        (zip(&["[Content_Types].xml", "xl/workbook.xml"]), None, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", Binary),
        (zip(&["[Content_Types].xml", "ppt/presentation.xml"]), None, "application/vnd.openxmlformats-officedocument.presentationml.presentation", Binary),
        (zip(&["scene.usdc", "tex.png"]), Some("scene.usdz"), "model/vnd.usdz+zip", Model3d),
        (zip(&["model.bin"]), Some("x.usdz"), "model/vnd.usdz+zip", Model3d),
        (zip(&["a.txt", "word/x"]), None, "application/zip", Archive),
        (b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec(), None, "application/zip", Archive),
        (vec![0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0], None, "application/gzip", Archive),
        (b"7z\xBC\xAF\x27\x1C\0\x04".to_vec(), None, "application/x-7z-compressed", Archive),
        (b"Rar!\x1A\x07\x01\x00".to_vec(), None, "application/vnd.rar", Archive),
        (tar, None, "application/x-tar", Archive),
        (b"glTF\x02\0\0\0\x10\0\0\0".to_vec(), None, "model/gltf-binary", Model3d),
        (br#"{"asset":{"version":"2.0"},"scenes":[]}"#.to_vec(), Some("m.gltf"), "model/gltf+json", Model3d),
        (b"solid cube\n facet normal 0 0 1\n".to_vec(), None, "model/stl", Model3d),
        (stl_bin, Some("part.STL"), "model/stl", Model3d),
        (b"# obj\nv 0 0 0\nf 1 1 1\n".to_vec(), Some("m.obj"), "model/obj", Model3d),
        (b"OggS\0\x02\0\0".to_vec(), None, "audio/ogg", Audio),
        (b"ID3\x04\0\0\0\0\0\x10".to_vec(), None, "audio/mpeg", Audio),
        (vec![0xFF, 0xFB, 0x90, 0x64, 0, 0], None, "audio/mpeg", Audio),
        (wav, None, "audio/wav", Audio),
        (b"fLaC\0\0\0\x22".to_vec(), None, "audio/flac", Audio),
        (b"#!AMR\n\x3C".to_vec(), None, "audio/amr", Audio),
        (b"plain words\n".to_vec(), None, "text/plain", Text),
        (b"# Title\n".to_vec(), Some("readme.md"), "text/markdown", Text),
        (b"a,b\n1,2\n".to_vec(), Some("t.csv"), "text/csv", Text),
        (b"{\"a\": 1}".to_vec(), Some("d.json"), "application/json", Text),
        (b"<!doctype html><p>hi".to_vec(), Some("p.html"), "text/html", Text),
        (b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(), Some("i.svg"), "image/svg+xml", Text),
        (vec![0x00, 0x01, 0x02, 0xFE, 0x80], None, "application/octet-stream", Binary),
        (vec![0x00, 0x01, 0x02, 0xFE, 0x80], Some("x.png"), "application/octet-stream", Binary),
    ];
    for (bytes, name, mime, class) in cases {
        assert_eq!(sniff(&bytes, name), mime, "{name:?} {:02x?}", &bytes[..bytes.len().min(16)]);
        assert_eq!(class_of(mime), class, "{mime}");
    }
}

#[test]
fn heic_avif_and_heif_are_never_confused() {
    assert_eq!(sniff(&heif(b"heic", &[b"mif1", b"heic"], &[(1, 1)]), None), "image/heic");
    assert_eq!(sniff(&heif(b"avif", &[b"mif1", b"heic"], &[(1, 1)]), None), "image/avif");
    assert_eq!(sniff(&heif(b"heic", &[b"avif"], &[(1, 1)]), None), "image/heic");
    assert_eq!(sniff(&heif(b"mif1", &[b"avif"], &[(1, 1)]), None), "image/avif");
    assert_eq!(sniff(&heif(b"mif1", &[b"mif1"], &[(1, 1)]), None), "image/heif");
    assert_eq!(sniff(&heif(b"msf1", &[b"avis"], &[(1, 1)]), None), "image/avif");
    // The name never decides it.
    assert_eq!(sniff(&heif(b"avif", &[], &[(1, 1)]), Some("IMG_1.HEIC")), "image/avif");
    assert_eq!(sniff(&heif(b"heic", &[], &[(1, 1)]), Some("x.avif")), "image/heic");
}

#[test]
fn dimensions_come_from_headers() {
    assert_eq!(image_dims(&png(4032, 3024), "image/png"), Some((4032, 3024)));
    assert_eq!(image_dims(&gif(320, 200, b"GIF89a"), "image/gif"), Some((320, 200)));
    assert_eq!(image_dims(&jpeg(1920, 1080), "image/jpeg"), Some((1920, 1080)));
    assert_eq!(image_dims(&webp_vp8(800, 600), "image/webp"), Some((800, 600)));
    assert_eq!(image_dims(&webp_vp8l(16383, 2), "image/webp"), Some((16383, 2)));
    assert_eq!(image_dims(&webp_vp8x(5000, 7000), "image/webp"), Some((5000, 7000)));
    assert_eq!(image_dims(&heif(b"heic", &[b"mif1"], &[(320, 240), (4032, 3024)]), "image/heic"), Some((4032, 3024)));
    assert_eq!(image_dims(&heif(b"avif", &[b"mif1"], &[(1920, 1080), (96, 54)]), "image/avif"), Some((1920, 1080)));
    assert_eq!(image_dims(&heif(b"heic", &[], &[]), "image/heic"), None);
    // Cut short anywhere, nothing panics.
    for bytes in [png(5, 5), jpeg(5, 5), webp_vp8(5, 5), webp_vp8l(5, 5), webp_vp8x(5, 5), heif(b"heic", &[], &[(5, 5)])] {
        let mime = sniff(&bytes, None);
        for cut in 0..bytes.len() {
            let _ = image_dims(&bytes[..cut], mime);
        }
    }
}

#[test]
fn an_image_over_100_megapixels_is_not_kept() {
    let s = Scratch::new("pixels");
    let up = s.uploads();
    let err = ingest(&mut png(20_000, 10_000).as_slice(), &opts(&up, 1 << 20, Some("huge.png"))).unwrap_err();
    assert_eq!(err, IngestError::TooManyPixels { width: 20_000, height: 10_000 });
    let err = ingest(&mut heif(b"heic", &[b"mif1"], &[(12_000, 9_000)]).as_slice(), &opts(&up, 1 << 20, None)).unwrap_err();
    assert_eq!(err, IngestError::TooManyPixels { width: 12_000, height: 9_000 });
    assert!(files_under(&up).is_empty());
    assert!(incoming(&up).is_empty());
    // Exactly the limit is fine.
    const { assert!(10_000u64 * 10_000 <= MAX_PIXELS) };
    assert!(ingest(&mut png(10_000, 10_000).as_slice(), &opts(&up, 1 << 20, Some("edge.png"))).is_ok());
}

/// The owner's own files are held to no limit of the hub's: an image past
/// 100 megapixels is kept, as a plain file with no size (so no preview is
/// made of it and no model is given it as a picture).
#[test]
fn an_owners_image_over_100_megapixels_is_kept_as_a_plain_file() {
    let s = Scratch::new("pixels-owner");
    let up = s.uploads();
    let mut owners = opts(&up, u64::MAX, Some("map.png"));
    owners.allow_oversized_images = true;
    let kept = ingest(&mut png(20_000, 10_000).as_slice(), &owners).unwrap();
    assert_eq!((kept.mime.as_str(), kept.class, kept.dims), ("image/png", AttachmentClass::Binary, None));
    assert!(Path::new(&kept.path).is_file());
    assert!(make_preview(&kept, &up).is_none(), "no preview of it");
    // Under the limit, a picture as ever.
    let small = ingest(&mut png(10, 10).as_slice(), &owners).unwrap();
    assert_eq!((small.class, small.dims), (AttachmentClass::Image, Some((10, 10))));
}

/// A file put together under the uploads folder is moved into place, never
/// copied: read once to hash and sniff, its staged name gone after, and
/// the same bytes kept once.
#[test]
fn a_staged_file_is_moved_into_place_not_copied() {
    let s = Scratch::new("staged");
    let up = s.uploads();
    let staging = up.join(".staging");
    std::fs::create_dir_all(&staging).unwrap();
    let bytes: Vec<u8> = b"%PDF-1.4\n".iter().copied().chain((0..(3u32 << 20)).map(|n| (n % 239) as u8)).collect();
    let part = staging.join("up-1.part");
    std::fs::write(&part, &bytes).unwrap();
    let kept = ingest_staged_file(&part, &opts(&up, u64::MAX, Some("report.pdf"))).unwrap();
    assert_eq!((kept.mime.as_str(), kept.size, kept.sha256.clone()), ("application/pdf", bytes.len() as u64, sha_hex(&bytes)));
    assert_eq!(std::fs::read(&kept.path).unwrap(), bytes);
    assert!(!part.exists(), "its staged name is let go");
    assert!(incoming(&up).is_empty(), "never copied through .incoming");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(&kept.path).unwrap().nlink(), 1, "one name: moved, not copied");
    }
    // The same bytes again: kept once, the staged copy let go.
    std::fs::write(&part, &bytes).unwrap();
    let again = ingest_staged_file(&part, &opts(&up, u64::MAX, Some("report.pdf"))).unwrap();
    assert_eq!(again.path, kept.path);
    assert!(!part.exists());
    // Empty, past the most, or outside the uploads folder: refused, and the
    // staged file let go all the same (never one outside it).
    std::fs::write(&part, b"").unwrap();
    assert_eq!(ingest_staged_file(&part, &opts(&up, u64::MAX, None)).unwrap_err(), IngestError::Empty);
    assert!(!part.exists());
    std::fs::write(&part, b"too long").unwrap();
    assert_eq!(ingest_staged_file(&part, &opts(&up, 3, None)).unwrap_err(), IngestError::TooLarge { max: 3 });
    let outside = s.0.join("elsewhere.part");
    std::fs::write(&outside, b"not under uploads").unwrap();
    assert!(matches!(ingest_staged_file(&outside, &opts(&up, u64::MAX, None)), Err(IngestError::Unsafe(_))));
    assert!(outside.exists(), "a file outside the uploads folder is never let go");
}

#[test]
fn a_random_stream_is_stored_and_never_panics() {
    let s = Scratch::new("random");
    let up = s.uploads();
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for round in 0..40 {
        let len = 1 + (round * 977) % 6000;
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        match ingest(&mut bytes.as_slice(), &opts(&up, 1 << 20, Some("r.bin"))) {
            Ok(meta) => assert_eq!(meta.sha256, sha_hex(&bytes)),
            Err(IngestError::TooManyPixels { .. }) => {}
            Err(e) => panic!("{e}"),
        }
    }
    assert!(incoming(&up).is_empty());
}

// ----------------------------------------------------------------- preview

/// A real PNG (grayscale, stored deflate blocks), so a converter can read it.
fn real_png(w: u32, h: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(body);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    }
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend((0..w).map(|x| ((x + y) % 256) as u8));
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn converter_present() -> bool {
    Path::new("/usr/bin/sips").is_file()
        || std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join("magick").is_file())
        || ["/opt/homebrew/bin/magick", "/usr/local/bin/magick"].iter().any(|p| Path::new(p).is_file())
}

#[test]
fn small_and_non_images_get_no_preview() {
    let s = Scratch::new("nopreview");
    let up = s.uploads();
    let small = ingest(&mut png(100, 100).as_slice(), &opts(&up, 1 << 20, Some("s.png"))).unwrap();
    assert_eq!(make_preview(&small, &up), None);
    let text = ingest(&mut &b"words"[..], &opts(&up, 100, None)).unwrap();
    assert_eq!(make_preview(&text, &up), None);
    // A HEIC whose size could not be read is not handed to a converter.
    let mut odd = ingest(&mut heif(b"heic", &[], &[]).as_slice(), &opts(&up, 1 << 20, None)).unwrap();
    assert_eq!(odd.dims, None);
    assert_eq!(make_preview(&odd, &up), None);
    // Nor is anything claiming more than the pixel limit.
    odd.dims = Some((20_000, 20_000));
    assert_eq!(make_preview(&odd, &up), None);
}

#[test]
fn a_large_image_gets_a_jpeg_preview_when_a_converter_is_present() {
    if !converter_present() {
        eprintln!("no image converter here; skipped");
        return;
    }
    let s = Scratch::new("preview");
    let up = s.uploads();
    let meta = ingest(&mut real_png(2400, 60).as_slice(), &opts(&up, 1 << 22, Some("wide.png"))).unwrap();
    assert_eq!(meta.dims, Some((2400, 60)));
    let Some(preview) = make_preview(&meta, &up) else {
        eprintln!("the converter could not read the test image; skipped");
        return;
    };
    assert_eq!(preview.purpose, "preview");
    assert_eq!(preview.mime, "image/jpeg");
    let bytes = std::fs::read(&preview.path).unwrap();
    assert_eq!(bytes.len() as u64, preview.size);
    assert_eq!(sha_hex(&bytes), preview.sha256);
    assert_eq!(sniff(&bytes, None), "image/jpeg");
    let (w, h) = image_dims(&bytes, "image/jpeg").unwrap();
    assert!(w.max(h) <= 2000, "{w}x{h}");
    let root = std::fs::canonicalize(&up).unwrap();
    assert_eq!(PathBuf::from(&preview.path), root.join(&preview.sha256[..2]).join(&preview.sha256).join("wide-preview.jpg"));
    assert!(incoming(&up).is_empty());
}

// ------------------------------------------------ HEIF primary item, real files

/// A HEIF file whose `ipma` ties item 1 (the primary, per `pitm`) to the
/// `ispe` at `primary` (0-based among `dims`), as a grid image's is.
fn heif_with_primary(dims: &[(u32, u32)], primary: usize, wide: bool) -> Vec<u8> {
    let mut ipco_body = bx(b"colr", b"nclx\0\x01\0\x0d\0\x06\x80");
    for (w, h) in dims {
        ipco_body.extend(ispe(*w, *h));
    }
    // Property indices are 1-based; colr is 1, the ispes follow.
    let index = (primary + 2) as u16;
    let mut ipma = vec![0, 0, 0, u8::from(wide)];
    ipma.extend_from_slice(&2u32.to_be_bytes());
    // Item 2, a tile, tied to the first ispe.
    ipma.extend_from_slice(&2u16.to_be_bytes());
    ipma.push(1);
    if wide {
        ipma.extend_from_slice(&2u16.to_be_bytes());
    } else {
        ipma.push(2);
    }
    ipma.extend_from_slice(&1u16.to_be_bytes());
    ipma.push(2);
    if wide {
        ipma.extend_from_slice(&0x8001u16.to_be_bytes());
        ipma.extend_from_slice(&index.to_be_bytes());
    } else {
        ipma.push(0x81);
        ipma.push(index as u8);
    }
    let iprp = bx(b"iprp", &[bx(b"ipco", &ipco_body), bx(b"ipma", &ipma)].concat());
    let mut meta_body = vec![0, 0, 0, 0];
    meta_body.extend(bx(b"hdlr", b"\0\0\0\0\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0"));
    meta_body.extend(bx(b"pitm", &[0, 0, 0, 0, 0, 1]));
    meta_body.extend(iprp);
    let mut b = ftyp(b"heic", &[b"mif1", b"heic"]);
    b.extend(bx(b"meta", &meta_body));
    b
}

#[test]
fn the_primary_items_size_wins_over_a_larger_tile() {
    for wide in [false, true] {
        let b = heif_with_primary(&[(512, 512), (2400, 60)], 1, wide);
        assert_eq!(sniff(&b, None), "image/heic");
        assert_eq!(image_dims(&b, "image/heic"), Some((2400, 60)), "wide={wide}");
        let b = heif_with_primary(&[(4032, 3024), (512, 512)], 0, wide);
        assert_eq!(image_dims(&b, "image/heic"), Some((4032, 3024)), "wide={wide}");
    }
}

#[test]
fn real_heic_and_avif_files_are_read() {
    // Built into the test, so it runs where the source tree is not (a
    // test binary run on another machine).
    // Written by macOS `sips`: a grid of 512x512 tiles.
    let heic = include_bytes!("fixtures/grid-2400x60.heic").to_vec();
    assert_eq!(sniff(&heic, Some("x.jpg")), "image/heic");
    assert_eq!(image_dims(&heic, "image/heic"), Some((2400, 60)));
    // Written by ImageMagick (libheif).
    let avif = include_bytes!("fixtures/2400x60.avif").to_vec();
    assert_eq!(sniff(&avif, Some("x.heic")), "image/avif");
    assert_eq!(image_dims(&avif, "image/avif"), Some((2400, 60)));

    let s = Scratch::new("realheic");
    let up = s.uploads();
    let fixture = s.0.join("grid-2400x60.heic");
    std::fs::write(&fixture, &heic).unwrap();
    let meta = ingest_file(&fixture, &opts(&up, 1 << 20, Some("IMG_0001.HEIC"))).unwrap();
    assert_eq!(meta.mime, "image/heic");
    assert_eq!(meta.class, AttachmentClass::Image);
    assert_eq!(meta.dims, Some((2400, 60)));
    if Path::new("/usr/bin/sips").is_file() {
        let preview = make_preview(&meta, &up).expect("sips converts HEIC");
        let bytes = std::fs::read(&preview.path).unwrap();
        assert_eq!(image_dims(&bytes, "image/jpeg"), Some((2000, 50)));
        assert!(preview.path.ends_with("IMG_0001-preview.jpg"));
    }
}

/// The converters a machine may have, by the names they are looked for.
#[cfg(unix)]
const CONVERTERS: [&str; 4] = ["magick", "convert", "heif-convert", "ffmpeg"];

/// `heic`'s preview made on a machine whose own converters are `own` (by
/// name; any other fails), the hub's FFmpeg at `hubs`: its size in pixels.
/// Made in a process of its own, since they are looked for on its `PATH`.
#[cfg(unix)]
fn preview_on_a_machine(s: &Scratch, heic: &[u8], own: &[(&str, String)], hubs: &Path) -> Option<(u32, u32)> {
    let bin = s.0.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for name in CONVERTERS {
        let body = own.iter().find(|(own, _)| *own == name).map_or("#!/bin/sh\nexit 1\n", |(_, body)| body);
        script(&bin.join(name), body);
    }
    let photo = s.0.join("IMG_0001.heic");
    std::fs::write(&photo, heic).unwrap();
    let said = s.0.join("said");
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_preview_made_in_a_process_of_its_own", "--ignored"])
        .env("PATH", &bin)
        .env("PILL_TEST_PREVIEW_OF", &photo)
        .env("PILL_TEST_PREVIEW_HUBS", hubs)
        .env("PILL_TEST_PREVIEW_SAID", &said)
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
    let bytes = std::fs::read(&said).ok()?;
    image_dims(&bytes, "image/jpeg")
}

#[cfg(unix)]
fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The other side of [`preview_on_a_machine`]; nothing by itself.
#[cfg(unix)]
#[test]
#[ignore = "run by the tests of a machine's converters, in a process of its own"]
fn a_preview_made_in_a_process_of_its_own() {
    let given = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (Some(photo), Some(hubs), Some(said)) = (given("PILL_TEST_PREVIEW_OF"), given("PILL_TEST_PREVIEW_HUBS"), given("PILL_TEST_PREVIEW_SAID")) else { return };
    let up = photo.with_file_name("uploads");
    let meta = ingest_file(&photo, &opts(&up, 8 << 20, None)).unwrap();
    if let Some(preview) = make_preview_using(&meta, &up, &|name| (name == "ffmpeg").then(|| hubs.clone())) {
        assert_eq!((preview.purpose.as_str(), preview.mime.as_str()), ("preview", "image/jpeg"));
        std::fs::copy(&preview.path, &said).unwrap();
    }
}

/// A script that writes `picture` where FFmpeg is told to.
#[cfg(unix)]
fn writes(s: &Scratch, name: &str, picture: Vec<u8>) -> String {
    let from = s.0.join(name);
    std::fs::write(&from, picture).unwrap();
    format!("for a; do last=$a; done\nexec /bin/cp '{}' \"${{last#file:}}\"\n", from.display())
}

/// Ubuntu 24.04's FFmpeg 6.1 makes an iPhone picture its first tile: the
/// hub's own, which will not scale the tiles as it reads them, is tried
/// after it, and makes the whole picture.
#[cfg(unix)]
#[test]
fn a_machines_ffmpeg_that_makes_a_tile_never_hides_the_hubs() {
    let photo = heif(b"heic", &[b"mif1", b"heic"], &[(1320, 2868)]);
    for (name, own) in [("tile", Some(jpeg(512, 512))), ("fails", None)] {
        let s = Scratch::new(name);
        let own = own.map(|tile| ("ffmpeg", format!("#!/bin/sh\n{}", writes(&s, "tile.src", tile))));
        let (full, small) = (writes(&s, "full.src", jpeg(1320, 2868)), writes(&s, "small.src", jpeg(921, 2000)));
        let hubs = s.0.join("hubs-ffmpeg");
        script(&hubs, &format!("#!/bin/sh\ncase \"$*\" in\n*'-f mov '*' -vf '*) exit 234;;\n*'-f mov '*) {full};;\nesac\n{small}"));
        assert_eq!(preview_on_a_machine(&s, &photo, own.as_slice(), &hubs), Some((921, 2000)), "{name}");
    }
}

/// The hub's pinned FFmpeg itself (`PILL_PINNED_FFMPEG`), on a real grid of
/// tiles, after a machine's that makes a tile and one that fails.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs the pinned FFmpeg: run with PILL_PINNED_FFMPEG"]
fn the_pinned_ffmpeg_makes_a_real_tiled_heic_whole() {
    let pinned = std::env::var_os("PILL_PINNED_FFMPEG").map(PathBuf::from).expect("PILL_PINNED_FFMPEG");
    let photo = include_bytes!("fixtures/grid-2400x60.heic");
    for (name, own) in [("real-tile", Some(jpeg(512, 60))), ("real-fails", None)] {
        let s = Scratch::new(name);
        let own = own.map(|tile| ("ffmpeg", format!("#!/bin/sh\n{}", writes(&s, "tile.src", tile))));
        assert_eq!(preview_on_a_machine(&s, photo, own.as_slice(), &pinned), Some((2000, 50)), "{name}");
    }
}

// --------------------------------------------------- MM-3 media previews

/// Where this machine's FFmpeg and FFprobe are, if it has both. With
/// `PILL_REQUIRE_FFMPEG` set (the verifying job), their absence fails the
/// test rather than skipping it.
fn ffmpeg_here() -> Option<(PathBuf, PathBuf)> {
    let find = |name: &str| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .chain(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from))
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    };
    let found = find("ffmpeg").zip(find("ffprobe"));
    assert!(found.is_some() || std::env::var_os("PILL_REQUIRE_FFMPEG").is_none(), "PILL_REQUIRE_FFMPEG is set but there is no ffmpeg and ffprobe here");
    found
}

/// A test source FFmpeg makes itself (`lavfi`), written as `name`; with
/// `piped`, written to a pipe as a browser's recorder writes it (so its
/// container says no length).
fn synthesized(ffmpeg: &Path, dir: &Path, name: &str, args: &[&str], piped: bool) -> Option<PathBuf> {
    let out = dir.join(name);
    let mut c = std::process::Command::new(ffmpeg);
    c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]).args(args);
    let ok = if piped {
        c.arg("pipe:1").stdout(std::fs::File::create(&out).unwrap()).status()
    } else {
        c.arg(&out).status()
    }
    .is_ok_and(|s| s.success());
    let made = ok.then_some(out);
    assert!(made.is_some() || std::env::var_os("PILL_REQUIRE_FFMPEG").is_none(), "this ffmpeg could not make {name}");
    made
}

fn seconds_of(ffprobe: &Path, path: &str) -> f64 {
    let said = std::process::Command::new(ffprobe).args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"]).arg(path).output().unwrap();
    String::from_utf8_lossy(&said.stdout).trim().parse().unwrap()
}

/// MM-3 end to end, with a real FFmpeg where this machine has one: a
/// phone's clip (a MOV larger than any model takes inline) and a
/// recording of a type not every model takes are each kept a smaller copy
/// of the whole of it, of a type every model that watches or hears takes,
/// within the ceiling; and routed as that copy where the original does not
/// fit. A picture is never made one.
#[test]
fn a_large_clip_and_an_unusual_recording_get_smaller_whole_copies_when_ffmpeg_is_present() {
    let Some((ffmpeg, ffprobe)) = ffmpeg_here() else {
        eprintln!("no ffmpeg and ffprobe here; skipped");
        return;
    };
    let s = Scratch::new("media");
    let up = s.uploads();
    // Four seconds of noise (it does not compress) with a tone: a MOV of
    // well over the ceiling.
    let Some(mov) = synthesized(&ffmpeg, &s.0, "IMG_2001.mov", &["-f", "lavfi", "-i", "nullsrc=s=640x360:d=4,geq=random(1)*255:128:128", "-f", "lavfi", "-i", "sine=frequency=440:duration=4", "-c:v", "mpeg4", "-q:v", "1", "-c:a", "aac", "-shortest", "-f", "mov"], false) else { return };
    let size = std::fs::metadata(&mov).unwrap().len();
    assert!(size > MEDIA_PREVIEW_MOST, "the test clip is past the ceiling: {size}");
    let clip = ingest_file(&mov, &opts(&up, 1 << 30, Some("IMG_2001.mov"))).unwrap();
    assert_eq!((clip.mime.as_str(), clip.class), ("video/quicktime", AttachmentClass::Video));
    assert!(wants_media_preview(&clip));
    assert_eq!(make_preview(&clip, &up), None, "a picture's preview is never a clip's");
    let made = make_media_preview(&clip, &up).made().expect("a smaller copy of the clip");
    eprintln!("clip {size} bytes -> copy {} bytes", made.size);
    assert_eq!((made.purpose.as_str(), made.mime.as_str()), ("preview", "video/mp4"));
    assert!(made.size <= MEDIA_PREVIEW_MOST && made.size < size, "{} of {size}", made.size);
    assert!(made.path.ends_with("IMG_2001-preview.mp4"), "{}", made.path);
    assert!(seconds_of(&ffprobe, &made.path) >= 3.5, "the whole clip");

    // Routed: the original does not fit a model that takes 10 MiB of MP4;
    // its copy does.
    let mut with_copy = clip.clone();
    with_copy.derivatives.push(made.clone());
    let input = pill_proto::ModelInput { video: Some(pill_proto::MediaIn { mimes: vec!["video/mp4".into()], max_bytes: 10 << 20 }), ..Default::default() };
    assert_eq!(pill_proto::route_attachment(&with_copy, &input, 0), pill_proto::AttachmentRoute::Native { path: made.path.clone(), mime: "video/mp4".into() });

    // A FLAC recording: not every model hears one; its copy is an MP3.
    let Some(flac) = synthesized(&ffmpeg, &s.0, "memo.flac", &["-f", "lavfi", "-i", "sine=frequency=330:duration=20", "-c:a", "flac", "-f", "flac"], false) else { return };
    let memo = ingest_file(&flac, &opts(&up, 1 << 30, Some("memo.flac"))).unwrap();
    assert_eq!((memo.mime.as_str(), memo.class), ("audio/flac", AttachmentClass::Audio));
    let copy = make_media_preview(&memo, &up).made().expect("a copy of the recording");
    assert_eq!(copy.mime, "audio/mpeg");
    assert!(copy.size <= MEDIA_PREVIEW_MOST);
    // A FLAC with its cover (a PNG, an attached picture): FFprobe opens
    // the cover's decoder too, and the recording is copied all the same.
    let Some(cover) = synthesized(&ffmpeg, &s.0, "cover.png", &["-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", "-f", "image2"], false) else { return };
    let cover = cover.display().to_string();
    let Some(covered) = synthesized(&ffmpeg, &s.0, "song.flac", &["-f", "lavfi", "-i", "sine=frequency=262:duration=8", "-i", &cover, "-map", "0:a", "-map", "1:v", "-c:a", "flac", "-c:v", "png", "-disposition:v", "attached_pic", "-f", "flac"], false) else { return };
    let song = ingest_file(&covered, &opts(&up, 1 << 30, Some("song.flac"))).unwrap();
    assert_eq!(song.mime, "audio/flac");
    let copy = make_media_preview(&song, &up).made().expect("a copy of the covered recording");
    assert_eq!(copy.mime, "audio/mpeg", "a recording, never a clip of its cover");
    assert!(seconds_of(&ffprobe, &copy.path) >= 7.5, "the whole recording");
    // Nothing left in the way in.
    assert!(incoming(&up).is_empty(), "{:?}", incoming(&up));
    // With no FFmpeg found, nothing is tried, and that is said apart from
    // a copy tried and not made.
    assert_eq!(make_media_preview_with(&memo, &up, &|_| None, &Cancel::default()), MediaPreview::NoConverter);

    // An MP4 every model takes, within the ceiling: no copy at all.
    let Some(small) = synthesized(&ffmpeg, &s.0, "small.mp4", &["-f", "lavfi", "-i", "testsrc=s=320x240:d=2", "-c:v", "mpeg4", "-f", "mp4"], false) else { return };
    let small = ingest_file(&small, &opts(&up, 1 << 30, Some("small.mp4"))).unwrap();
    assert!(!wants_media_preview(&small));
    assert_eq!(make_media_preview(&small, &up), MediaPreview::NotMade);
}

/// A clip whose picture is in a codec off the decoders FFmpeg may open
/// ([`pill_files::ingest::MEDIA_DECODERS`]) is never decoded: no copy.
#[test]
fn a_clip_in_a_codec_off_the_list_gets_no_copy() {
    let Some((ffmpeg, _)) = ffmpeg_here() else {
        eprintln!("no ffmpeg and ffprobe here; skipped");
        return;
    };
    let s = Scratch::new("off-list");
    let up = s.uploads();
    // QuickTime Animation (`qtrle`): a real codec, never on the list.
    assert!(!pill_files::ingest::MEDIA_DECODERS.split(',').any(|d| d == "qtrle"));
    let Some(mov) = synthesized(&ffmpeg, &s.0, "anim.mov", &["-f", "lavfi", "-i", "testsrc=s=320x240:d=2", "-c:v", "qtrle", "-f", "mov"], false) else { return };
    let clip = ingest_file(&mov, &opts(&up, 1 << 30, Some("anim.mov"))).unwrap();
    assert_eq!(clip.mime, "video/quicktime");
    assert!(wants_media_preview(&clip));
    assert_eq!(make_media_preview(&clip, &up), MediaPreview::NotMade, "tried, and none made");
    assert!(incoming(&up).is_empty(), "{:?}", incoming(&up));
}

/// What a browser records: a WebM written to a pipe (its container says no
/// length), a clip and a voice note alone. Each is measured and made its
/// copy: an MP4 of the clip, an MP3 of the voice note.
#[test]
fn a_browsers_webm_with_no_length_said_is_measured_and_copied() {
    let Some((ffmpeg, ffprobe)) = ffmpeg_here() else {
        eprintln!("no ffmpeg and ffprobe here; skipped");
        return;
    };
    let s = Scratch::new("webm");
    let up = s.uploads();
    let Some(clip) = synthesized(&ffmpeg, &s.0, "screen.webm", &["-f", "lavfi", "-i", "testsrc=s=320x240:d=5", "-f", "lavfi", "-i", "sine=duration=5", "-c:v", "libvpx", "-deadline", "realtime", "-c:a", "libopus", "-shortest", "-f", "webm"], true) else { return };
    let said = std::process::Command::new(&ffprobe).args(["-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1:nk=1"]).arg(&clip).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "N/A", "written as a recorder writes it");
    let clip = ingest_file(&clip, &opts(&up, 1 << 30, Some("screen.webm"))).unwrap();
    assert_eq!(clip.mime, "video/webm");
    let made = make_media_preview(&clip, &up).made().expect("a copy of the clip");
    assert_eq!(made.mime, "video/mp4");
    assert!(seconds_of(&ffprobe, &made.path) >= 4.5);

    let Some(note) = synthesized(&ffmpeg, &s.0, "voice.webm", &["-f", "lavfi", "-i", "sine=frequency=220:duration=6", "-c:a", "libopus", "-f", "webm"], true) else { return };
    let note = ingest_file(&note, &opts(&up, 1 << 30, Some("voice.webm"))).unwrap();
    assert_eq!((note.mime.as_str(), note.class), ("video/webm", AttachmentClass::Video), "a WebM sniffs as video, sound alone or not");
    let copy = make_media_preview(&note, &up).made().expect("a copy of the voice note");
    assert_eq!(copy.mime, "audio/mpeg", "a recording's copy, not a clip's");
    assert!(seconds_of(&ffprobe, &copy.path) >= 5.5);
    // Routed to a model that hears, not one that only watches MP4s.
    let mut with_copy = note.clone();
    with_copy.derivatives.push(copy.clone());
    let hears = pill_proto::ModelInput {
        audio: Some(pill_proto::MediaIn { mimes: vec!["audio/mpeg".into()], max_bytes: 10 << 20 }),
        video: Some(pill_proto::MediaIn { mimes: vec!["video/mp4".into()], max_bytes: 10 << 20 }),
        ..Default::default()
    };
    assert_eq!(pill_proto::route_attachment(&with_copy, &hears, 0), pill_proto::AttachmentRoute::Native { path: copy.path.clone(), mime: "audio/mpeg".into() });
}

/// The receipt the Step 3 audit asked for (P2-1): a phone's 4K HEVC 10-bit
/// MOV, its length and the time, peak memory of FFmpeg and size of its
/// copy. Run on its own (`--ignored`), with `PILL_MEDIA_TIMING_SOURCE`
/// naming the clip.
#[test]
#[ignore = "a timing receipt: run with PILL_MEDIA_TIMING_SOURCE"]
fn timing_receipt_of_a_4k_hevc_clip() {
    let Some(source) = std::env::var_os("PILL_MEDIA_TIMING_SOURCE").map(PathBuf::from) else {
        eprintln!("PILL_MEDIA_TIMING_SOURCE unset; skipped");
        return;
    };
    let (_, ffprobe) = ffmpeg_here().expect("ffmpeg and ffprobe");
    let s = Scratch::new("timing");
    let up = s.uploads();
    let clip = ingest_file(&source, &opts(&up, 8 << 30, Some("IMG_4K.mov"))).unwrap();
    let start = std::time::Instant::now();
    let made = make_media_preview(&clip, &up).made();
    let took = start.elapsed();
    #[cfg(unix)]
    let peak_kib = {
        // SAFETY: getrusage writes only the struct handed to it.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage) };
        usage.ru_maxrss
    };
    #[cfg(not(unix))]
    let peak_kib = 0;
    let seconds = seconds_of(&ffprobe, &clip.path);
    println!(
        "TIMING RECEIPT: source {} bytes, {seconds:.1} s, {}; copy {:?}; took {:.1} s; peak child RSS {} MiB",
        clip.size,
        clip.mime,
        made.as_ref().map(|d| (d.mime.clone(), d.size, seconds_of(&ffprobe, &d.path))),
        took.as_secs_f64(),
        peak_kib / 1024
    );
    assert!(made.is_some(), "a 4K HEVC clip of this length gets a copy");
}
