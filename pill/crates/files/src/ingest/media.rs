//! Smaller copies of recordings and clips: an MP3 (else a WAV) of a
//! recording, an MP4 of a clip, made by FFmpeg where the file is too large
//! for any model to take inline ([`MEDIA_PREVIEW_MOST`]) or of a type not
//! every model that hears or watches takes. Stored as a `preview`
//! derivative, the same content-addressed way as a picture's JPEG preview,
//! so every path a preview travels (the hub's pieces, a node's copy) carries
//! it too.
//!
//! What FFmpeg reads is the file's own path (never another protocol), as
//! the type it was sniffed as and nothing else, through mainstream decoders
//! alone ([`DECODERS`]), on few threads and never past [`MAX_PIXELS`] a
//! frame; each run is held to its time, CPU and (on Linux) memory, what it
//! writes to a byte ceiling, and no more than [`AT_ONCE`] run in a process
//! at once. A copy is kept only when it is the whole recording: one cut
//! short (by the ceiling, or a broken encoder) is never given to a model in
//! its place. An encoder killed (by its time, CPU or memory) is never tried
//! again under another: a fallback is only for an encoder this FFmpeg lacks.

use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use pill_proto::{AttachmentClass, AttachmentMeta, Derivative};

use super::{finished, hold, ingest_file, private_dir, real_dir, run_held, sniff, uploads_root, Cancel, IngestOptions, Ran, HEAD, INCOMING};

/// The largest copy kept: under the least any model that hears or watches
/// takes inline (10 MiB), so it fits wherever any does.
pub const MEDIA_PREVIEW_MOST: u64 = 9 << 20;
/// The bytes a copy is aimed at: below [`MEDIA_PREVIEW_MOST`] by what an
/// encoder may overshoot its rate by.
const AIM: u64 = MEDIA_PREVIEW_MOST * 85 / 100;
/// How long making one may take from first to last: finding an FFmpeg that
/// runs ([`answers`]), the wait for a turn to run ([`AT_ONCE`]), and every
/// probe and encoder, together.
pub const MEDIA_TOTAL: Duration = Duration::from_secs(60);
/// How long one probe of a file, or of FFmpeg itself, may take.
const PROBE_FOR: Duration = Duration::from_secs(10);
/// The CPU time an encoder may use, over all its threads ([`THREADS`]).
const MEDIA_CPU_SECONDS: u64 = 150;
/// The CPU time a probe may use.
const PROBE_CPU_SECONDS: u64 = 10;
/// The most of a probe's answer read: past it, the answer is not trusted.
const PROBE_SAID_MOST: u64 = 4 << 10;
/// The most of a measuring pass's progress read ([`measured`]).
const PROGRESS_SAID_MOST: u64 = 64 << 10;
/// The most of FFmpeg's word on one of its encoders read.
const ENCODER_SAID_MOST: u64 = 64 << 10;
/// The most of what FFmpeg says of its version read ([`answers`]).
const VERSION_SAID_MOST: u64 = 64 << 10;
/// The threads an encoder, and a decoder, runs on.
const THREADS: &str = "2";
/// The most pixels a frame decoded may have: 8K (7680 × 4320) and a little.
const MAX_PIXELS: &str = "35389440";
/// The most conversions a process runs at once; the rest wait their turn,
/// within their time.
pub const AT_ONCE: usize = 2;
/// The decoders FFmpeg may open on a file: mainstream video and audio, as
/// Debian's FFmpeg (and a static build) names them, and what a tagged or
/// captioned file carries beside them (a PNG cover, text subtitles), which
/// FFprobe opens too. Anything else a container carries is never decoded:
/// the file gets no copy.
pub const DECODERS: &str = "h264,hevc,mpeg4,h263,mpeg1video,mpeg2video,mjpeg,prores,vp8,vp9,libvpx,libvpx-vp9,av1,libdav1d,libaom-av1,theora,aac,aac_fixed,mp3,mp3float,mp2,mp2float,opus,libopus,vorbis,libvorbis,flac,alac,amrnb,amrwb,libopencore_amrnb,libopencore_amrwb,ac3,ac3_fixed,eac3,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_f32le,pcm_f64le,pcm_u8,pcm_mulaw,pcm_alaw,png,mov_text,subrip,ass,ssa,webvtt";
/// A source larger than this is not converted: it would not be in time.
const SOURCE_MOST: u64 = 4 << 30;
/// The rates an MP3 is made at (kbit/s), best first: MPEG-2's at 22.05 kHz.
const MP3_KBPS: &[u64] = &[64, 56, 48, 40, 32, 24, 16];
/// A WAV's bytes a second: 16 kHz, mono, 16 bits.
const WAV_BYTES_A_SECOND: u64 = 32_000;
/// A clip's soundtrack (kbit/s), and what the MP4 around it takes.
const SOUNDTRACK_KBPS: u64 = 32;
const MUX_KBPS: u64 = 8;
/// The most and least a clip's picture is made at (kbit/s).
const PICTURE_KBPS_MOST: u64 = 1_000;
const PICTURE_KBPS_LEAST: u64 = 64;
/// The longest side of a clip's copy, and of one made at a low rate
/// (below [`LOW_KBPS`]).
const CLIP_SIDE: u32 = 640;
const CLIP_SIDE_LOW: u32 = 360;
const LOW_KBPS: u64 = 300;
/// A clip's copy's frames a second: models sample a clip far more slowly.
const CLIP_FPS: u32 = 15;
/// The types every model that hears, or watches, takes: a recording or a
/// clip of these within [`MEDIA_PREVIEW_MOST`] needs no copy. Never WebM
/// or Matroska, which may be a recording alone (a browser's voice note):
/// they always get one.
const TAKEN_EVERYWHERE: &[&str] = &["audio/wav", "audio/mpeg", "video/mp4"];

/// A recording or a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Audio,
    Video,
}

/// The FFmpeg demuxer a sniffed type is read with: the only one it is
/// read as. None for a type FFmpeg is never handed.
pub(super) fn demuxer(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "video/mp4" | "video/quicktime" | "video/3gpp" | "video/3gpp2" | "audio/mp4" => "mov",
        "video/webm" | "video/x-matroska" => "matroska",
        "video/x-msvideo" => "avi",
        "audio/wav" => "wav",
        "audio/mpeg" => "mp3",
        "audio/aac" => "aac",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        "audio/amr" => "amr",
        "audio/x-caf" => "caf",
        _ => return None,
    })
}

/// Whether an attachment wants a smaller copy, and of what: a recording or
/// a clip, a plain file (never through a link) of a type FFmpeg is handed
/// ([`demuxer`]), larger than [`MEDIA_PREVIEW_MOST`] or of a type not
/// every model takes ([`TAKEN_EVERYWHERE`]); never one past
/// [`SOURCE_MOST`].
pub(super) fn wanted(meta: &AttachmentMeta) -> Option<Kind> {
    let kind = kind_of(meta)?;
    demuxer(&meta.mime)?;
    let found = std::fs::symlink_metadata(&meta.path).ok()?;
    if !found.file_type().is_file() || found.len() == 0 || found.len() > SOURCE_MOST {
        return None;
    }
    if found.len() <= MEDIA_PREVIEW_MOST && TAKEN_EVERYWHERE.contains(&meta.mime.as_str()) {
        return None;
    }
    Some(kind)
}

/// The kind of attachment an attachment's sniffed type says it is.
pub(super) fn kind_of(meta: &AttachmentMeta) -> Option<Kind> {
    match meta.class {
        AttachmentClass::Audio => Some(Kind::Audio),
        AttachmentClass::Video => Some(Kind::Video),
        _ => None,
    }
}

/// How one copy is made: its encoder, rate and size, and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Recipe {
    /// An MP3 at this rate (kbit/s), mono, 22.05 kHz.
    Mp3 { kbps: u64 },
    /// A WAV: 16 kHz, mono, 16 bits.
    Wav,
    /// An MP4: its picture by `encoder` (`libx264`, else FFmpeg's own
    /// `mpeg4`) at `kbps`, its longest side at most `side`, and an AAC
    /// soundtrack.
    Mp4 { encoder: &'static str, kbps: u64, side: u32 },
}

impl Recipe {
    pub(super) fn mime(&self) -> &'static str {
        match self {
            Recipe::Mp3 { .. } => "audio/mpeg",
            Recipe::Wav => "audio/wav",
            Recipe::Mp4 { .. } => "video/mp4",
        }
    }

    fn ext(&self) -> &'static str {
        match self {
            Recipe::Mp3 { .. } => "mp3",
            Recipe::Wav => "wav",
            Recipe::Mp4 { .. } => "mp4",
        }
    }

    /// The demuxer its output is read back with.
    fn format(&self) -> &'static str {
        match self {
            Recipe::Mp3 { .. } => "mp3",
            Recipe::Wav => "wav",
            Recipe::Mp4 { .. } => "mov",
        }
    }
}

/// The copy to make of a recording or clip `seconds` long, sized to land
/// within [`AIM`] bytes, by the encoders this FFmpeg has: an MP3 where it
/// has `libmp3lame`, else a WAV; an MP4 by `libx264` where it has it, else
/// by its own `mpeg4`. None for one too long to fit at the least rate.
pub(super) fn recipe(kind: Kind, seconds: f64, mp3: bool, x264: bool) -> Option<Recipe> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    // The kbit/s the whole copy may take to land within the aim.
    let kbps = ((AIM * 8) as f64 / 1000.0 / seconds).floor();
    let kbps = if kbps >= u64::MAX as f64 { u64::MAX } else { kbps as u64 };
    match kind {
        Kind::Audio if mp3 => MP3_KBPS.iter().find(|&&rate| rate <= kbps).map(|&kbps| Recipe::Mp3 { kbps }),
        Kind::Audio => ((seconds.ceil() as u64).saturating_mul(WAV_BYTES_A_SECOND).saturating_add(1 << 10) <= AIM).then_some(Recipe::Wav),
        Kind::Video => {
            let picture = kbps.saturating_sub(SOUNDTRACK_KBPS + MUX_KBPS).min(PICTURE_KBPS_MOST);
            let side = if picture >= LOW_KBPS { CLIP_SIDE } else { CLIP_SIDE_LOW };
            let encoder = if x264 { "libx264" } else { "mpeg4" };
            (picture >= PICTURE_KBPS_LEAST).then_some(Recipe::Mp4 { encoder, kbps: picture, side })
        }
    }
}

/// What every FFmpeg and FFprobe run is told of its input, before it:
/// files only, decoded by [`DECODERS`] alone on few threads and never past
/// [`MAX_PIXELS`] a frame, read as `format` only.
fn input(c: &mut Command, format: &str, threads: &str, source: &Path) {
    c.args(["-protocol_whitelist", "file", "-codec_whitelist", DECODERS, "-threads", threads, "-max_pixels", MAX_PIXELS, "-f", format, "-i"]).arg(file_url(source));
}

/// FFmpeg reading `source` as `format` only ([`input`]), its filters on
/// one thread, writing `recipe` to `out`, never more than
/// [`MEDIA_PREVIEW_MOST`] bytes, with no metadata of the source's.
pub(super) fn encoder(program: &Path, source: &Path, format: &str, recipe: &Recipe, out: &Path) -> Command {
    let mut c = Command::new(program);
    c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-filter_threads", "1"]);
    input(&mut c, format, THREADS, source);
    c.args(["-map_metadata", "-1", "-sn", "-dn", "-threads", THREADS]);
    match recipe {
        Recipe::Mp3 { kbps } => {
            c.args(["-map", "0:a:0", "-ac", "1", "-ar", "22050", "-c:a", "libmp3lame", "-b:a", &format!("{kbps}k"), "-f", "mp3"]);
        }
        Recipe::Wav => {
            c.args(["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "wav"]);
        }
        Recipe::Mp4 { encoder, kbps, side } => {
            // Frames dropped to a steady rate first, then scaled down
            // (never up), each side even. Never a cover picture: the first
            // real picture (`V`).
            let filters = format!("fps={CLIP_FPS},scale=w='trunc(min(1,min({side}/iw,{side}/ih))*iw/2)*2':h=-2");
            c.args(["-map", "0:V:0", "-map", "0:a:0?", "-vf", &filters, "-c:v", encoder]);
            if *encoder == "libx264" {
                c.args(["-preset", "veryfast"]);
            }
            c.args(["-pix_fmt", "yuv420p", "-b:v", &format!("{kbps}k"), "-maxrate", &format!("{kbps}k"), "-bufsize", &format!("{}k", kbps * 2)]);
            c.args(["-c:a", "aac", "-ac", "1", "-b:a", &format!("{SOUNDTRACK_KBPS}k"), "-movflags", "+faststart", "-f", "mp4"]);
        }
    }
    c.args(["-fs", &MEDIA_PREVIEW_MOST.to_string()]).arg(file_url(out));
    c
}

/// A path as FFmpeg's `file:` protocol, so a name is never read as another.
fn file_url(path: &Path) -> OsString {
    let mut url = OsString::from("file:");
    url.push(path.as_os_str());
    url
}

/// What a probe found of a file: how long it runs, and whether it holds a
/// picture (never only a cover picture) and sound.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Probed {
    pub seconds: Option<f64>,
    pub video: bool,
    pub audio: bool,
}

/// FFprobe's answer (`key=value`, one to a line: each stream's
/// `codec_type` and `DISPOSITION:attached_pic`, then the format's
/// `duration`) read: a picture only where a video stream is no attached
/// (cover) picture; a length only when it is a finite number of seconds
/// above zero.
pub(super) fn probed(said: &str) -> Probed {
    let mut found = Probed::default();
    // Each stream's type and whether it is a cover, in order.
    let mut streams: Vec<(String, bool)> = Vec::new();
    for line in said.lines().map(str::trim) {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key {
            "codec_type" => streams.push((value.to_owned(), false)),
            "DISPOSITION:attached_pic" => {
                if let Some(last) = streams.last_mut() {
                    last.1 = value == "1";
                }
            }
            "duration" => {
                found.seconds = value.parse::<f64>().ok().filter(|s| s.is_finite() && *s > 0.0);
            }
            _ => {}
        }
    }
    found.video = streams.iter().any(|(kind, cover)| kind == "video" && !cover);
    found.audio = streams.iter().any(|(kind, _)| kind == "audio");
    found
}

/// FFprobe on `source`, read as `format` only ([`input`]), within `limit`.
fn probe(program: &Path, source: &Path, format: &str, limit: Duration, cancel: &Cancel) -> Option<Probed> {
    if limit.is_zero() {
        return None;
    }
    let mut c = Command::new(program);
    c.args(["-v", "error"]);
    input(&mut c, format, "1", source);
    c.args(["-show_entries", "stream=codec_type:stream_disposition=attached_pic:format=duration", "-of", "default=noprint_wrappers=1"]);
    said_by(&mut c, limit, PROBE_SAID_MOST, cancel).map(|said| probed(&said))
}

/// The length of a file whose container does not say it (a WebM a browser
/// wrote as it recorded, a streamed FLAC, Ogg or AAC), read by demuxing it
/// whole with nothing decoded,
/// within `limit`: the last `out_time_us` of FFmpeg's progress.
fn measured(program: &Path, source: &Path, format: &str, limit: Duration, cancel: &Cancel) -> Option<f64> {
    if limit.is_zero() {
        return None;
    }
    let mut c = Command::new(program);
    c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-nostats"]);
    input(&mut c, format, "1", source);
    c.args(["-map", "0", "-c", "copy", "-f", "null", "-progress", "pipe:1", "-"]);
    let said = said_by(&mut c, limit, PROGRESS_SAID_MOST, cancel)?;
    progress_seconds(&said)
}

/// The last `out_time_us` of FFmpeg's progress, in seconds.
pub(super) fn progress_seconds(said: &str) -> Option<f64> {
    said.lines().rev().filter_map(|line| line.trim().strip_prefix("out_time_us=")).find_map(|us| us.parse::<u64>().ok()).map(|us| us as f64 / 1e6).filter(|s| *s > 0.0)
}

/// Whether an FFmpeg or FFprobe that was found runs at all: it says its
/// version, by `by`. One whose libraries went in an upgrade is found and
/// never starts, which is nothing about the file it would have read.
pub(super) fn answers(program: &Path, by: Instant, cancel: &Cancel) -> bool {
    let limit = by.saturating_duration_since(Instant::now()).min(PROBE_FOR);
    !limit.is_zero() && said_by(Command::new(program).arg("-version"), limit, VERSION_SAID_MOST, cancel).is_some()
}

/// Whether this FFmpeg has encoder `name`: it says `Encoder <name>` of it
/// first, or that it knows no such codec.
fn has_encoder(program: &Path, name: &str, limit: Duration, cancel: &Cancel) -> bool {
    let mut c = Command::new(program);
    c.args(["-hide_banner", "-loglevel", "error", "-h"]).arg(format!("encoder={name}"));
    said_by(&mut c, limit, ENCODER_SAID_MOST, cancel).is_some_and(|said| said.lines().map(str::trim).find(|line| !line.is_empty()).is_some_and(|first| first.starts_with(&format!("Encoder {name} "))))
}

/// Runs `cmd` (never through a shell) held as a probe is, reading what it
/// writes as it goes (so it never stalls on a full pipe), and kills it
/// past `limit` or once cancelled (cancelled already, or with no time at
/// all, it is never started): what it wrote, when it finished well within
/// `most` bytes. One that says more is not trusted.
fn said_by(cmd: &mut Command, limit: Duration, most: u64, cancel: &Cancel) -> Option<String> {
    if limit.is_zero() || cancel.cancelled() {
        return None;
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hold(cmd, PROBE_CPU_SECONDS);
    let mut child = cmd.spawn().ok()?;
    let Some(out) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let reader = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = out.take(most + 1).read_to_end(&mut said);
        said
    });
    let ended = finished(&mut child, limit, cancel);
    let said = reader.join().ok()?;
    if ended != Ran::Well || said.len() as u64 > most {
        return None;
    }
    String::from_utf8(said).ok()
}

/// How many conversions run in this process now ([`AT_ONCE`]).
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

/// A turn to convert: one of [`AT_ONCE`], given back when dropped.
pub(super) struct Slot(());

impl Drop for Slot {
    fn drop(&mut self) {
        let mut running = RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *running = running.saturating_sub(1);
        FREED.notify_one();
    }
}

/// How often a wait for a turn looks whether it was cancelled.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// A turn to convert, waiting for one until `by`; none once it is past, nor
/// once cancelled, though one is free.
pub(super) fn slot(by: Instant, cancel: &Cancel) -> Option<Slot> {
    let mut running = RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
        // Its time asked before whether one is free: one taken with none
        // left would only be given back.
        let left = by.saturating_duration_since(Instant::now());
        if left.is_zero() || cancel.cancelled() {
            return None;
        }
        if *running < AT_ONCE {
            break;
        }
        running = FREED.wait_timeout(running, left.min(LOOK_EVERY)).unwrap_or_else(std::sync::PoisonError::into_inner).0;
    }
    *running += 1;
    Some(Slot(()))
}

/// Converts `source` into its copy ([`recipe`]) in `work`, every wait,
/// probe and encoder within `total` together, and none once cancelled: the
/// copy of a clip with no picture is its soundtrack's, and of a clip with
/// one never is, whatever comes of it (a turn takes a clip's audio copy as
/// the whole of it, [`pill_proto::route_attachment_within`]). One is kept
/// only when it is of its type, within [`MEDIA_PREVIEW_MOST`], and the whole recording
/// ([`whole_recording`]). Its path and type.
pub(super) fn convert_within(source: &Path, mime: &str, kind: Kind, work: &Path, find: &dyn Fn(&str) -> Option<PathBuf>, total: Duration, cancel: &Cancel) -> Option<(PathBuf, &'static str)> {
    let format = demuxer(mime)?;
    let ffmpeg = find("ffmpeg")?;
    let ffprobe = find("ffprobe")?;
    let by = Instant::now() + total;
    let left = || if cancel.cancelled() { Duration::ZERO } else { by.saturating_duration_since(Instant::now()) };
    let _slot = slot(by, cancel)?;
    let found = probe(&ffprobe, source, format, left().min(PROBE_FOR), cancel)?;
    // A file whose container says no length (a browser's WebM, a
    // streamed FLAC, Ogg or AAC): measured, nothing decoded.
    let seconds = match found.seconds {
        Some(seconds) => seconds,
        None => measured(&ffmpeg, source, format, left().min(PROBE_FOR), cancel)?,
    };
    let made = match (kind, found.video, found.audio) {
        (Kind::Video, true, _) => Kind::Video,
        (_, _, true) => Kind::Audio,
        _ => return None,
    };
    let recipe = match made {
        Kind::Audio => recipe(made, seconds, has_encoder(&ffmpeg, "libmp3lame", left().min(PROBE_FOR), cancel), false)?,
        Kind::Video => recipe(made, seconds, false, has_encoder(&ffmpeg, "libx264", left().min(PROBE_FOR), cancel))?,
    };
    let limit = left();
    if limit.is_zero() {
        return None;
    }
    let out = work.join(format!("preview.{}", recipe.ext()));
    let _ = std::fs::remove_file(&out);
    // One try: an encoder killed is never tried again under another.
    if run_held(&mut encoder(&ffmpeg, source, format, &recipe, &out), limit, MEDIA_CPU_SECONDS, cancel) != Ran::Well || !made_as(&out, recipe.mime()) {
        return None;
    }
    let back = probe(&ffprobe, &out, recipe.format(), left().min(PROBE_FOR), cancel).and_then(|p| p.seconds);
    back.is_some_and(|got| whole_recording(got, seconds)).then_some((out, recipe.mime()))
}

/// Whether what an encoder wrote at `out` is a plain file of `mime` (as
/// its bytes say) within [`MEDIA_PREVIEW_MOST`].
fn made_as(out: &Path, mime: &str) -> bool {
    let Ok(found) = std::fs::symlink_metadata(out) else { return false };
    if !found.file_type().is_file() || found.len() == 0 || found.len() > MEDIA_PREVIEW_MOST {
        return false;
    }
    let mut head = Vec::new();
    File::open(out).and_then(|file| file.take(HEAD as u64).read_to_end(&mut head)).is_ok() && sniff(&head, None) == mime
}

/// Whether a copy `got` seconds long is the whole of a recording `want`
/// seconds long: within 5% and half a second of it (an encoder's first
/// frames and a steady frame rate move its end a little), never cut short
/// by more.
pub(super) fn whole_recording(got: f64, want: f64) -> bool {
    got.is_finite() && want.is_finite() && got + 0.5 >= want * 0.95
}

/// A smaller copy of a recording or a clip, stored as `meta`'s `preview`
/// under `uploads` ([`super::make_preview`]).
pub(super) fn make(meta: &AttachmentMeta, uploads: &Path, find: &dyn Fn(&str) -> Option<PathBuf>, total: Duration, cancel: &Cancel) -> Option<Derivative> {
    let kind = wanted(meta)?;
    let root = uploads_root(uploads).ok()?;
    let incoming = root.join(INCOMING);
    real_dir(&incoming).ok()?;
    let work = private_dir(&incoming)?;
    let result = convert_within(Path::new(&meta.path), &meta.mime, kind, &work, find, total, cancel).and_then(|(out, mime)| store(&out, mime, meta, &root));
    // (What is in it may be a guest's: however deep, and by no link.)
    let _ = pill_platform::sealed_root::at::remove_tree(&work);
    result
}

/// The name a copy is kept under: `<stem>-preview.<ext>`.
fn named(meta: &AttachmentMeta, mime: &str) -> String {
    let stem = meta.name.rsplit_once('.').map_or(meta.name.as_str(), |(stem, _)| stem);
    let ext = crate::sniff::ext_for(mime);
    format!("{stem}-preview{ext}")
}

fn store(out: &Path, mime: &'static str, meta: &AttachmentMeta, root: &Path) -> Option<Derivative> {
    let name = named(meta, mime);
    let opts = IngestOptions {
        uploads: root,
        max_bytes: MEDIA_PREVIEW_MOST,
        declared_mime: Some(mime),
        name: Some(&name),
        id: meta.id.clone(),
        runs_at: meta.runs_at.clone(),
        allow_oversized_images: false,
    };
    let stored = ingest_file(out, &opts).ok()?;
    (stored.mime == mime).then(|| Derivative { purpose: "preview".into(), mime: mime.into(), sha256: stored.sha256, path: stored.path, size: stored.size })
}

/// A smaller copy of a recording or a clip, written straight inside `dir`
/// ([`super::preview_into`]): its path and size.
pub(super) fn into(meta: &AttachmentMeta, dir: &Path, find: &dyn Fn(&str) -> Option<PathBuf>, total: Duration, cancel: &Cancel) -> Option<(PathBuf, u64)> {
    let kind = wanted(meta)?;
    real_dir(dir).ok()?;
    let work = private_dir(dir)?;
    let made = convert_within(Path::new(&meta.path), &meta.mime, kind, &work, find, total, cancel);
    // Never put in place once whoever asked has stopped waiting.
    let result = made.filter(|_| !cancel.cancelled()).and_then(|(out, mime)| {
        let named = crate::sniff::safe_name(Some(&named(meta, mime)), mime);
        // Never the original's own name.
        let original = Path::new(&meta.path).file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned();
        let named = if named == original { crate::sniff::safe_name(Some(&format!("preview-{named}")), mime) } else { named };
        if named == original {
            return None;
        }
        let kept = dir.join(&named);
        let size = std::fs::metadata(&out).ok()?.len();
        (size <= MEDIA_PREVIEW_MOST).then_some(())?;
        // A link or folder planted where it goes is never written through.
        if std::fs::symlink_metadata(&kept).is_ok_and(|found| !found.file_type().is_file()) {
            return None;
        }
        std::fs::rename(&out, &kept).ok()?;
        Some((kept, size))
    });
    // (What is in it may be a guest's: however deep, and by no link.)
    let _ = pill_platform::sealed_root::at::remove_tree(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(path: &Path, mime: &str, class: AttachmentClass, name: &str) -> AttachmentMeta {
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        AttachmentMeta {
            pages: None,
            encrypted: false,
            id: pill_proto::IdGen::new().id(1),
            sha256: "ab".repeat(32),
            size,
            mime: mime.into(),
            declared_mime: None,
            name: name.into(),
            class,
            dims: None,
            runs_at: None,
            path: path.display().to_string(),
            derivatives: Vec::new(),
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-media-{name}-{}-{}", std::process::id(), super::super::unique("t")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A sparse file of `size` bytes beginning with `head`.
    fn file(dir: &Path, name: &str, head: &[u8], size: u64) -> PathBuf {
        use std::io::Write;
        let path = dir.join(name);
        let f = File::create(&path).unwrap();
        (&f).write_all(head).unwrap();
        f.set_len(size.max(head.len() as u64)).unwrap();
        path
    }

    #[test]
    fn only_types_ffmpeg_is_handed_are_read_and_each_as_itself() {
        assert_eq!(demuxer("video/quicktime"), Some("mov"));
        assert_eq!(demuxer("audio/mp4"), Some("mov"));
        assert_eq!(demuxer("video/webm"), Some("matroska"));
        assert_eq!(demuxer("audio/ogg"), Some("ogg"));
        assert_eq!(demuxer("video/mpeg"), None);
        assert_eq!(demuxer("image/heic"), None);
        assert_eq!(demuxer("application/octet-stream"), None);
    }

    #[test]
    fn a_copy_is_wanted_only_of_a_large_or_unusual_recording_or_clip() {
        let dir = scratch("wanted");
        let small_mp4 = file(&dir, "a.mp4", b"x", 1 << 20);
        assert_eq!(wanted(&meta(&small_mp4, "video/mp4", AttachmentClass::Video, "a.mp4")), None, "every model takes it as it is");
        let large_mp4 = file(&dir, "b.mp4", b"x", MEDIA_PREVIEW_MOST + 1);
        assert_eq!(wanted(&meta(&large_mp4, "video/mp4", AttachmentClass::Video, "b.mp4")), Some(Kind::Video));
        let mov = file(&dir, "c.mov", b"x", 1 << 20);
        assert_eq!(wanted(&meta(&mov, "video/quicktime", AttachmentClass::Video, "c.mov")), Some(Kind::Video), "not every model takes a MOV");
        let webm = file(&dir, "w.webm", b"x", 40 << 10);
        assert_eq!(wanted(&meta(&webm, "video/webm", AttachmentClass::Video, "w.webm")), Some(Kind::Video), "a WebM may be a voice note alone");
        let voice = file(&dir, "v.ogg", b"OggS", 40 << 10);
        assert_eq!(wanted(&meta(&voice, "audio/ogg", AttachmentClass::Audio, "v.ogg")), Some(Kind::Audio));
        let mp3 = file(&dir, "s.mp3", b"ID3", 3 << 20);
        assert_eq!(wanted(&meta(&mp3, "audio/mpeg", AttachmentClass::Audio, "s.mp3")), None);
        let png = file(&dir, "p.png", b"x", MEDIA_PREVIEW_MOST + 1);
        assert_eq!(wanted(&meta(&png, "image/png", AttachmentClass::Image, "p.png")), None, "a picture's is a JPEG");
        let odd = file(&dir, "o.mpg", b"x", MEDIA_PREVIEW_MOST + 1);
        assert_eq!(wanted(&meta(&odd, "video/mpeg", AttachmentClass::Video, "o.mpg")), None, "a type FFmpeg is not handed");
        let empty = file(&dir, "e.ogg", b"", 0);
        assert_eq!(wanted(&meta(&empty, "audio/ogg", AttachmentClass::Audio, "e.ogg")), None);
        assert_eq!(wanted(&meta(&dir.join("gone.ogg"), "audio/ogg", AttachmentClass::Audio, "gone.ogg")), None);
        #[cfg(unix)]
        {
            let link = dir.join("link.ogg");
            std::os::unix::fs::symlink(&voice, &link).unwrap();
            assert_eq!(wanted(&meta(&link, "audio/ogg", AttachmentClass::Audio, "link.ogg")), None, "never through a link");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_copy_is_sized_to_land_within_the_ceiling_by_the_encoders_there_are() {
        // A minute's voice note: the best MP3; with no MP3 encoder, a WAV.
        assert_eq!(recipe(Kind::Audio, 60.0, true, true), Some(Recipe::Mp3 { kbps: 64 }));
        assert_eq!(recipe(Kind::Audio, 60.0, false, true), Some(Recipe::Wav));
        // Half an hour: an MP3 at a lower rate; a WAV would not fit.
        assert_eq!(recipe(Kind::Audio, 1800.0, true, true), Some(Recipe::Mp3 { kbps: 32 }));
        assert_eq!(recipe(Kind::Audio, 1800.0, false, true), None);
        // Two hours fit at no rate: no copy.
        assert_eq!(recipe(Kind::Audio, 7200.0, true, true), None);
        // A minute's clip: its picture at the most, full size, by libx264
        // where there is one, else FFmpeg's own encoder.
        assert_eq!(recipe(Kind::Video, 60.0, true, true), Some(Recipe::Mp4 { encoder: "libx264", kbps: PICTURE_KBPS_MOST, side: CLIP_SIDE }));
        assert_eq!(recipe(Kind::Video, 60.0, true, false), Some(Recipe::Mp4 { encoder: "mpeg4", kbps: PICTURE_KBPS_MOST, side: CLIP_SIDE }));
        // Eight minutes: a low rate, smaller.
        let long = recipe(Kind::Video, 480.0, true, true);
        assert!(matches!(long, Some(Recipe::Mp4 { kbps, side: CLIP_SIDE_LOW, .. }) if (PICTURE_KBPS_LEAST..LOW_KBPS).contains(&kbps)), "{long:?}");
        // An hour's clip fits at no rate.
        assert_eq!(recipe(Kind::Video, 3600.0, true, true), None);
        assert_eq!(recipe(Kind::Video, 0.0, true, true), None);
        assert_eq!(recipe(Kind::Audio, f64::NAN, true, true), None);
        // Every one lands within the ceiling at its rate.
        for seconds in [1.0, 30.0, 300.0, 1200.0, 4000.0] {
            for made in [recipe(Kind::Audio, seconds, true, true), recipe(Kind::Audio, seconds, false, true), recipe(Kind::Video, seconds, true, true)].into_iter().flatten() {
                let bytes = match made {
                    Recipe::Mp3 { kbps } => kbps * 1000 / 8 * seconds as u64,
                    Recipe::Wav => WAV_BYTES_A_SECOND * seconds as u64,
                    Recipe::Mp4 { kbps, .. } => (kbps + SOUNDTRACK_KBPS + MUX_KBPS) * 1000 / 8 * seconds as u64,
                };
                assert!(bytes <= AIM, "{made:?} at {seconds} s is {bytes} bytes");
            }
        }
    }

    #[test]
    fn a_probe_is_read_plainly_and_a_cover_picture_is_no_picture() {
        assert_eq!(probed("codec_type=video\nDISPOSITION:attached_pic=0\ncodec_type=audio\nDISPOSITION:attached_pic=0\nduration=12.480000\n"), Probed { seconds: Some(12.48), video: true, audio: true });
        // An M4A with its album art: a recording, no clip.
        assert_eq!(probed("codec_type=audio\nDISPOSITION:attached_pic=0\ncodec_type=video\nDISPOSITION:attached_pic=1\nduration=200.1\n"), Probed { seconds: Some(200.1), video: false, audio: true });
        assert_eq!(probed("codec_type=audio\nDISPOSITION:attached_pic=0\nduration=N/A\n"), Probed { seconds: None, video: false, audio: true });
        assert_eq!(probed("codec_type=audio\nduration=-3\n").seconds, None);
        assert_eq!(probed("codec_type=audio\nduration=inf\n").seconds, None);
        assert_eq!(probed(""), Probed::default());
        assert_eq!(progress_seconds("frame=0\nout_time_us=N/A\nprogress=continue\nout_time_us=5000000\nout_time_us=12345678\nprogress=end\n"), Some(12.345678));
        assert_eq!(progress_seconds("out_time_us=N/A\nprogress=end\n"), None);
    }

    #[test]
    fn a_copy_cut_short_is_never_the_whole_recording() {
        assert!(whole_recording(60.0, 60.0));
        assert!(whole_recording(59.6, 60.0));
        assert!(whole_recording(0.9, 1.2));
        assert!(!whole_recording(40.0, 60.0));
        assert!(!whole_recording(f64::NAN, 60.0));
    }

    #[test]
    fn ffmpeg_reads_only_the_file_as_its_sniffed_type_through_mainstream_decoders_on_few_threads() {
        let c = encoder(Path::new("/bin/ffmpeg"), Path::new("/u/clip.mov"), "mov", &Recipe::Mp4 { encoder: "libx264", kbps: 500, side: 640 }, Path::new("/w/preview.mp4"));
        let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let at = |flag: &str| args.iter().position(|a| a == flag);
        let after = |flag: &str| at(flag).map(|i| args[i + 1].clone());
        let input = at("-i").unwrap();
        // Every bound on what is read comes before the input it bounds.
        for (flag, value) in [("-protocol_whitelist", "file"), ("-codec_whitelist", DECODERS), ("-max_pixels", MAX_PIXELS), ("-f", "mov"), ("-filter_threads", "1")] {
            assert!(at(flag).is_some_and(|i| i < input), "{flag} before -i: {args:?}");
            assert_eq!(after(flag).as_deref(), Some(value), "{flag}");
        }
        assert!(args[..input].windows(2).any(|w| w == ["-threads", THREADS]), "decoder threads: {args:?}");
        assert!(args[input..].windows(2).any(|w| w == ["-threads", THREADS]), "encoder threads: {args:?}");
        assert_eq!(args[input + 1], "file:/u/clip.mov");
        assert!(args.windows(2).any(|w| w == ["-map", "0:V:0"]), "never a cover picture");
        let filters = after("-vf").unwrap();
        assert!(filters.starts_with("fps=15,scale="), "frames dropped before scaling: {filters}");
        assert_eq!(after("-fs"), Some(MEDIA_PREVIEW_MOST.to_string()));
        assert_eq!(args.last().map(String::as_str), Some("file:/w/preview.mp4"));
        assert!(DECODERS.split(',').all(|d| !d.is_empty() && !d.contains(' ')));
        for common in ["h264", "hevc", "vp9", "aac", "opus", "mp3float", "flac", "pcm_s16le"] {
            assert!(DECODERS.split(',').any(|d| d == common), "{common}");
        }
    }

    #[test]
    fn no_more_conversions_run_at_once_than_a_process_allows() {
        let soon = || Instant::now() + Duration::from_millis(100);
        // Others in this process may hold turns, and give one back at any time:
        // wait until every turn is held here, then ask for one more.
        let mut held: Vec<Slot> = (0..AT_ONCE).map(|_| slot(Instant::now() + MEDIA_TOTAL, &Cancel::default()).expect("a turn, once others are done")).collect();
        let start = Instant::now();
        assert!(slot(soon(), &Cancel::default()).is_none(), "a third waits, then gives up");
        assert!(start.elapsed() >= Duration::from_millis(90));
        // Cancelled, a wait for a turn ends long before its time.
        let cancel = Cancel::default();
        cancel.cancel();
        let start = Instant::now();
        assert!(slot(start + MEDIA_TOTAL, &cancel).is_none());
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
        held.pop();
        // Nor is a free one taken, nor one with no time left to run in.
        assert!(slot(start + MEDIA_TOTAL, &cancel).is_none());
        assert!(slot(Instant::now(), &Cancel::default()).is_none(), "its time is up");
        // (Another may take it first: it is given back in its turn.)
        assert!(slot(Instant::now() + MEDIA_TOTAL, &Cancel::default()).is_some(), "one given back is taken");
    }

    /// What runs in a thread's folder may move a tree of its own into the work
    /// folder while a converter is looked for or runs: it goes with the work,
    /// however deep, on a stack as large as a worker thread's.
    #[test]
    fn a_very_deep_tree_put_in_the_work_folder_goes_with_it() {
        use super::super::{make_preview_with, preview_into_with};
        use pill_platform::sealed_root::at;
        // (APFS takes minutes to make one as deep as ends a call for each.)
        const DEEP: usize = if cfg!(target_os = "macos") { 1_000 } else { 12_500 };
        let dir = scratch("deep");
        let voice = file(&dir, "voice.ogg", b"OggS", 64 << 10);
        let voice = meta(&voice, "audio/ogg", AttachmentClass::Audio, "voice.ogg");
        let photo = file(&dir, "photo.heic", b"not really a heic", 64);
        let photo = meta(&photo, "image/heic", AttachmentClass::Image, "photo.heic");
        let (staged, uploads) = (dir.join("staged"), dir.join("uploads"));
        std::fs::create_dir_all(&uploads).unwrap();
        let incoming = uploads.join(INCOMING);
        for (n, at) in [&staged, &incoming, &staged, &incoming].into_iter().enumerate() {
            let deep = dir.join("deep");
            std::fs::create_dir(&deep).unwrap();
            let mut here = at::open_path(&deep).unwrap();
            for _ in 0..DEEP {
                at::make_dir(&here, "d".as_ref(), 0o755).unwrap();
                here = at::open_dir(&here, "d".as_ref()).unwrap();
            }
            drop(here);
            let (from, at, into_dir, uploads, voice, photo) = (deep.clone(), at.clone(), staged.clone(), uploads.clone(), voice.clone(), photo.clone());
            let work = move || {
                // Asked where the converters are, once the work folder is there.
                let find = |_: &str| {
                    if from.exists() {
                        let work = std::fs::read_dir(&at).unwrap().next().expect("the work folder").unwrap().path();
                        std::fs::rename(&from, work.join("in")).unwrap();
                    }
                    None
                };
                match n {
                    0 => assert_eq!(into(&voice, &into_dir, &find, MEDIA_TOTAL, &Cancel::default()), None),
                    1 => assert_eq!(make(&voice, &uploads, &find, MEDIA_TOTAL, &Cancel::default()), None),
                    2 => assert_eq!(preview_into_with(&photo, &into_dir, &find, &Cancel::default()), None),
                    _ => assert_eq!(make_preview_with(&photo, &uploads, &find), None),
                }
            };
            std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(work).unwrap().join().unwrap();
            assert!(!deep.exists(), "{n}: moved into the work folder");
            assert_eq!(std::fs::read_dir([&staged, &incoming][n % 2]).unwrap().count(), 0, "{n}: and gone with it");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stand-ins for FFmpeg and FFprobe: `ffmpeg` has the `encoders` named,
    /// writes `head` to its output after `delay` seconds (noting each run in
    /// `runs`), says its version, and measures any file at 30 s; `ffprobe` says the source is
    /// `source` (its streams and length) and any copy (`preview.*`) runs
    /// `copy_seconds`.
    #[cfg(unix)]
    fn stand_ins(dir: &Path, encoders: &str, head: &str, delay: u32, source: &str, copy_seconds: &str) -> impl Fn(&str) -> Option<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let write = |name: &str, body: String| {
            let path = bin.join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let runs = dir.join("runs");
        write(
            "ffmpeg",
            format!(
                "#!/bin/sh\nfor a; do last=$a; done\ncase \"$*\" in\n*\" -h \"*) name=${{last#encoder=}}; case \" {encoders} \" in *\" $name \"*) echo \"Encoder $name stand-in:\";; *) echo \"Codec '$name' is not recognized by FFmpeg.\";; esac; exit 0;;\n-version) echo ffmpeg version stand-in; exit 0;;\n*\" -progress \"*) echo out_time_us=1000000; echo out_time_us=30000000; echo progress=end; exit 0;;\nesac\necho run >> '{}'\nsleep {delay}\nout=${{last#file:}}\nprintf '{head}' > \"$out\"\n",
                runs.display()
            ),
        );
        write("ffprobe", format!("#!/bin/sh\ncase \"$*\" in *preview.*) printf 'codec_type=audio\\ncodec_type=video\\nduration={copy_seconds}\\n';; *) printf '{source}';; esac\n"));
        move |name: &str| Some(bin.join(name)).filter(|p| p.is_file())
    }

    #[cfg(unix)]
    fn runs(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("runs")).map(|s| s.lines().count()).unwrap_or(0)
    }

    #[cfg(unix)]
    const ID3: &str = "ID3\\004\\000\\000\\000\\000\\000\\000";
    #[cfg(unix)]
    const A_MINUTE_OF_SOUND: &str = "codec_type=audio\\nduration=60.0\\n";

    #[cfg(unix)]
    #[test]
    fn a_whole_copy_is_kept_as_the_preview_and_one_cut_short_or_killed_never() {
        let dir = scratch("stand-in");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let voice = file(&dir, "voice.ogg", b"OggS", 64 << 10);
        let att = meta(&voice, "audio/ogg", AttachmentClass::Audio, "voice.ogg");

        let whole = dir.join("whole");
        let made = make(&att, &uploads, &stand_ins(&whole, "libmp3lame libx264", ID3, 0, A_MINUTE_OF_SOUND, "59.9"), MEDIA_TOTAL, &Cancel::default()).expect("a whole MP3 is kept");
        assert_eq!((made.purpose.as_str(), made.mime.as_str()), ("preview", "audio/mpeg"));
        assert!(made.path.ends_with("voice-preview.mp3"), "{}", made.path);
        assert!(made.size <= MEDIA_PREVIEW_MOST);
        assert_eq!(runs(&whole), 1);

        // No MP3 encoder: a WAV, never an MP3 asked of an encoder it lacks.
        let wav = dir.join("wav");
        assert_eq!(make(&att, &uploads, &stand_ins(&wav, "libx264", "RIFF\\000\\000\\000\\000WAVEfmt ", 0, A_MINUTE_OF_SOUND, "60.0"), MEDIA_TOTAL, &Cancel::default()).map(|d| d.mime), Some("audio/wav".to_owned()));

        let short = dir.join("short");
        assert_eq!(make(&att, &uploads, &stand_ins(&short, "libmp3lame", ID3, 0, A_MINUTE_OF_SOUND, "20.0"), MEDIA_TOTAL, &Cancel::default()), None, "a copy cut short is never kept");
        assert_eq!(runs(&short), 1, "and nothing else is tried in its place");

        let wrong = dir.join("wrong");
        assert_eq!(make(&att, &uploads, &stand_ins(&wrong, "libmp3lame", "not audio", 0, A_MINUTE_OF_SOUND, "60.0"), MEDIA_TOTAL, &Cancel::default()), None, "a copy that is not what was asked for is never kept");

        // One that hangs is killed within the time it has, and never tried
        // again under another encoder.
        let slow = dir.join("slow");
        let start = Instant::now();
        assert_eq!(make(&att, &uploads, &stand_ins(&slow, "libmp3lame", ID3, 30, A_MINUTE_OF_SOUND, "60.0"), Duration::from_secs(2), &Cancel::default()), None);
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        assert_eq!(runs(&slow), 1);

        // A length the container does not say: measured (the stand-in
        // says 30 s), then copied whole.
        let unknown = dir.join("unknown");
        let made = make(&att, &uploads, &stand_ins(&unknown, "libmp3lame", ID3, 0, "codec_type=audio\\nduration=N/A\\n", "29.9"), MEDIA_TOTAL, &Cancel::default());
        assert_eq!(made.map(|d| d.mime), Some("audio/mpeg".to_owned()));
        assert_eq!(runs(&unknown), 1);
        // Nor measured: none, nothing encoded.
        let unmeasured = dir.join("unmeasured");
        let tools = stand_ins(&unmeasured, "libmp3lame", ID3, 0, "codec_type=audio\\nduration=N/A\\n", "60.0");
        let script = unmeasured.join("bin").join("ffmpeg");
        let said = std::fs::read_to_string(&script).unwrap().replace("echo out_time_us=1000000; echo out_time_us=30000000;", "echo out_time_us=N/A;");
        std::fs::write(&script, said).unwrap();
        assert_eq!(make(&att, &uploads, &tools, MEDIA_TOTAL, &Cancel::default()), None);
        assert_eq!(runs(&unmeasured), 0);

        // With no FFmpeg at all: none, and nothing left behind.
        assert_eq!(make(&att, &uploads, &|_| None, MEDIA_TOTAL, &Cancel::default()), None);
        let left: Vec<_> = std::fs::read_dir(uploads.join(INCOMING)).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");

        // Written into a folder instead, under its own name.
        let out = dir.join("staged");
        let (path, size) = into(&att, &out, &stand_ins(&dir.join("into"), "libmp3lame", ID3, 0, A_MINUTE_OF_SOUND, "59.9"), MEDIA_TOTAL, &Cancel::default()).expect("made beside the copy");
        assert_eq!(path, out.join("voice-preview.mp3"));
        assert_eq!(size, std::fs::metadata(&path).unwrap().len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An FFmpeg that is found but cannot start (its libraries gone in an
    /// upgrade) is as none at all, either of the two: nothing is said of the
    /// file. One that starts and makes none of it is a try.
    #[cfg(unix)]
    #[test]
    fn an_ffmpeg_that_cannot_start_is_none_and_never_a_try() {
        use super::super::{make_media_preview_with, MediaPreview};
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("broken");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let voice = file(&dir, "voice.ogg", b"OggS", 64 << 10);
        let att = meta(&voice, "audio/ogg", AttachmentClass::Audio, "voice.ogg");
        let tools = stand_ins(&dir.join("good"), "libmp3lame", ID3, 0, A_MINUTE_OF_SOUND, "60.0");
        let broken = dir.join("broken");
        std::fs::write(&broken, "#!/bin/sh\necho 'Library not loaded: libx265.dylib' >&2\nexit 134\n").unwrap();
        std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
        for gone in ["ffmpeg", "ffprobe"] {
            let find = |name: &str| if name == gone { Some(broken.clone()) } else { tools(name) };
            assert_eq!(make_media_preview_with(&att, &uploads, &find, &Cancel::default()), MediaPreview::NoConverter, "{gone}");
        }
        assert_eq!(runs(&dir.join("good")), 0, "nothing tried with half of it");
        assert!(matches!(make_media_preview_with(&att, &uploads, &tools, &Cancel::default()), MediaPreview::Made(_)));
        let useless = stand_ins(&dir.join("useless"), "libmp3lame", "not audio", 0, A_MINUTE_OF_SOUND, "60.0");
        assert_eq!(make_media_preview_with(&att, &uploads, &useless, &Cancel::default()), MediaPreview::NotMade);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Writes `body` as a program `name` in `dir`.
    #[cfg(unix)]
    fn program(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// An FFmpeg of this machine's that cannot start, or its FFprobe, gives
    /// way to the pair the hub installed; one that starts is the one used,
    /// the hub's never asked; and with neither running there is none.
    #[cfg(unix)]
    #[test]
    fn a_broken_ffmpeg_on_path_gives_way_to_the_hubs_own() {
        use super::super::{make_media_preview_of, MediaPreview};
        let dir = scratch("second");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let voice = file(&dir, "voice.ogg", b"OggS", 64 << 10);
        let att = meta(&voice, "audio/ogg", AttachmentClass::Audio, "voice.ogg");
        let asked = dir.join("asked");
        let broken = program(&dir, "broken", &format!("#!/bin/sh\necho asked >> '{}'\nexit 134\n", asked.display()));
        let own = stand_ins(&dir.join("own"), "libmp3lame", ID3, 0, A_MINUTE_OF_SOUND, "60.0");
        let hubs = stand_ins(&dir.join("hubs"), "libmp3lame", ID3, 0, A_MINUTE_OF_SOUND, "60.0");
        for (n, gone) in ["ffmpeg", "ffprobe"].into_iter().enumerate() {
            let half = |name: &str| if name == gone { Some(broken.clone()) } else { own(name) };
            assert!(matches!(make_media_preview_of(&att, &uploads, &[&half, &hubs], MEDIA_TOTAL, &Cancel::default()), MediaPreview::Made(_)), "{gone}");
            assert_eq!((runs(&dir.join("own")), runs(&dir.join("hubs"))), (0, n + 1), "{gone}: made by the hub's");
        }
        assert!(matches!(make_media_preview_of(&att, &uploads, &[&own, &hubs], MEDIA_TOTAL, &Cancel::default()), MediaPreview::Made(_)));
        assert_eq!((runs(&dir.join("own")), runs(&dir.join("hubs"))), (1, 2), "one that runs is used");
        // The same broken pair found by both is asked once.
        std::fs::remove_file(&asked).unwrap();
        let neither = |_: &str| Some(broken.clone());
        assert_eq!(make_media_preview_of(&att, &uploads, &[&neither, &neither], MEDIA_TOTAL, &Cancel::default()), MediaPreview::NoConverter);
        assert_eq!(std::fs::read_to_string(&asked).unwrap().lines().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Finding an FFmpeg that runs is within the time a copy has: ones that
    /// hang as they say their version take it all, and nothing is said of
    /// the file.
    #[cfg(unix)]
    #[test]
    fn asking_ffmpeg_its_version_is_within_the_time_a_copy_has() {
        use super::super::{make_media_preview_of, MediaPreview};
        let dir = scratch("hangs");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let voice = file(&dir, "voice.ogg", b"OggS", 64 << 10);
        let att = meta(&voice, "audio/ogg", AttachmentClass::Audio, "voice.ogg");
        let (one, two) = (program(&dir, "one", "#!/bin/sh\nexec sleep 30\n"), program(&dir, "two", "#!/bin/sh\nexec sleep 30\n"));
        let start = Instant::now();
        let (first, second) = (|_: &str| Some(one.clone()), |_: &str| Some(two.clone()));
        assert_eq!(make_media_preview_of(&att, &uploads, &[&first, &second], Duration::from_secs(1), &Cancel::default()), MediaPreview::NoConverter);
        assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With no time at all nothing is started, not even to be killed at once.
    #[cfg(unix)]
    #[test]
    fn with_no_time_left_a_probe_is_never_started() {
        let dir = scratch("no-time");
        let asked = dir.join("asked");
        let marks = program(&dir, "marks", &format!("#!/bin/sh\ntouch '{}'\necho said\n", asked.display()));
        let said = |limit| said_by(&mut Command::new(&marks), limit, VERSION_SAID_MOST, &Cancel::default());
        for _ in 0..5 {
            assert_eq!(said(Duration::ZERO), None);
        }
        std::thread::sleep(Duration::from_millis(200));
        assert!(!asked.exists(), "never started");
        // (Busy for an instant while another test starts a process.)
        let ran = (0..20).find_map(|_| said(PROBE_FOR).or_else(|| { std::thread::sleep(Duration::from_millis(50)); None }));
        assert_eq!(ran.as_deref(), Some("said\n"), "the premise: it runs, given the time");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An `ffmpeg` that is a wrapper script: what it started goes with it,
    /// when it is killed past its time or cancelled, and when it ends and
    /// leaves that running, so what holds its output open never holds up
    /// whoever reads it.
    #[cfg(unix)]
    #[test]
    fn what_a_wrapper_script_started_is_killed_with_it() {
        let dir = scratch("wrapper");
        let gone = |pid: i32| {
            // SAFETY: signal 0 only asks whether the process is there.
            let there = || unsafe { libc::kill(pid, 0) } == 0;
            let start = Instant::now();
            // (A zombie until whoever took it over reaps it.)
            let zombie = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit(')').next().is_some_and(|rest| rest.trim_start().starts_with('Z')));
            while there() && !zombie() {
                if start.elapsed() > Duration::from_secs(5) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            true
        };
        for (name, ends, cancelled) in [("killed", "wait", false), ("cancelled", "wait", true), ("left", "echo said", false)] {
            let started = dir.join(format!("{name}.pid"));
            let wrapper = program(&dir, name, &format!("#!/bin/sh\nsleep 60 &\necho $! > '{0}.part'\nmv '{0}.part' '{0}'\n{ends}\n", started.display()));
            let cancel = Cancel::default();
            let start = Instant::now();
            let said = std::thread::scope(|scope| {
                let limit = if cancelled { Duration::from_secs(40) } else { Duration::from_secs(3) };
                let (wrapper, cancel, started) = (&wrapper, &cancel, &started);
                let saying = scope.spawn(move || {
                    // (Busy for an instant while another test starts a process.)
                    for _ in 0..20 {
                        let said = said_by(&mut Command::new(wrapper), limit, VERSION_SAID_MOST, cancel);
                        if said.is_some() || started.exists() {
                            return said;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    None
                });
                while cancelled && !started.exists() {
                    assert!(start.elapsed() < Duration::from_secs(20), "{name}: it never started");
                    std::thread::sleep(Duration::from_millis(10));
                }
                if cancelled {
                    cancel.cancel();
                }
                saying.join().unwrap()
            });
            assert!(start.elapsed() < Duration::from_secs(30), "{name}: held up by what it started: {:?}", start.elapsed());
            assert_eq!(said.as_deref(), (name == "left").then_some("said\n"), "{name}");
            let pid: i32 = std::fs::read_to_string(&started).unwrap().trim().parse().unwrap();
            assert!(gone(pid), "{name}: what it started runs on");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A clip with a picture is never made its sound alone, though that
    /// would fit where the clip does not: its audio copy would be given to a
    /// model as the whole of it.
    #[cfg(unix)]
    #[test]
    fn a_clip_with_a_picture_is_never_made_a_recording() {
        let dir = scratch("picture");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let clip = file(&dir, "clip.webm", b"\x1a\x45\xdf\xa3", 40 << 10);
        let att = meta(&clip, "video/webm", AttachmentClass::Video, "clip.webm");
        // 40 minutes: an MP3 of it fits, a picture at the least rate does not.
        assert!(recipe(Kind::Audio, 2400.0, true, true).is_some() && recipe(Kind::Video, 2400.0, true, true).is_none());
        let source = "codec_type=video\\nDISPOSITION:attached_pic=0\\ncodec_type=audio\\nduration=2400.0\\n";
        let tools = stand_ins(&dir.join("t"), "libmp3lame libx264", ID3, 0, source, "2400.0");
        assert_eq!(make(&att, &uploads, &tools, MEDIA_TOTAL, &Cancel::default()), None);
        assert_eq!(runs(&dir.join("t")), 0, "nothing encoded");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cancelled as it encodes: killed at once, long before its time is up,
    /// nothing kept or left behind, and said apart from a copy that could
    /// not be made. Cancelled before it began, nothing runs.
    #[cfg(unix)]
    #[test]
    fn a_conversion_cancelled_ends_at_once_and_says_nothing_of_the_file() {
        use super::super::{make_media_preview_with, MediaPreview};
        let dir = scratch("cancelled");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let voice = file(&dir, "voice.ogg", b"OggS", 64 << 10);
        let att = meta(&voice, "audio/ogg", AttachmentClass::Audio, "voice.ogg");
        let slow = dir.join("slow");
        let tools = stand_ins(&slow, "libmp3lame", ID3, 30, A_MINUTE_OF_SOUND, "60.0");
        let cancel = Cancel::default();
        let start = Instant::now();
        std::thread::scope(|scope| {
            let making = scope.spawn(|| make_media_preview_with(&att, &uploads, &|name: &str| Some(slow.join("bin").join(name)), &cancel));
            while runs(&slow) == 0 {
                assert!(start.elapsed() < Duration::from_secs(20), "it never began to encode");
                std::thread::sleep(Duration::from_millis(10));
            }
            cancel.cancel();
            assert_eq!(making.join().unwrap(), MediaPreview::Cancelled);
        });
        assert!(start.elapsed() < Duration::from_secs(25), "{:?}", start.elapsed());
        let left: Vec<_> = std::fs::read_dir(uploads.join(INCOMING)).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(make_media_preview_with(&att, &uploads, &tools, &cancel), MediaPreview::Cancelled);
        assert_eq!(into(&att, &dir.join("staged"), &tools, MEDIA_TOTAL, &cancel), None);
        assert_eq!(runs(&slow), 1, "nothing more was run");
        // Not even asked its version, nor a turn waited for.
        let asked = dir.join("asked");
        let marks = program(&dir, "marks", &format!("#!/bin/sh\ntouch '{}'\n", asked.display()));
        assert_eq!(make_media_preview_with(&att, &uploads, &|_| Some(marks.clone()), &cancel), MediaPreview::Cancelled);
        assert!(!answers(&marks, Instant::now() + PROBE_FOR, &cancel) && !asked.exists());
        assert!(answers(&marks, Instant::now() + PROBE_FOR, &Cancel::default()) && asked.exists(), "the premise: it runs");
        let dropped = Cancel::default();
        drop(dropped.on_drop());
        assert!(dropped.cancelled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A browser's voice note: a WebM with sound alone and no length said.
    /// Measured, and made an MP3.
    #[cfg(unix)]
    #[test]
    fn a_webm_with_no_length_and_no_picture_is_measured_and_made_a_recording() {
        let dir = scratch("webm");
        let uploads = dir.join("uploads");
        std::fs::create_dir_all(&uploads).unwrap();
        let note = file(&dir, "note.webm", b"\x1a\x45\xdf\xa3", 40 << 10);
        let att = meta(&note, "video/webm", AttachmentClass::Video, "note.webm");
        let tools = stand_ins(&dir.join("t"), "libmp3lame libx264", ID3, 0, "codec_type=audio\\nduration=N/A\\n", "29.8");
        let made = make(&att, &uploads, &tools, MEDIA_TOTAL, &Cancel::default()).expect("a recording's copy");
        assert_eq!(made.mime, "audio/mpeg");
        assert!(made.path.ends_with("note-preview.mp3"), "{}", made.path);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
