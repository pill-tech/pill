//! A Parakeet model kept loaded between recordings, in a child process of
//! the hub's own, crash-isolated from it.
//!
//! It is run as `pill-dictation-worker`, the program beside `pill-hub`, or,
//! where that is not installed (a hub run from its sources, an older
//! install), as `pill-hub dictation-worker`: the same code, started the same
//! way.
//!
//! It is a program of its own for macOS's sake. There every program of
//! Pill's has the hardened runtime, whose library validation refuses
//! sherpa-onnx's libraries: they are signed by no team. The hub holds the
//! member's keys and record, so it never gives that up. This program holds
//! nothing, and alone is signed to do without it
//! (`pill-dictation-worker.entitlements`); in its place it checks the two
//! libraries itself, against the SHA-256 of each ([`pins`]).
//!
//! The hub starts it with `--lib <path>` and anonymous pipes for standard
//! input and output and nothing else: no port, no socket, no scratch file.
//! It loads `k2-fsa/sherpa-onnx`'s C library (`libsherpa-onnx-c-api`, the
//! pinned v2.0.3, and the `libonnxruntime` beside it) with `dlopen`,
//! refuses any other version ([`ABI_VERSION`]), and then speaks one JSON
//! line at a time:
//!
//! 1. `{"op":"init","encoder":..,"decoder":..,"joiner":..,"tokens":..,
//!    "threads":N,"model_type":"nemo_transducer","provider":"cpu"}`,
//!    answered `{"ok":true}` once the recognizer is made (or
//!    `{"ok":false,"error":..}`, and it exits);
//! 2. then, until standard input ends, `{"op":"transcribe","id":I,
//!    "sample_rate":16000,"samples":N}` followed by exactly `N` little-endian
//!    `f32` samples (`N * 4` bytes), answered `{"ok":true,"id":I,"text":..}`:
//!    the hub's own id for the recording back with its words, so an answer
//!    is never taken for another recording's. The same recognizer serves
//!    every recording. With `"again":true` in the request, a recording that
//!    is read again ([`doubted`], [`again`]) first has the line
//!    `{"ok":true,"id":I,"again":M}` written of it, `M` the samples about to
//!    be read: the hub gives those their own time. An answer without the
//!    words of some halves ([`Words::dropped`]) says how many, in `dropped`.
//!
//! Standard input ending (the hub gone, or the pipe closed to reap it) ends
//! the worker: the recognizer is destroyed and it exits 0.
//!
//! Before any library is loaded, the protocol's standard output is moved
//! to a descriptor of its own and descriptor 1 pointed at standard error,
//! so nothing a C or C++ library prints can ever be read as an answer.
//!
//! `--check-lib <path>` loads the library the same way, checks its version
//! and every symbol, and answers `{"ok":true,"version":"2.0.3"}`: how the hub
//! checks a library it installs before it is kept.

use std::ffi::{c_char, c_void, CStr, CString};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{json, Value};

pub mod pins;

/// The hub's hidden subcommand for the worker, which `pill-dictation-worker`
/// takes before its arguments too.
pub const SUBCOMMAND: &str = "dictation-worker";

/// The only `SherpaOnnxGetVersionStr()` the structures here match.
pub const ABI_VERSION: &str = "2.0.3";

/// How the model's output is searched for words, by the library's own name
/// for it. Its `greedy_search` now and then passes over the first words of a
/// recording, or those after a pause, and then writes nothing down for a
/// minute or to the end: clear speech comes back as no words, and no error.
/// The full model does it as the int8 one does.
pub const SEARCH: &str = "modified_beam_search";
/// How many readings [`SEARCH`] keeps at once. With this and [`TOKEN_REWARD`],
/// of 42 cuts of LibriSpeech's recordings, 27 of which `greedy_search` lost a
/// tenth or more of, the int8 model lost none (the full one, 3 for 16). Four
/// do no better.
pub const SEARCH_PATHS: i32 = 3;
/// The stream option for what each piece of a word adds to a reading's
/// score: with none, one that leaves a sentence out can win. Only a
/// recording [`rewarded`] says so of is given it.
pub const TOKEN_REWARD_OPTION: &str = "length_reward";
/// Its value.
pub const TOKEN_REWARD: &str = "0.3";
/// How long a recording is, in seconds, from which it is given
/// [`TOKEN_REWARD`]. In a shorter one with no speech in it the reward writes
/// down a sentence nobody said: of 240 five-second sounds (a cough, a laugh,
/// rain) in 54, against 1 without it.
pub const TOKEN_REWARD_SECS: u64 = 30;

/// Whether a recording of `samples` at `rate` is long enough for
/// [`TOKEN_REWARD`].
pub fn rewarded(samples: u64, rate: u32) -> bool {
    samples >= TOKEN_REWARD_SECS * u64::from(rate)
}

/// The longest recording, in seconds, whose words may be [`doubted`]. In one
/// this short the model now and then hears a word in a sound that is none:
/// of 120 two-second coughs, laughs and breaths, 43 came back as one
/// ("Yeah." 28 times); of the same sounds at ten seconds, none.
pub const DOUBTED_SECS: u64 = 5;
/// The mean score of a reading's tokens (each the log of how likely the model
/// held it) under which the model was not sure of its words ([`unsure`]).
///
/// What reading such a recording again ([`doubted`]) saves and costs, measured
/// on short clips (board `#102704`, `#102709`):
/// - Saves: of 1,383 clips of noise, those given words fell from 255 to 36.
/// - Costs: of 1,138 clips of real speech written down right, 17 came back
///   empty, over half of them a short answer ("no", "yeah", "right"); of all
///   1,715 such clips given any words, right or wrong, 112 did.
///
/// At -0.4 one more right clip is kept, and 12 more of noise are given words.
/// A lost word shows as nothing heard, and is said again; an invented "Yeah."
/// reads as an answer nobody gave. Measure both before changing this.
pub const DOUBTED_UNDER: f64 = -0.3;
/// The quiet put before what is read a second time, and after it, in
/// milliseconds: a [`doubted`] recording, or each half of one [`halved`]. Amid
/// it a sound that is no speech is no longer heard as a word. A few seconds of
/// speech now and then are not heard either, which is why of short recordings
/// only a doubted one is read so, and only for whether it holds any words.
pub const QUIET_MS: (u32, u32) = (500, 1_000);

/// Whether a recording of `samples` at `rate` is short enough for its words to
/// be [`doubted`].
pub fn short(samples: u64, rate: u32) -> bool {
    samples <= DOUBTED_SECS * u64::from(rate)
}

/// Whether the model was not sure of the words whose tokens scored `scores`.
/// With none there is nothing to tell by.
pub fn unsure(scores: &[f64]) -> bool {
    !scores.is_empty() && scores.iter().sum::<f64>() / (scores.len() as f64) < DOUBTED_UNDER
}

/// Whether the words of a recording of `samples` at `rate`, whose tokens
/// scored `scores`, may be of no speech at all: it is [`short`] and the model
/// was [`unsure`] of them. Then it is read again amid quiet ([`quiet`]), and
/// keeps its words only where that reading has any.
pub fn doubted(samples: u64, rate: u32, scores: &[f64]) -> bool {
    short(samples, rate) && unsure(scores)
}

/// How many samples of [`QUIET_MS`] go before what is read again at `rate`,
/// and how many after it.
pub fn quiet(rate: u32) -> (usize, usize) {
    let of = |ms: u32| (u64::from(rate) * u64::from(ms) / 1_000) as usize;
    (of(QUIET_MS.0), of(QUIET_MS.1))
}

/// `samples` at `rate` with [`quiet`] around them.
fn amid_quiet(rate: u32, samples: &[f32]) -> Vec<f32> {
    let (before, after) = quiet(rate);
    let mut amid = vec![0.0; before + samples.len() + after];
    amid[before..before + samples.len()].copy_from_slice(samples);
    amid
}

/// How long a recording is, in seconds, that is read again in two halves
/// ([`halved`]) where no words were heard in it, or none in a stretch of it
/// ([`UNHEARD_SECS`]). Clear speech now and then comes back as none, with
/// [`TOKEN_REWARD`] too, and as all of its words once it begins or ends a few
/// hundredths of a second elsewhere. Of 163 cuts of four passages of
/// LibriSpeech test-clean that it happens in, 42 came back as none, and so
/// read none did, with 24 words wrong of 2,404. Of 800 recordings of 15 to
/// 41 s put together from ESC-50's sounds without speech, halves read without
/// quiet around them had made-up words in 7, and amid it in none.
///
/// From the first on, neither half is [`short`]. Up to the last, neither is
/// [`rewarded`], the quiet around it included: a half that was, of a minute of
/// chainsaws, came back as "Warcraft" 45 times. No longer recording of speech
/// was heard as nothing: the longest that was is 41 s.
pub const HALVED_SECS: std::ops::RangeInclusive<u64> = 15..=42;

/// Where to cut `samples` at `rate`, in which words were missed, for its two
/// halves to be read instead: the middle of the quietest 50 ms of its middle
/// third (the nearest to its own middle, of those as quiet). `None` for one
/// not of [`HALVED_SECS`].
pub fn halved(samples: &[f32], rate: u32) -> Option<usize> {
    let (n, rate) = (samples.len(), rate as usize);
    if n < *HALVED_SECS.start() as usize * rate || n > *HALVED_SECS.end() as usize * rate {
        return None;
    }
    let (from, window) = (n / 3, rate / 20);
    let loud = |of: &[f32]| of.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
    samples[from..n - from]
        .chunks_exact(window)
        .enumerate()
        .map(|(i, of)| (loud(of), from + i * window + window / 2))
        .min_by(|(a, at), (b, bt)| a.total_cmp(b).then(at.abs_diff(n / 2).cmp(&bt.abs_diff(n / 2))))
        .map(|(_, at)| at)
}

/// The words of a recording, as they are answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub text: String,
    /// How many of its halves had words that were left out of `text`, the
    /// model being [`unsure`] of them ([`joined`]).
    pub dropped: usize,
}

/// What was heard in the two halves of a recording ([`halved`]), as one,
/// without the words of a half the model was [`unsure`] of: a sound that is no
/// speech is now and then heard as a word amid quiet too.
pub fn joined(halves: [Heard; 2]) -> Words {
    let mut dropped = 0;
    let kept = halves.map(|half| {
        let text = half.text.trim();
        let drop = !text.is_empty() && unsure(&half.scores);
        dropped += usize::from(drop);
        if drop { String::new() } else { text.to_owned() }
    });
    Words { text: kept.join(" ").trim().to_owned(), dropped }
}

/// How many seconds of sound with no word written of it, in one stretch of a
/// recording, say that words of it may be missing ([`unheard`]). Now and then
/// clear speech comes back without most of its words, and the rest as sure as
/// ever, so only their times tell. Of 3,388 cuts of 15 to 42 s of LibriSpeech
/// test-clean's 40 speakers, 5 have such a stretch, of 2.3 to 15 s, and lack 6
/// to 44 words that their halves have; no other has one over 1.1 s. Speech
/// amid ESC-50's sounds often has one, and mostly lacks nothing, which
/// [`UNHEARD_TOKENS`] is for.
pub const UNHEARD_SECS: f64 = 1.5;
/// How many tokens its halves must have in such a stretch for what they say
/// to be taken instead ([`Again::words`]). Of 3,999 recordings, those above
/// and some of speech amid sounds, 218 are read again and 31 have their
/// halves' words, each with more of them right than before. With 3 tokens
/// enough, 1 of 33 had fewer right, or more wrong; with 1 enough, 20 of 69.
pub const UNHEARD_TOKENS: usize = 5;

/// The stretch of `samples` at `rate`, in seconds from their start, in which
/// the most sound has no word written of it: between two of the tokens, which
/// begin at `times`, or before the first or after the last. Sound is each
/// 50 ms within 20 dB of the recording's loud ones (its 90th percentile), so a
/// pause is none. `None` where that is less than [`UNHEARD_SECS`] of it, or
/// where there are no `times` to tell by.
pub fn unheard(samples: &[f32], rate: u32, times: &[f64]) -> Option<std::ops::Range<f64>> {
    let window = rate as usize / 20;
    if times.is_empty() || window == 0 {
        return None;
    }
    let loud: Vec<f64> = samples.chunks(window).map(|of| of.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / of.len() as f64).collect();
    let mut sorted = loud.clone();
    sorted.sort_by(f64::total_cmp);
    let least = sorted.get(loud.len() * 9 / 10)? / 100.0;
    let window = window as f64 / f64::from(rate);
    let end = loud.len() as f64 * window;
    let mut edges: Vec<f64> = times.iter().copied().chain([0.0, end]).filter(|at| (0.0..=end).contains(at)).collect();
    edges.sort_by(f64::total_cmp);
    edges
        .windows(2)
        .map(|edge| {
            let [from, to] = [edge[0], edge[1]].map(|at| ((at / window) as usize).min(loud.len()));
            (loud[from..to].iter().filter(|of| **of > least).count() as f64 * window, edge[0]..edge[1])
        })
        .max_by(|(a, _), (b, _)| a.total_cmp(b))
        .filter(|(secs, _)| *secs >= UNHEARD_SECS)
        .map(|(_, stretch)| stretch)
}

/// How a recording is read again in two halves, each amid quiet.
#[derive(Clone, Debug, PartialEq)]
pub struct Again {
    /// Where its second half begins, in samples.
    pub cut: usize,
    /// The stretch of it with no word written of it ([`unheard`]): `None`
    /// where the whole of it has none.
    pub unheard: Option<std::ops::Range<f64>>,
}

/// Whether `samples` at `rate`, in which the model `heard` this, are read
/// again in two halves, and how: where they are [`halved`], and no words, or
/// not all of them ([`unheard`]), were heard.
pub fn again(samples: &[f32], rate: u32, heard: &Heard) -> Option<Again> {
    let cut = halved(samples, rate)?;
    if heard.text.trim().is_empty() {
        return Some(Again { cut, unheard: None });
    }
    unheard(samples, rate, &heard.times).map(|unheard| Again { cut, unheard: Some(unheard) })
}

impl Again {
    /// The words of a recording at `rate` whose whole was `heard` so and whose
    /// two halves so: those of the halves ([`joined`]) where the whole has
    /// none, or where they are [`fuller`](Self::fuller). Halves are only
    /// [`dropped`](Words::dropped) from their own words, never from the whole's.
    pub fn words(&self, rate: u32, heard: Heard, halves: [Heard; 2]) -> Words {
        if self.fuller(rate, &heard, &halves) { joined(halves) } else { Words { text: heard.text, dropped: 0 } }
    }

    /// Whether the halves have words the whole lacks: at least
    /// [`UNHEARD_TOKENS`] tokens in its stretch without any, and more than it
    /// in all. A half the model was [`unsure`] of counts for nothing, as in
    /// [`joined`].
    fn fuller(&self, rate: u32, heard: &Heard, halves: &[Heard; 2]) -> bool {
        let Some(unheard) = &self.unheard else { return true };
        let (before, cut) = (f64::from(QUIET_MS.0) / 1_000.0, self.cut as f64 / f64::from(rate));
        let sure = halves.iter().zip([0.0, cut]).filter(|(half, _)| !unsure(&half.scores));
        let times: Vec<f64> = sure.flat_map(|(half, from)| half.times.iter().map(move |at| at - before + from)).collect();
        times.len() > heard.times.len() && times.iter().filter(|at| unheard.contains(at)).count() >= UNHEARD_TOKENS
    }
}

/// The scores of a result's tokens, in the JSON sherpa-onnx writes of it:
/// none where it says none.
pub fn scores(result: &Value) -> Vec<f64> {
    result["ys_log_probs"].as_array().map(|all| all.iter().filter_map(Value::as_f64).collect()).unwrap_or_default()
}

/// When each of a result's tokens begins, in seconds, in the same JSON: none
/// where it does not say so.
pub fn times(result: &Value) -> Vec<f64> {
    result["timestamps"].as_array().map(|all| all.iter().filter_map(Value::as_f64).collect()).unwrap_or_default()
}

/// The most samples one recording may hold: ten minutes at 16 kHz. The hub
/// hands a longer one over in segments of about five
/// (`pill_hub::dictation::SEGMENT_SECS`), so the worker never holds hours.
pub const SAMPLES_MOST: u64 = 600 * 16_000;

/// The rates a recording may come at.
pub const RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// The longest line read from the hub.
const LINE_MOST: u64 = 64 * 1024;

/// The ONNX Runtime library loaded first, beside the C library, so the C
/// library finds it whatever its own search path says.
#[cfg(target_os = "macos")]
pub const ORT_NAMES: &[&str] = &["libonnxruntime.dylib"];
#[cfg(all(unix, not(target_os = "macos")))]
pub const ORT_NAMES: &[&str] = &["libonnxruntime.so"];
#[cfg(windows)]
pub const ORT_NAMES: &[&str] = &["onnxruntime.dll"];

// ------------------------------------------------------------- the ABI
//
// `sherpa-onnx/c-api/c-api.h` at v2.0.3, field for field: every structure
// `SherpaOnnxOfflineRecognizerConfig` holds, in order, with C's own types.
// It is zeroed whole first (null pointers and zeros are the library's
// defaults), then the fields a NeMo transducer needs are set.

type CStrPtr = *const c_char;

/// `SherpaOnnxFeatureConfig`.
#[repr(C)]
pub struct FeatureConfig {
    pub sample_rate: i32,
    pub feature_dim: i32,
}

/// `SherpaOnnxOfflineTransducerModelConfig`.
#[repr(C)]
pub struct TransducerModelConfig {
    pub encoder: CStrPtr,
    pub decoder: CStrPtr,
    pub joiner: CStrPtr,
}

/// Every model configuration of one file alone: `Paraformer`,
/// `NemoEncDecCtc`, `Tdnn`, `Dolphin`, `ZipformerCtc`, `WenetCtc`,
/// `OmnilingualAsrCtc`, `MedAsrCtc`, `FireRedAsrCtc` (`const char *model`).
#[repr(C)]
pub struct OneFileModelConfig {
    pub model: CStrPtr,
}

/// `SherpaOnnxOfflineWhisperModelConfig`.
#[repr(C)]
pub struct WhisperModelConfig {
    pub encoder: CStrPtr,
    pub decoder: CStrPtr,
    pub language: CStrPtr,
    pub task: CStrPtr,
    pub tail_paddings: i32,
    pub enable_token_timestamps: i32,
    pub enable_segment_timestamps: i32,
}

/// `SherpaOnnxOfflineSenseVoiceModelConfig`.
#[repr(C)]
pub struct SenseVoiceModelConfig {
    pub model: CStrPtr,
    pub language: CStrPtr,
    pub use_itn: i32,
}

/// `SherpaOnnxOfflineMoonshineModelConfig`.
#[repr(C)]
pub struct MoonshineModelConfig {
    pub preprocessor: CStrPtr,
    pub encoder: CStrPtr,
    pub uncached_decoder: CStrPtr,
    pub cached_decoder: CStrPtr,
    pub merged_decoder: CStrPtr,
}

/// `SherpaOnnxOfflineFireRedAsrModelConfig`.
#[repr(C)]
pub struct FireRedAsrModelConfig {
    pub encoder: CStrPtr,
    pub decoder: CStrPtr,
}

/// `SherpaOnnxOfflineCanaryModelConfig`.
#[repr(C)]
pub struct CanaryModelConfig {
    pub encoder: CStrPtr,
    pub decoder: CStrPtr,
    pub src_lang: CStrPtr,
    pub tgt_lang: CStrPtr,
    pub use_pnc: i32,
}

/// `SherpaOnnxOfflineFunASRNanoModelConfig`.
#[repr(C)]
pub struct FunAsrNanoModelConfig {
    pub encoder_adaptor: CStrPtr,
    pub llm: CStrPtr,
    pub embedding: CStrPtr,
    pub tokenizer: CStrPtr,
    pub system_prompt: CStrPtr,
    pub user_prompt: CStrPtr,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub language: CStrPtr,
    pub itn: i32,
    pub hotwords: CStrPtr,
}

/// `SherpaOnnxOfflineQwen3ASRModelConfig`.
#[repr(C)]
pub struct Qwen3AsrModelConfig {
    pub conv_frontend: CStrPtr,
    pub encoder: CStrPtr,
    pub decoder: CStrPtr,
    pub tokenizer: CStrPtr,
    pub max_total_len: i32,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub hotwords: CStrPtr,
}

/// `SherpaOnnxOfflineCohereTranscribeModelConfig`.
#[repr(C)]
pub struct CohereTranscribeModelConfig {
    pub encoder: CStrPtr,
    pub decoder: CStrPtr,
    pub language: CStrPtr,
    pub use_punct: i32,
    pub use_itn: i32,
}

/// `SherpaOnnxOfflineModelConfig`.
#[repr(C)]
pub struct ModelConfig {
    pub transducer: TransducerModelConfig,
    pub paraformer: OneFileModelConfig,
    pub nemo_ctc: OneFileModelConfig,
    pub whisper: WhisperModelConfig,
    pub tdnn: OneFileModelConfig,
    pub tokens: CStrPtr,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: CStrPtr,
    pub model_type: CStrPtr,
    pub modeling_unit: CStrPtr,
    pub bpe_vocab: CStrPtr,
    pub telespeech_ctc: CStrPtr,
    pub sense_voice: SenseVoiceModelConfig,
    pub moonshine: MoonshineModelConfig,
    pub fire_red_asr: FireRedAsrModelConfig,
    pub dolphin: OneFileModelConfig,
    pub zipformer_ctc: OneFileModelConfig,
    pub canary: CanaryModelConfig,
    pub wenet_ctc: OneFileModelConfig,
    pub omnilingual: OneFileModelConfig,
    pub medasr: OneFileModelConfig,
    pub funasr_nano: FunAsrNanoModelConfig,
    pub fire_red_asr_ctc: OneFileModelConfig,
    pub qwen3_asr: Qwen3AsrModelConfig,
    pub cohere_transcribe: CohereTranscribeModelConfig,
}

/// `SherpaOnnxOfflineLMConfig`.
#[repr(C)]
pub struct LmConfig {
    pub model: CStrPtr,
    pub scale: f32,
}

/// `SherpaOnnxHomophoneReplacerConfig`.
#[repr(C)]
pub struct HomophoneReplacerConfig {
    pub dict_dir: CStrPtr,
    pub lexicon: CStrPtr,
    pub rule_fsts: CStrPtr,
}

/// `SherpaOnnxOfflineCtcFstDecoderConfig`.
#[repr(C)]
pub struct CtcFstDecoderConfig {
    pub graph: CStrPtr,
    pub max_active: i32,
}

/// `SherpaOnnxOfflineRecognizerConfig`.
#[repr(C)]
pub struct OfflineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: ModelConfig,
    pub lm_config: LmConfig,
    pub decoding_method: CStrPtr,
    pub max_active_paths: i32,
    pub hotwords_file: CStrPtr,
    pub hotwords_score: f32,
    pub rule_fsts: CStrPtr,
    pub rule_fars: CStrPtr,
    pub blank_penalty: f32,
    pub hr: HomophoneReplacerConfig,
    pub ctc_fst_decoder_config: CtcFstDecoderConfig,
}

/// `SherpaOnnxOfflineRecognizerResult`: its first field alone is read
/// (through the library's own pointer, never made or copied here).
#[repr(C)]
pub struct RecognizerResult {
    pub text: CStrPtr,
}

type Handle = *const c_void;

/// The C library's functions, resolved by name.
// Never made on Windows, where the library is not loaded yet.
#[cfg_attr(windows, allow(dead_code))]
struct Api {
    version: unsafe extern "C" fn() -> CStrPtr,
    create: unsafe extern "C" fn(*const OfflineRecognizerConfig) -> Handle,
    destroy: unsafe extern "C" fn(Handle),
    create_stream: unsafe extern "C" fn(Handle) -> Handle,
    destroy_stream: unsafe extern "C" fn(Handle),
    accept: unsafe extern "C" fn(Handle, i32, *const f32, i32),
    decode: unsafe extern "C" fn(Handle, Handle),
    result: unsafe extern "C" fn(Handle) -> *const RecognizerResult,
    destroy_result: unsafe extern "C" fn(*const RecognizerResult),
    set_option: unsafe extern "C" fn(Handle, CStrPtr, CStrPtr),
    result_json: unsafe extern "C" fn(Handle) -> CStrPtr,
    destroy_json: unsafe extern "C" fn(CStrPtr),
}

/// The symbols the worker resolves, all of them before any is called.
pub const SYMBOLS: [&str; 12] = [
    "SherpaOnnxGetVersionStr",
    "SherpaOnnxCreateOfflineRecognizer",
    "SherpaOnnxDestroyOfflineRecognizer",
    "SherpaOnnxCreateOfflineStream",
    "SherpaOnnxDestroyOfflineStream",
    "SherpaOnnxAcceptWaveformOffline",
    "SherpaOnnxDecodeOfflineStream",
    "SherpaOnnxGetOfflineStreamResult",
    "SherpaOnnxDestroyOfflineRecognizerResult",
    "SherpaOnnxOfflineStreamSetOption",
    "SherpaOnnxGetOfflineStreamResultAsJson",
    "SherpaOnnxDestroyOfflineStreamResultJson",
];

#[cfg(unix)]
fn dl_error() -> String {
    // SAFETY: dlerror returns null or a NUL-terminated string the loader owns.
    let said = unsafe { libc::dlerror() };
    if said.is_null() {
        "unknown loader error".into()
    } else {
        // SAFETY: not null, NUL-terminated (above).
        unsafe { CStr::from_ptr(said) }.to_string_lossy().into_owned()
    }
}

/// A library opened with `dlopen`: never closed, as the process ends with it.
#[cfg(unix)]
fn dl_open(path: &Path, flags: libc::c_int) -> Result<*mut c_void, String> {
    use std::os::unix::ffi::OsStrExt as _;
    let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| format!("{}: not a path", path.display()))?;
    // SAFETY: a NUL-terminated path; the handle is kept for the process's life.
    let handle = unsafe { libc::dlopen(name.as_ptr(), flags) };
    if handle.is_null() {
        return Err(format!("{} could not be loaded: {}", path.display(), dl_error()));
    }
    Ok(handle)
}

/// A symbol as a function pointer of type `F`.
///
/// # Safety
/// `F` must be the symbol's own C signature.
#[cfg(unix)]
unsafe fn dl_sym<F: Copy>(handle: *mut c_void, name: &str) -> Result<F, String> {
    let c = CString::new(name).map_err(|_| format!("`{name}`"))?;
    // SAFETY: a handle dlopen returned and a NUL-terminated name.
    let found = unsafe { libc::dlsym(handle, c.as_ptr()) };
    if found.is_null() {
        return Err(format!("the library has no `{name}`"));
    }
    assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<*mut c_void>());
    // SAFETY: a function pointer is a data pointer's size on every platform
    // the worker runs on (checked above), and the caller names its signature.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&found) })
}

/// The C library at `lib`, its ONNX Runtime beside it loaded first, every
/// symbol resolved and its version checked: [`ABI_VERSION`] alone. Windows
/// loads none yet: the worker fails closed there.
#[cfg(windows)]
fn load(lib: &Path, _libraries: Libraries) -> Result<Api, String> {
    Err(format!("{}: the local dictation worker is not supported on Windows yet", lib.display()))
}

/// The C library at `lib`, its ONNX Runtime beside it loaded first, every
/// symbol resolved and its version checked: [`ABI_VERSION`] alone. A pinned
/// one is never loaded without the ONNX Runtime beside it: the C library
/// would have the loader look for another.
#[cfg(unix)]
fn load(lib: &Path, libraries: Libraries) -> Result<Api, String> {
    for name in ORT_NAMES {
        let ort = lib.with_file_name(name);
        if libraries == Libraries::Pinned || ort.is_file() {
            dl_open(&ort, libc::RTLD_NOW | libc::RTLD_GLOBAL)?;
        }
    }
    let handle = dl_open(lib, libc::RTLD_NOW | libc::RTLD_LOCAL)?;
    // SAFETY: each signature is c-api.h v2.0.3's own; the version is
    // checked before any but `SherpaOnnxGetVersionStr` is called.
    let api = unsafe {
        Api {
            version: dl_sym(handle, SYMBOLS[0])?,
            create: dl_sym(handle, SYMBOLS[1])?,
            destroy: dl_sym(handle, SYMBOLS[2])?,
            create_stream: dl_sym(handle, SYMBOLS[3])?,
            destroy_stream: dl_sym(handle, SYMBOLS[4])?,
            accept: dl_sym(handle, SYMBOLS[5])?,
            decode: dl_sym(handle, SYMBOLS[6])?,
            result: dl_sym(handle, SYMBOLS[7])?,
            destroy_result: dl_sym(handle, SYMBOLS[8])?,
            set_option: dl_sym(handle, SYMBOLS[9])?,
            result_json: dl_sym(handle, SYMBOLS[10])?,
            destroy_json: dl_sym(handle, SYMBOLS[11])?,
        }
    };
    // SAFETY: resolved above; it takes nothing and returns a static string.
    let version = unsafe { (api.version)() };
    let version = if version.is_null() {
        String::new()
    } else {
        // SAFETY: not null; the library's own NUL-terminated string.
        unsafe { CStr::from_ptr(version) }.to_string_lossy().into_owned()
    };
    if version != ABI_VERSION {
        return Err(format!("the library is sherpa-onnx `{version}`, not {ABI_VERSION}: its structures may differ, so it is never called"));
    }
    Ok(api)
}

// ----------------------------------------------------------- protocol

/// The worker's first line.
#[derive(Debug)]
pub struct Init {
    pub op: String,
    pub encoder: String,
    pub decoder: String,
    pub joiner: String,
    pub tokens: String,
    pub threads: i32,
    /// `nemo_transducer` unless it says.
    pub model_type: String,
    /// `cpu` unless it says.
    pub provider: String,
}

impl Init {
    fn read(line: &Value) -> Result<Init, String> {
        let text = |key: &str| line[key].as_str().map(str::to_owned).ok_or_else(|| format!("`{key}` is missing, or is no text"));
        let text_or = |key: &str, unsaid: &str| if line.get(key).is_none() { Ok(unsaid.to_owned()) } else { text(key) };
        Ok(Init {
            op: text("op")?,
            encoder: text("encoder")?,
            decoder: text("decoder")?,
            joiner: text("joiner")?,
            tokens: text("tokens")?,
            threads: line["threads"].as_i64().and_then(|n| i32::try_from(n).ok()).ok_or("`threads` is missing, or is no number of them")?,
            model_type: text_or("model_type", "nemo_transducer")?,
            provider: text_or("provider", "cpu")?,
        })
    }
}

/// What an [`Engine`] heard in a recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub text: String,
    /// Each token's score ([`DOUBTED_UNDER`]), where the library says them.
    pub scores: Vec<f64>,
    /// When each token begins, in seconds ([`unheard`]), likewise.
    pub times: Vec<f64>,
}

impl Heard {
    /// What the JSON sherpa-onnx writes of a result says was heard: `None`
    /// where it says no text.
    pub fn of(result: &Value) -> Option<Self> {
        Some(Heard { text: result["text"].as_str()?.to_owned(), scores: scores(result), times: times(result) })
    }
}

/// What writes speech down in the worker: the C library, or a stand-in in
/// the protocol's own tests.
pub trait Engine {
    fn init(&mut self, init: &Init) -> Result<(), String>;
    fn transcribe(&mut self, rate: u32, samples: &[f32]) -> Result<Heard, String>;
}

/// The words `engine` hears in a recording: none where it is [`doubted`] and
/// read again amid quiet has none, and maybe those of its two halves, each
/// amid quiet, where it is read [`again`] as those. One that could not be
/// read again keeps the words it had, and is an error where it had none.
/// `tell` is told how many samples are about to be read, once, before any is
/// read again; where it cannot be, that is an error whatever was heard.
fn words(engine: &mut impl Engine, rate: u32, samples: &[f32], tell: &mut dyn FnMut(usize) -> Result<(), String>) -> Result<Words, String> {
    let heard = engine.transcribe(rate, samples)?;
    let as_heard = |text: String| Words { text, dropped: 0 };
    if let Some(again) = again(samples, rate, &heard) {
        let (first, second) = samples.split_at(again.cut);
        let (first, second) = (amid_quiet(rate, first), amid_quiet(rate, second));
        tell(first.len() + second.len())?;
        return match engine.transcribe(rate, &first).and_then(|first| Ok([first, engine.transcribe(rate, &second)?])) {
            Ok(halves) => Ok(again.words(rate, heard, halves)),
            Err(why) if heard.text.trim().is_empty() => Err(why),
            Err(why) => {
                eprintln!("dictation-worker: a recording could not be read again in two halves, so its words are kept: {why}");
                Ok(as_heard(heard.text))
            }
        };
    }
    if heard.text.trim().is_empty() || !doubted(samples.len() as u64, rate, &heard.scores) {
        return Ok(as_heard(heard.text));
    }
    let amid = amid_quiet(rate, samples);
    tell(amid.len())?;
    match engine.transcribe(rate, &amid) {
        Ok(again) if again.text.trim().is_empty() => Ok(Words::default()),
        Ok(_) => Ok(as_heard(heard.text)),
        Err(why) => {
            eprintln!("dictation-worker: a short recording could not be read again, so its words are kept: {why}");
            Ok(as_heard(heard.text))
        }
    }
}

/// The C library's recognizer: made once, used for every recording.
struct Sherpa {
    api: Api,
    recognizer: Handle,
}

impl Engine for Sherpa {
    fn init(&mut self, init: &Init) -> Result<(), String> {
        let text = |s: &str| CString::new(s).map_err(|_| "a path holds a NUL".to_owned());
        let (encoder, decoder, joiner, tokens) = (text(&init.encoder)?, text(&init.decoder)?, text(&init.joiner)?, text(&init.tokens)?);
        let (model_type, provider) = (text(&init.model_type)?, text(&init.provider)?);
        let search = text(SEARCH)?;
        // SAFETY: every field is a pointer, an integer or a float, for which
        // all zeros is valid (null, 0): the library's defaults.
        let mut config: OfflineRecognizerConfig = unsafe { std::mem::zeroed() };
        config.feat_config = FeatureConfig { sample_rate: 16_000, feature_dim: 80 };
        config.model_config.transducer = TransducerModelConfig { encoder: encoder.as_ptr(), decoder: decoder.as_ptr(), joiner: joiner.as_ptr() };
        config.model_config.tokens = tokens.as_ptr();
        config.model_config.num_threads = init.threads;
        config.model_config.debug = 0;
        config.model_config.provider = provider.as_ptr();
        config.model_config.model_type = model_type.as_ptr();
        config.decoding_method = search.as_ptr();
        config.max_active_paths = SEARCH_PATHS;
        // SAFETY: a whole v2.0.3 config whose strings outlive the call (the
        // library copies them).
        let recognizer = unsafe { (self.api.create)(&config) };
        if recognizer.is_null() {
            return Err("sherpa-onnx could not make a recognizer of the model (its files, or its type)".into());
        }
        self.recognizer = recognizer;
        Ok(())
    }

    fn transcribe(&mut self, rate: u32, samples: &[f32]) -> Result<Heard, String> {
        if self.recognizer.is_null() {
            return Err("no recognizer".into());
        }
        let n = i32::try_from(samples.len()).map_err(|_| "too many samples".to_owned())?;
        let rewarded = rewarded(samples.len() as u64, rate);
        let rate = i32::try_from(rate).map_err(|_| "a rate out of range".to_owned())?;
        let text = |s: &str| CString::new(s).map_err(|_| "an option holds a NUL".to_owned());
        let (option, reward) = (text(TOKEN_REWARD_OPTION)?, text(TOKEN_REWARD)?);
        // SAFETY: the recognizer made above; the stream, the result and its
        // JSON are the library's, destroyed here before the next; it copies
        // the option.
        unsafe {
            let stream = (self.api.create_stream)(self.recognizer);
            if stream.is_null() {
                return Err("sherpa-onnx could not make a stream".into());
            }
            if rewarded {
                (self.api.set_option)(stream, option.as_ptr(), reward.as_ptr());
            }
            (self.api.accept)(stream, rate, samples.as_ptr(), n);
            (self.api.decode)(self.recognizer, stream);
            let result = (self.api.result)(stream);
            let text = if result.is_null() || (*result).text.is_null() { String::new() } else { CStr::from_ptr((*result).text).to_string_lossy().into_owned() };
            if !result.is_null() {
                (self.api.destroy_result)(result);
            }
            let mut of_tokens = (Vec::new(), Vec::new());
            if !text.trim().is_empty() {
                let json = (self.api.result_json)(stream);
                if !json.is_null() {
                    of_tokens = serde_json::from_slice(CStr::from_ptr(json).to_bytes()).map(|said| (scores(&said), times(&said))).unwrap_or_default();
                    (self.api.destroy_json)(json);
                }
            }
            (self.api.destroy_stream)(stream);
            let (scores, times) = of_tokens;
            Ok(Heard { text, scores, times })
        }
    }
}

impl Drop for Sherpa {
    fn drop(&mut self) {
        if !self.recognizer.is_null() {
            // SAFETY: made by `create`, destroyed once.
            unsafe { (self.api.destroy)(self.recognizer) };
            self.recognizer = std::ptr::null();
        }
    }
}

/// One line from the hub, at most [`LINE_MOST`] bytes: none at the end
/// of its input.
fn line(input: &mut impl BufRead) -> Result<Option<Value>, String> {
    let mut buf = Vec::new();
    let n = input.by_ref().take(LINE_MOST).read_until(b'\n', &mut buf).map_err(|err| err.to_string())?;
    if n == 0 {
        return Ok(None);
    }
    if buf.last() != Some(&b'\n') {
        return Err(if n as u64 >= LINE_MOST { "a line over the limit".into() } else { "the input ended within a line".into() });
    }
    serde_json::from_slice(&buf).map(Some).map_err(|err| format!("not a JSON line: {err}"))
}

fn answer(out: &mut impl Write, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_vec(value).map_err(|err| err.to_string())?;
    line.push(b'\n');
    out.write_all(&line).and_then(|()| out.flush()).map_err(|err| err.to_string())
}

/// The worker's protocol over `input` and `out`, with `engine`: the init
/// line, then recordings until `input` ends. `Ok` once it ends cleanly;
/// `Err` (said to the hub first, where it still listens) on anything the
/// stream cannot go on from.
pub fn serve(engine: &mut impl Engine, input: &mut impl BufRead, out: &mut impl Write) -> Result<(), String> {
    let fail = |out: &mut dyn Write, why: String| -> Result<(), String> {
        let mut line = serde_json::to_vec(&json!({ "ok": false, "error": why })).unwrap_or_default();
        line.push(b'\n');
        let _ = out.write_all(&line).and_then(|()| out.flush());
        Err(why)
    };
    let first = match line(input) {
        Ok(Some(first)) => first,
        Ok(None) => return Ok(()),
        Err(why) => return fail(out, why),
    };
    let init = match Init::read(&first) {
        Ok(init) => init,
        Err(err) => return fail(out, format!("not an init line: {err}")),
    };
    if init.op != "init" {
        return fail(out, format!("`{}` before `init`", init.op));
    }
    if !(1..=64).contains(&init.threads) {
        return fail(out, format!("{} threads", init.threads));
    }
    if let Err(why) = engine.init(&init) {
        return fail(out, why);
    }
    answer(out, &json!({ "ok": true }))?;
    loop {
        let head = match line(input) {
            Ok(Some(head)) => head,
            Ok(None) => return Ok(()),
            Err(why) => return fail(out, why),
        };
        if head["op"].as_str() != Some("transcribe") {
            return fail(out, format!("`{}` is not an op the worker takes", head["op"]));
        }
        let Some(id) = head["id"].as_u64() else { return fail(out, "a recording with no id".into()) };
        let rate = head["sample_rate"].as_u64().and_then(|r| u32::try_from(r).ok()).filter(|r| RATES.contains(r));
        let Some(rate) = rate else { return fail(out, format!("a rate of {} Hz", head["sample_rate"])) };
        let Some(n) = head["samples"].as_u64().filter(|n| *n <= SAMPLES_MOST) else {
            return fail(out, format!("{} samples, over the {SAMPLES_MOST} a recording may hold", head["samples"]));
        };
        let mut bytes = vec![0u8; n as usize * 4];
        if let Err(err) = input.read_exact(&mut bytes) {
            return fail(out, format!("the samples were cut short: {err}"));
        }
        let samples: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        drop(bytes);
        // A hub from before this line would take it for the answer: only one
        // that asks is told.
        let told = head["again"] == true;
        let mut again = |samples: usize| if told { answer(out, &json!({ "ok": true, "id": id, "again": samples })) } else { Ok(()) };
        let said = if samples.is_empty() { Ok(Words::default()) } else { words(engine, rate, &samples, &mut again) };
        match said {
            Ok(Words { text, dropped: 0 }) => answer(out, &json!({ "ok": true, "id": id, "text": text }))?,
            Ok(Words { text, dropped }) => answer(out, &json!({ "ok": true, "id": id, "text": text, "dropped": dropped }))?,
            Err(why) => return fail(out, why),
        }
    }
}

/// Moves standard output to a descriptor of its own (close-on-exec) and
/// points descriptor 1 at standard error: the protocol's output, apart
/// from anything a library prints.
#[cfg(windows)]
pub fn protect_stdout() -> std::io::Result<std::fs::File> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "the local dictation worker is not supported on Windows yet"))
}

/// Moves standard output apart (Unix): see the Windows twin.
#[cfg(unix)]
pub fn protect_stdout() -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd as _;
    let _ = std::io::stdout().flush();
    // SAFETY: plain descriptor calls; the new descriptor is owned by the
    // File made of it alone.
    unsafe {
        let fd = libc::dup(1);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 || libc::dup2(2, 1) < 0 {
            let err = std::io::Error::last_os_error();
            libc::close(fd);
            return Err(err);
        }
        Ok(std::fs::File::from_raw_fd(fd))
    }
}

/// Which libraries a worker may load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Libraries {
    /// Any at the path given: `pill-hub`'s own subcommand, which macOS's
    /// library validation still holds to Pill's own team where the hub is
    /// signed.
    Any,
    /// The release's own two files, neither without the other, and on macOS
    /// the pinned ones alone ([`pins`]): `pill-dictation-worker`, which macOS
    /// does not hold so.
    Pinned,
}

impl Libraries {
    /// The path to load for `lib`, once it is one this worker may load.
    #[cfg(target_os = "macos")]
    fn check(self, lib: &Path) -> Result<PathBuf, String> {
        match self {
            Libraries::Any => Ok(lib.to_owned()),
            Libraries::Pinned => pins::check_here(lib),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn check(self, lib: &Path) -> Result<PathBuf, String> {
        Ok(lib.to_owned())
    }
}

/// The worker, given its arguments: `--lib <path>` serves, `--check-lib
/// <path>` checks a library.
pub fn main(args: &[String], libraries: Libraries) -> ExitCode {
    let mut proto = match protect_stdout() {
        Ok(proto) => proto,
        Err(err) => {
            eprintln!("dictation-worker: {err}");
            return ExitCode::from(2);
        }
    };
    let (flag, lib) = match args {
        [flag, lib] if flag == "--lib" || flag == "--check-lib" => (flag.as_str(), PathBuf::from(lib)),
        _ => {
            eprintln!("usage: dictation-worker --lib <libsherpa-onnx-c-api> | --check-lib <libsherpa-onnx-c-api>");
            return ExitCode::from(2);
        }
    };
    // Checked before anything of it is loaded: a library's own code runs as
    // it is.
    let api = match libraries.check(&lib).and_then(|lib| load(&lib, libraries)) {
        Ok(api) => api,
        Err(why) => {
            eprintln!("dictation-worker: {why}");
            let _ = answer(&mut proto, &json!({ "ok": false, "error": why }));
            return ExitCode::from(1);
        }
    };
    if flag == "--check-lib" {
        return match answer(&mut proto, &json!({ "ok": true, "version": ABI_VERSION })) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::from(1),
        };
    }
    let mut engine = Sherpa { api, recognizer: std::ptr::null() };
    let stdin = std::io::stdin();
    let mut input = std::io::BufReader::with_capacity(1 << 20, stdin.lock());
    let mut out = std::io::BufWriter::new(proto);
    let done = serve(&mut engine, &mut input, &mut out);
    drop(engine);
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("dictation-worker: {why}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in engine: says how many samples it heard, at what rate, and
    /// how many times it was made.
    #[derive(Default)]
    struct Counts {
        inits: usize,
        heard: Vec<(u32, usize)>,
        fail_on: Option<usize>,
    }

    impl Engine for Counts {
        fn init(&mut self, init: &Init) -> Result<(), String> {
            if init.encoder.is_empty() {
                return Err("no encoder".into());
            }
            self.inits += 1;
            Ok(())
        }
        fn transcribe(&mut self, rate: u32, samples: &[f32]) -> Result<Heard, String> {
            if self.fail_on == Some(samples.len()) {
                return Err("it broke".into());
            }
            self.heard.push((rate, samples.len()));
            Ok(Heard { text: format!("{} at {rate}, first {}", samples.len(), samples[0]), scores: vec![-0.1], times: Vec::new() })
        }
    }

    /// A stand-in engine that says what it is told to, in turn, and keeps
    /// what it was given.
    struct Says(Vec<Result<Heard, String>>, Vec<Vec<f32>>);

    impl Engine for Says {
        fn init(&mut self, _: &Init) -> Result<(), String> {
            Ok(())
        }
        fn transcribe(&mut self, _: u32, samples: &[f32]) -> Result<Heard, String> {
            self.1.push(samples.to_vec());
            self.0.remove(0)
        }
    }

    /// A short recording whose words the model was not sure of is read again
    /// amid quiet: with no words there it has none, with any it keeps its
    /// own. One it was sure of, one with no words or no scores, and a longer
    /// one are read once.
    #[test]
    fn only_a_short_recordings_unsure_words_are_read_again_amid_quiet() {
        let heard = |text: &str, scores: &[f64]| Heard { text: text.into(), scores: scores.into(), times: Vec::new() };
        let unsure = heard("Yeah.", &[-1.2, -0.1]);
        let rate = 8_000;
        for (n, first, again, said) in [
            (16_000, unsure.clone(), Some(heard("", &[])), ""),
            (16_000, unsure.clone(), Some(heard(" ", &[])), ""),
            (16_000, unsure.clone(), Some(heard("Yes.", &[-2.0])), "Yeah."),
            (40_000, unsure.clone(), Some(heard("", &[])), ""),
            (40_001, unsure.clone(), None, "Yeah."),
            (16_000, heard("No.", &[-0.5, -0.1]), None, "No."),
            (16_000, heard("No.", &[]), None, "No."),
            (16_000, heard("", &[-3.0]), None, ""),
        ] {
            let twice = again.is_some();
            let mut engine = Says(std::iter::once(first.clone()).chain(again).map(Ok).collect(), Vec::new());
            let mut told = Vec::new();
            let got = words(&mut engine, rate, &vec![0.5; n], &mut |samples| { told.push(samples); Ok(()) }).unwrap();
            assert_eq!(got, Words { text: said.into(), dropped: 0 }, "{n}: {first:?}");
            assert_eq!(engine.1.len(), 1 + usize::from(twice), "{n}: {first:?}");
            assert_eq!(told, engine.1[1..].iter().map(Vec::len).collect::<Vec<_>>(), "{n}: {first:?}");
            assert!(engine.1[0].len() == n && engine.1[0].iter().all(|s| *s == 0.5));
            if twice {
                let amid = &engine.1[1];
                assert_eq!(amid.len(), 4_000 + n + 8_000);
                assert!(amid[..4_000].iter().chain(&amid[4_000 + n..]).all(|s| *s == 0.0) && amid[4_000..4_000 + n].iter().all(|s| *s == 0.5));
            }
        }
    }

    /// Where a doubted recording cannot be read again, the words it had are
    /// answered, and the worker goes on to the next. A first reading that
    /// fails still ends it.
    #[test]
    fn a_second_reading_that_fails_keeps_the_first_ones_words() {
        let unsure = Heard { text: "Yes.".into(), scores: vec![-1.2], times: Vec::new() };
        let sure = Heard { text: "Next.".into(), scores: vec![-0.1], times: Vec::new() };
        let mut engine = Says(vec![Ok(unsure), Err("it broke".into()), Ok(sure), Err("it broke again".into())], Vec::new());
        let input = [init_line(), recording_as(1, 16_000, &[0.5; 8]), recording_as(2, 16_000, &[0.5; 8]), recording_as(3, 16_000, &[0.5; 8])].concat();
        let mut out = Vec::new();
        assert_eq!(serve(&mut engine, &mut input.as_slice(), &mut out).unwrap_err(), "it broke again");
        assert_eq!(engine.1.iter().map(Vec::len).collect::<Vec<_>>(), [8, 8_000 + 8 + 16_000, 8, 8]);
        assert_eq!(
            answers(&out),
            [json!({ "ok": true }), json!({ "ok": true, "id": 1, "text": "Yes." }), json!({ "ok": true, "id": 2, "text": "Next." }), json!({ "ok": false, "error": "it broke again" })]
        );
    }

    /// A recording with no words in it is read again in two halves, cut at the
    /// quietest of its middle third and with quiet around each, and has what
    /// either says that the model was sure of; a shorter or a longer one, and
    /// one with words, is read once.
    #[test]
    fn a_recording_heard_as_nothing_is_read_again_in_two_halves() {
        let rate = 8_000;
        let (least, most) = (15 * 8_000, 42 * 8_000);
        let heard = |text: &str, scores: &[f64]| Heard { text: text.into(), scores: scores.into(), times: Vec::new() };
        let (none, sure, unsure) = (heard("", &[]), |text| heard(text, &[-0.1, -0.4]), |text| heard(text, &[-0.1, -0.6]));
        for (n, said, whole, dropped) in [
            (least, vec![none.clone(), sure("One two. "), sure(" Three.")], "One two. Three.", 0),
            (least, vec![heard(" ", &[]), none.clone(), sure("Three.")], "Three.", 0),
            (most, vec![none.clone(), heard("One.", &[]), none.clone()], "One.", 0),
            (least, vec![none.clone(), unsure("Wow."), sure("Three.")], "Three.", 1),
            (least, vec![none.clone(), none.clone(), unsure("Wow.")], "", 1),
            (least, vec![none.clone(), unsure("Wow."), unsure("Yeah.")], "", 2),
            (least, vec![none.clone(), none.clone(), heard(" ", &[-3.0])], "", 0),
            (least - 1, vec![none.clone()], "", 0),
            (most + 1, vec![none.clone()], "", 0),
            (least, vec![unsure("One.")], "One.", 0),
        ] {
            // Quietest of all in the first third, then at 0.4 of it.
            let mut samples = vec![0.5; n];
            samples[..n / 4].fill(0.0);
            let quiet = n * 2 / 5;
            samples[quiet..quiet + 1_200].fill(0.1);
            let mut engine = Says(said.iter().cloned().map(Ok).collect(), Vec::new());
            let mut told = Vec::new();
            let got = words(&mut engine, rate, &samples, &mut |samples| { told.push(samples); Ok(()) }).unwrap();
            assert_eq!(got, Words { text: whole.into(), dropped }, "{n}: {said:?}");
            assert_eq!(engine.1.len(), said.len(), "{n}: {said:?}");
            let again: usize = engine.1[1..].iter().map(Vec::len).sum();
            assert_eq!(told, if again > 0 { vec![again] } else { vec![] }, "{n}: {said:?}, told once of both halves");
            if let [_, first, second] = &engine.1[..] {
                let [first, second] = [first, second].map(|half| {
                    let (said, after) = half[4_000..].split_at(half.len() - 12_000);
                    assert!(half[..4_000].iter().chain(after).all(|s| *s == 0.0), "quiet around it");
                    said
                });
                assert!((quiet..quiet + 1_200).contains(&first.len()), "cut at {} of {n}", first.len());
                assert_eq!([first, second].concat(), samples, "nothing left out, nothing twice");
                assert!(!short(first.len() as u64, rate) && !short(second.len() as u64, rate));
            }
        }
    }

    /// A recording with words, but with a stretch of sound that has none, is
    /// read again in two halves, and has their words where they have some in
    /// that stretch and more in all; else it keeps its own.
    #[test]
    fn a_recording_with_a_stretch_of_sound_unheard_has_the_words_of_its_halves() {
        let rate = 8_000;
        let every = |from: f64, n: usize| (0..n).map(|i| from + i as f64 * 0.5).collect::<Vec<_>>();
        let heard = |text: &str, score: f64, times: Vec<f64>| Heard { text: text.into(), scores: vec![score; times.len()], times };
        // 20 s, cut at 10: words up to 4 s and from 16 s on, none between.
        let gap = || heard("Lost.", -0.1, [every(0.5, 8), every(16.0, 8)].concat());
        // The same of its halves, whose times count the quiet before them too.
        let (first, second) = (|| heard("One two.", -0.1, every(0.5, 19)), || heard("Three.", -0.1, every(0.5, 19)));
        let nothing = || heard("", 0.0, vec![]);
        for (name, secs, said, whole, dropped) in [
            ("both halves have more", 20, vec![gap(), first(), second()], "One two. Three.", 0),
            ("one does", 20, vec![gap(), first(), nothing()], "One two.", 0),
            ("one does, unsure of the other", 20, vec![gap(), first(), heard("Wow.", -0.5, every(0.5, 2))], "One two.", 1),
            ("neither does: a noise", 20, vec![gap(), nothing(), nothing()], "Lost.", 0),
            ("no more in all", 20, vec![gap(), heard("One.", -0.1, every(5.0, 11)), heard("Two.", -0.1, every(0.5, 5))], "Lost.", 0),
            ("a few in the stretch", 20, vec![gap(), heard("One.", -0.1, [every(0.5, 8), every(9.0, 2)].concat()), heard("Two.", -0.1, [every(1.0, 2), every(7.0, 9)].concat())], "Lost.", 0),
            ("unsure of the half that does", 20, vec![gap(), heard("Wow.", -0.5, every(0.5, 19)), heard("Two.", -0.1, every(7.0, 9))], "Lost.", 0),
            ("words throughout", 20, vec![heard("All.", -0.1, every(0.5, 39))], "All.", 0),
            ("no times to tell by", 20, vec![Heard { text: "All.".into(), ..Heard::default() }], "All.", 0),
            ("too short to halve", 14, vec![heard("All.", -0.1, every(0.5, 2))], "All.", 0),
            ("too long to", 43, vec![heard("All.", -0.1, every(0.5, 2))], "All.", 0),
        ] {
            let samples = vec![0.5; secs * rate as usize];
            let mut engine = Says(said.iter().cloned().map(Ok).collect(), Vec::new());
            let mut told = Vec::new();
            let got = words(&mut engine, rate, &samples, &mut |samples| { told.push(samples); Ok(()) }).unwrap();
            assert_eq!(got, Words { text: whole.into(), dropped }, "{name}");
            assert_eq!(engine.1.len(), said.len(), "{name}");
            let again: usize = engine.1[1..].iter().map(Vec::len).sum();
            assert_eq!(told, if again > 0 { vec![again] } else { vec![] }, "{name}: told once of both halves");
        }
    }

    /// Where either half cannot be read, a recording keeps the words it had;
    /// one that had none has the error.
    #[test]
    fn a_half_that_fails_keeps_the_words_the_whole_had() {
        let rate = 8_000;
        let samples = vec![0.5; 20 * rate as usize];
        // Words in the first 4 s alone, so the rest is read again.
        let times: Vec<f64> = (1..=8).map(|i| f64::from(i) * 0.5).collect();
        let some = Heard { text: "Kept.".into(), scores: vec![-0.1; times.len()], times };
        let blank = |text: &str| Heard { text: text.into(), ..Heard::default() };
        let half = Heard { text: "Half.".into(), scores: vec![-0.1; 19], times: (1..=19).map(|i| f64::from(i) * 0.5).collect() };
        let broke = || Err::<Heard, _>("it broke".to_owned());
        for (name, said, whole) in [
            ("the first half", vec![Ok(some.clone()), broke()], Ok("Kept.")),
            ("the second", vec![Ok(some), Ok(half.clone()), broke()], Ok("Kept.")),
            ("the first, with no words before", vec![Ok(blank("")), broke()], Err("it broke")),
            ("the second, with none before", vec![Ok(blank(" ")), Ok(half), broke()], Err("it broke")),
        ] {
            let times = said.len();
            let mut engine = Says(said, Vec::new());
            let mut told = 0;
            let got = words(&mut engine, rate, &samples, &mut |_| { told += 1; Ok(()) });
            assert_eq!(got, whole.map(|text| Words { text: text.into(), dropped: 0 }).map_err(str::to_owned), "{name}");
            assert_eq!((engine.1.len(), told), (times, 1), "{name}");
        }
    }

    /// Where the hub cannot be told that a recording is read again, there is
    /// no one to answer: it is not read again, and that is the error.
    #[test]
    fn a_hub_that_cannot_be_told_ends_it_whatever_was_heard() {
        let doubted = Heard { text: "Yes.".into(), scores: vec![-1.2], times: Vec::new() };
        for (name, heard, n) in [("a short one", doubted, 8_000), ("halves", Heard::default(), 20 * 8_000)] {
            let mut engine = Says(vec![Ok(heard)], Vec::new());
            let got = words(&mut engine, 8_000, &vec![0.5; n], &mut |_| Err("the pipe is closed".into()));
            assert_eq!(got, Err("the pipe is closed".into()), "{name}");
            assert_eq!(engine.1.len(), 1, "{name}");
        }
    }

    /// What has no word written of it counts by how much sound there is in
    /// it: a pause, however long, is none.
    #[test]
    fn a_stretch_is_unheard_by_the_sound_in_it() {
        let rate = 16_000;
        let secs = |n: f64| (n * f64::from(rate)) as usize;
        let mut samples = vec![0.5; secs(20.0)];
        assert_eq!(unheard(&samples, rate, &[2.0, 3.0, 19.0]), Some(3.0..19.0));
        assert_eq!(unheard(&samples, rate, &[19.0, 3.0]), Some(3.0..19.0), "in any order");
        assert_eq!(unheard(&samples, rate, &[12.0]), Some(0.0..12.0), "before the first");
        assert_eq!(unheard(&samples, rate, &[1.0]), Some(1.0..20.0), "after the last");
        assert_eq!(unheard(&samples, rate, &[]), None);
        assert_eq!(unheard(&[], rate, &[1.0]), None);
        let each = |step: f64| (1..).map(|i| f64::from(i) * step).take_while(|at| *at < 20.0).collect::<Vec<_>>();
        assert_eq!(unheard(&samples, rate, &each(1.4)), None);
        assert!(unheard(&samples, rate, &each(1.6)).is_some());
        // A pause 30 dB under the speech, with 1 s of sound in it, then 2 s.
        samples[secs(3.0)..secs(18.0)].fill(0.015);
        let speech: Vec<f64> = (0..30).map(|i| f64::from(i) / 10.0).chain((0..20).map(|i| 18.0 + f64::from(i) / 10.0)).collect();
        assert_eq!(unheard(&samples, rate, &speech), None);
        samples[secs(8.0)..secs(9.0)].fill(0.3);
        assert_eq!(unheard(&samples, rate, &speech), None);
        samples[secs(9.0)..secs(10.0)].fill(0.3);
        assert_eq!(unheard(&samples, rate, &speech), Some(2.9..18.0));
        assert_eq!(unheard(&vec![0.0; secs(20.0)], rate, &[1.0]), None, "silence");
    }

    /// As quiet throughout, it is cut in its middle; its halves are never
    /// short enough to be doubted, nor long enough amid quiet for the reward,
    /// however it is cut.
    #[test]
    fn a_recording_is_halved_near_its_middle() {
        for (rate, secs) in [(8_000, 15), (16_000, 15), (16_000, 41), (16_000, 42), (44_100, 42)] {
            let n = (rate * secs) as usize;
            let cut = halved(&vec![0.0; n], rate).unwrap();
            assert!(cut.abs_diff(n / 2) <= rate as usize / 20, "{cut} of {n}");
            for at in [n / 3, n - n / 3 - rate as usize / 20] {
                let mut samples = vec![0.5; n];
                samples[at..at + rate as usize / 20].fill(0.0);
                let cut = halved(&samples, rate).unwrap();
                for half in [&samples[..cut], &samples[cut..]] {
                    assert!(!short(half.len() as u64, rate) && !rewarded(amid_quiet(rate, half).len() as u64, rate), "{cut} of {n}");
                }
            }
        }
    }

    #[test]
    fn a_results_scores_and_times_are_read_from_its_json() {
        let said = json!({ "text": "Yeah.", "ys_log_probs": [-1.5, -0.25], "timestamps": [0.0, 1.28] });
        assert_eq!(Heard::of(&said), Some(Heard { text: "Yeah.".into(), scores: vec![-1.5, -0.25], times: vec![0.0, 1.28] }));
        assert_eq!(Heard::of(&json!({ "timestamps": [0.0] })), None);
        assert_eq!(scores(&json!({ "text": "Yeah.", "ys_log_probs": [-1.5, -0.25] })), [-1.5, -0.25]);
        for none in [json!({ "text": "Yeah." }), json!({ "ys_log_probs": null }), json!({ "ys_log_probs": [] }), json!("Yeah.")] {
            assert!(scores(&none).is_empty() && times(&none).is_empty(), "{none}");
        }
    }

    fn init_line() -> Vec<u8> {
        b"{\"op\":\"init\",\"encoder\":\"e\",\"decoder\":\"d\",\"joiner\":\"j\",\"tokens\":\"t\",\"threads\":2}\n".to_vec()
    }

    fn recording(rate: u32, samples: &[f32]) -> Vec<u8> {
        recording_as(samples.len() as u64 + u64::from(rate), rate, samples)
    }

    fn recording_as(id: u64, rate: u32, samples: &[f32]) -> Vec<u8> {
        let mut out = format!("{{\"op\":\"transcribe\",\"id\":{id},\"sample_rate\":{rate},\"samples\":{}}}\n", samples.len()).into_bytes();
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    fn answers(out: &[u8]) -> Vec<Value> {
        out.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| serde_json::from_slice(l).unwrap()).collect()
    }

    /// One init, then every recording through the same engine, each answer
    /// a line; the input ending is a clean end.
    #[test]
    fn one_recognizer_serves_every_recording_until_the_input_ends() {
        let mut input = init_line();
        input.extend(recording_as(1, 16_000, &[0.25, 0.5, -0.5]));
        input.extend(recording_as(2, 16_000, &[]));
        input.extend(recording_as(3, 48_000, &[1.0; 7]));
        let mut engine = Counts::default();
        let mut out = Vec::new();
        serve(&mut engine, &mut input.as_slice(), &mut out).unwrap();
        assert_eq!(engine.inits, 1);
        assert_eq!(engine.heard, [(16_000, 3), (48_000, 7)]);
        let said = answers(&out);
        assert_eq!(said[0], json!({ "ok": true }));
        assert_eq!(said[1], json!({ "ok": true, "id": 1, "text": "3 at 16000, first 0.25" }));
        assert_eq!(said[2], json!({ "ok": true, "id": 2, "text": "" }));
        assert_eq!((said[3]["id"].as_u64(), said[3]["text"].as_str()), (Some(3), Some("7 at 48000, first 1")));
        // No init at all: a clean end, nothing said.
        let mut out = Vec::new();
        serve(&mut Counts::default(), &mut b"".as_slice(), &mut out).unwrap();
        assert!(out.is_empty());
    }

    /// A recording read again is said to be before its answer, where the hub
    /// asks for that; one that does not is answered in one line. Halves left
    /// out of an answer are counted in it.
    #[test]
    fn a_recording_read_again_is_said_to_be_where_the_hub_asks() {
        let heard = |text: &str, scores: &[f64]| Heard { text: text.into(), scores: scores.into(), times: Vec::new() };
        let n = 15 * 8_000;
        for asks in [true, false] {
            let mut input = init_line();
            for (id, samples) in [(1, n), (2, 8_000), (3, 8_000)] {
                let mut head = json!({ "op": "transcribe", "id": id, "sample_rate": 8_000, "samples": samples });
                if asks {
                    head["again"] = true.into();
                }
                input.extend(format!("{head}\n").into_bytes());
                input.resize(input.len() + samples * 4, 0);
            }
            let said = vec![heard("", &[]), heard("One.", &[-0.1]), heard("Wow.", &[-0.9]), heard("Yeah.", &[-0.9]), heard("", &[]), heard("Two.", &[-0.1])];
            let mut out = Vec::new();
            serve(&mut Says(said.into_iter().map(Ok).collect(), Vec::new()), &mut input.as_slice(), &mut out).unwrap();
            let mut expected = vec![
                json!({ "ok": true }),
                json!({ "ok": true, "id": 1, "again": n + 2 * 12_000 }),
                json!({ "ok": true, "id": 1, "text": "One.", "dropped": 1 }),
                json!({ "ok": true, "id": 2, "again": 20_000 }),
                json!({ "ok": true, "id": 2, "text": "" }),
                json!({ "ok": true, "id": 3, "text": "Two." }),
            ];
            expected.retain(|line| asks || line.get("again").is_none());
            assert_eq!(answers(&out), expected);
        }
    }

    /// Anything the stream cannot go on from is said, then ends the worker.
    #[test]
    fn a_bad_line_rate_count_or_cut_short_recording_is_said_and_ends_it() {
        let cases: Vec<(Vec<u8>, &str)> = vec![
            (b"{\"op\":\"transcribe\"}\n".to_vec(), "not an init line"),
            (b"{\"op\":\"go\",\"encoder\":\"e\",\"decoder\":\"d\",\"joiner\":\"j\",\"tokens\":\"t\",\"threads\":2}\n".to_vec(), "before `init`"),
            (b"{\"op\":\"init\",\"encoder\":\"\",\"decoder\":\"d\",\"joiner\":\"j\",\"tokens\":\"t\",\"threads\":2}\n".to_vec(), "no encoder"),
            (b"{\"op\":\"init\",\"encoder\":\"e\",\"decoder\":\"d\",\"joiner\":\"j\",\"tokens\":\"t\",\"threads\":0}\n".to_vec(), "0 threads"),
            ([init_line(), recording(4_000, &[0.0])].concat(), "a rate of 4000 Hz"),
            ([init_line(), recording(200_000, &[0.0])].concat(), "a rate of 200000 Hz"),
            ([init_line(), format!("{{\"op\":\"transcribe\",\"id\":1,\"sample_rate\":16000,\"samples\":{}}}\n", SAMPLES_MOST + 1).into_bytes()].concat(), "over the"),
            ([init_line(), b"{\"op\":\"transcribe\",\"id\":1,\"sample_rate\":16000,\"samples\":4}\n\x00\x00".to_vec()].concat(), "cut short"),
            ([init_line(), b"{\"op\":\"transcribe\",\"sample_rate\":16000,\"samples\":0}\n".to_vec()].concat(), "no id"),
            ([init_line(), b"{\"op\":\"load\"}\n".to_vec()].concat(), "not an op"),
            ([init_line(), b"not json\n".to_vec()].concat(), "not a JSON line"),
            ([init_line(), b"{\"op\":\"transcribe\"".to_vec()].concat(), "within a line"),
            ([init_line(), vec![b'x'; LINE_MOST as usize + 10]].concat(), "over the limit"),
        ];
        for (input, says) in cases {
            let mut out = Vec::new();
            let why = serve(&mut Counts::default(), &mut input.as_slice(), &mut out).unwrap_err();
            assert!(why.contains(says), "{says}: {why}");
            let last = answers(&out).pop().unwrap();
            assert_eq!(last["ok"], false, "{says}");
            assert!(last["error"].as_str().unwrap().contains(says), "{says}: {last}");
        }
        let mut engine = Counts { fail_on: Some(2), ..Counts::default() };
        let input = [init_line(), recording(16_000, &[0.1, 0.2])].concat();
        let mut out = Vec::new();
        assert_eq!(serve(&mut engine, &mut input.as_slice(), &mut out).unwrap_err(), "it broke");
    }

    /// Every structure is laid out as c-api.h v2.0.3 lays it out on a
    /// 64-bit machine: sizes and offsets as `cc` gives them compiling the
    /// real header (x86_64 Linux, GCC 13), every field the worker sets and
    /// every nested structure's place.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn the_config_is_sherpa_onnx_v2_0_3_byte_for_byte() {
        use std::mem::{offset_of, size_of};
        for (name, rust, c) in [
            ("SherpaOnnxOfflineRecognizerConfig", size_of::<OfflineRecognizerConfig>(), 624),
            ("SherpaOnnxOfflineModelConfig", size_of::<ModelConfig>(), 504),
            ("SherpaOnnxFeatureConfig", size_of::<FeatureConfig>(), 8),
            ("SherpaOnnxOfflineLMConfig", size_of::<LmConfig>(), 16),
            ("SherpaOnnxHomophoneReplacerConfig", size_of::<HomophoneReplacerConfig>(), 24),
            ("SherpaOnnxOfflineCtcFstDecoderConfig", size_of::<CtcFstDecoderConfig>(), 16),
            ("SherpaOnnxOfflineFunASRNanoModelConfig", size_of::<FunAsrNanoModelConfig>(), 88),
            ("SherpaOnnxOfflineQwen3ASRModelConfig", size_of::<Qwen3AsrModelConfig>(), 64),
            ("SherpaOnnxOfflineWhisperModelConfig", size_of::<WhisperModelConfig>(), 48),
            ("OfflineRecognizerConfig.model_config", offset_of!(OfflineRecognizerConfig, model_config), 8),
            ("OfflineRecognizerConfig.lm_config", offset_of!(OfflineRecognizerConfig, lm_config), 512),
            ("OfflineRecognizerConfig.decoding_method", offset_of!(OfflineRecognizerConfig, decoding_method), 528),
            ("OfflineRecognizerConfig.max_active_paths", offset_of!(OfflineRecognizerConfig, max_active_paths), 536),
            ("OfflineRecognizerConfig.hotwords_file", offset_of!(OfflineRecognizerConfig, hotwords_file), 544),
            ("OfflineRecognizerConfig.hotwords_score", offset_of!(OfflineRecognizerConfig, hotwords_score), 552),
            ("OfflineRecognizerConfig.rule_fsts", offset_of!(OfflineRecognizerConfig, rule_fsts), 560),
            ("OfflineRecognizerConfig.rule_fars", offset_of!(OfflineRecognizerConfig, rule_fars), 568),
            ("OfflineRecognizerConfig.blank_penalty", offset_of!(OfflineRecognizerConfig, blank_penalty), 576),
            ("OfflineRecognizerConfig.hr", offset_of!(OfflineRecognizerConfig, hr), 584),
            ("OfflineRecognizerConfig.ctc_fst_decoder_config", offset_of!(OfflineRecognizerConfig, ctc_fst_decoder_config), 608),
            ("ModelConfig.tokens", offset_of!(ModelConfig, tokens), 96),
            ("ModelConfig.num_threads", offset_of!(ModelConfig, num_threads), 104),
            ("ModelConfig.debug", offset_of!(ModelConfig, debug), 108),
            ("ModelConfig.provider", offset_of!(ModelConfig, provider), 112),
            ("ModelConfig.model_type", offset_of!(ModelConfig, model_type), 120),
            ("ModelConfig.modeling_unit", offset_of!(ModelConfig, modeling_unit), 128),
            ("ModelConfig.telespeech_ctc", offset_of!(ModelConfig, telespeech_ctc), 144),
            ("ModelConfig.sense_voice", offset_of!(ModelConfig, sense_voice), 152),
            ("ModelConfig.moonshine", offset_of!(ModelConfig, moonshine), 176),
            ("ModelConfig.canary", offset_of!(ModelConfig, canary), 248),
            ("ModelConfig.funasr_nano", offset_of!(ModelConfig, funasr_nano), 312),
            ("ModelConfig.fire_red_asr_ctc", offset_of!(ModelConfig, fire_red_asr_ctc), 400),
            ("ModelConfig.qwen3_asr", offset_of!(ModelConfig, qwen3_asr), 408),
            ("ModelConfig.cohere_transcribe", offset_of!(ModelConfig, cohere_transcribe), 472),
        ] {
            assert_eq!(rust, c, "{name}");
        }
        assert_eq!(offset_of!(ModelConfig, transducer), 0, "the transducer's paths first");
        assert_eq!(offset_of!(RecognizerResult, text), 0, "a result's text first");
    }
}
