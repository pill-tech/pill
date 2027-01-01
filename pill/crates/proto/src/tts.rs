//! Read aloud: replies and asks spoken by the hub, or by the device.
//!
//! Three modes ([`TtsMode`]):
//!
//! 1. **Device** speaks with the device's own voices (Web Speech, only the
//!    voices on the device itself). Nothing reaches the hub. The default.
//! 2. **Local** runs a verified model the hub downloaded into
//!    `<hub_data>/tts/models/<model_id>/`, with a runner it installs into
//!    `<hub_data>/tts/runners/<runtime>/` from an official release archive.
//!    Each file is pinned to its SHA-256 and size; a model is never shipped
//!    with the hub, and is fetched only when the member asks.
//! 3. **Api** reaches a cloud provider with a key the hub keeps in
//!    `keys.db` (`key_ref` names it; the value is never in the record), in
//!    one of two wire formats: `openai_speech` (`POST
//!    {base_url}/audio/speech`) or `elevenlabs` (`POST
//!    {base_url}/text-to-speech/{voice_id}/stream`).
//!
//! The settings are one row of the record, the `tts` row ([`Tts`], key
//! [`TTS_KEY`]), synced to every client. `workspace.read_aloud` keeps the
//! device's voice, its pace and whether an answer is listened for after,
//! as before. Which local models are on disk, and how a download goes, is
//! the hub's to say ([`TtsStatus`]).
//!
//! Spoken text goes to the hub over the client's own connection
//! ([`crate::client::Wanted::TtsSpeak`]) and comes back as audio to that
//! connection alone ([`crate::client::FeedFrame::TtsChunk`]). It is never
//! kept and never logged.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dictation::{LocalModelState, RunnerState};
use crate::ids::Millis;
use crate::Revision;

pub use crate::dictation::{base_url_ok, runner_path_ok, ArchiveFormat, PastedKey, RunnerLib};

/// The key of the one `tts` row.
pub const TTS_KEY: &str = "tts";

/// The part of the app read aloud as the hub serves it is (`crate::features`,
/// without its `feat:`). A hub that does not offer it offers no thread the
/// `tts.*` commands either: a member would say yes to what no page shows him
/// and nothing speaks yet.
pub const HUB_TTS_FEATURE: &str = "hub_tts";

/// The most text one [`crate::client::Wanted::TtsSpeak`] takes, in bytes
/// of UTF-8.
pub const TTS_TEXT_MOST: usize = 32_768;
/// The most audio one [`crate::client::FeedFrame::TtsChunk`] carries,
/// decoded: well under what a pill.link relay holds in flight, so a piece
/// never holds up a sync frame behind it.
pub const TTS_CHUNK_MOST: usize = 256 * 1024;
/// The slowest pace a member may ask for.
pub const TTS_RATE_LEAST: f32 = 0.5;
/// The fastest pace a member may ask for.
pub const TTS_RATE_MOST: f32 = 2.0;
/// The longest a spoken session's id may be.
pub const TTS_SESSION_ID_MOST: usize = 64;
/// How many local syntheses the hub runs at once.
pub const LOCAL_TTS_MOST: usize = 1;

// A piece is whole 16-bit samples, well under what a relay holds in flight
// (768 KiB), and the text bound is far under one.
const _: () = assert!(TTS_CHUNK_MOST.is_multiple_of(2) && TTS_CHUNK_MOST < 768 * 1024 && TTS_TEXT_MOST < TTS_CHUNK_MOST);

/// Whether `id` may name a spoken session: 1 to [`TTS_SESSION_ID_MOST`]
/// ASCII letters, digits, `-` and `_`.
pub fn session_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= TTS_SESSION_ID_MOST && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether a pace may be asked for: within [`TTS_RATE_LEAST`] and
/// [`TTS_RATE_MOST`], a number.
pub fn rate_ok(rate: f32) -> bool {
    rate.is_finite() && (TTS_RATE_LEAST..=TTS_RATE_MOST).contains(&rate)
}

/// Whether a text may be spoken: some words, at most [`TTS_TEXT_MOST`]
/// bytes.
pub fn text_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= TTS_TEXT_MOST
}

// ------------------------------------------------------------- settings

/// Where replies are spoken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TtsMode {
    /// The device's own voices. Nothing reaches the hub.
    #[default]
    Device,
    /// A verified model the hub downloaded and runs itself.
    Local,
    /// A cloud provider, reached with a key the hub keeps.
    Api,
}

/// How a cloud provider is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TtsWireFormat {
    /// `POST {base_url}/audio/speech`, JSON `{model, voice, input}`.
    #[default]
    OpenaiSpeech,
    /// `POST {base_url}/text-to-speech/{voice}/stream`, JSON `{text,
    /// model_id}`, the key in `xi-api-key`.
    Elevenlabs,
}

/// How replies are read aloud: the `tts` row's settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsConfig {
    #[serde(default)]
    pub mode: TtsMode,
    /// A model of the verified catalog, for `local`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_model: String,
    /// A voice of `local_model` ([`TtsVoice::id`]). Empty: the model's
    /// default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_voice: String,
    /// A cloud preset: `openai`, `elevenlabs` or `custom`, for `api`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    /// Where the provider is reached, before the format's own path.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    #[serde(default)]
    pub wire_format: TtsWireFormat,
    /// The model, as the provider names it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_model: String,
    /// The voice, as the provider names it (an ElevenLabs voice id).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_voice: String,
    /// The name of the provider's key among the hub's secrets, `tts:` and
    /// a name. Never the key itself. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_ref: String,
}

impl TtsConfig {
    /// Whether the hub speaks replies: a local model chosen, or a cloud
    /// provider with its address, model (and, for ElevenLabs, voice).
    /// `device` never reaches the hub.
    pub fn hub_configured(&self) -> bool {
        match self.mode {
            TtsMode::Device => false,
            TtsMode::Local => !self.local_model.is_empty(),
            TtsMode::Api => !self.base_url.is_empty() && !self.api_model.is_empty() && (self.wire_format != TtsWireFormat::Elevenlabs || !self.api_voice.is_empty()),
        }
    }
}

/// The `tts` row: how replies are read aloud.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tts {
    #[serde(flatten)]
    pub config: TtsConfig,
    #[serde(default)]
    pub rev: Revision,
    #[serde(default)]
    pub created_rev: Revision,
}

// ------------------------------------------------------------- presets

/// A cloud provider preset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TtsPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub wire_format: TtsWireFormat,
    /// A model to show as an example.
    pub example_model: &'static str,
    /// A voice to show as an example. Empty: the provider's voices have
    /// ids of the member's own account.
    pub example_voice: &'static str,
}

/// Every cloud preset, in the order a screen offers them.
pub fn tts_presets() -> Vec<TtsPreset> {
    vec![
        TtsPreset { id: "openai", label: "OpenAI", base_url: "https://api.openai.com/v1", wire_format: TtsWireFormat::OpenaiSpeech, example_model: "gpt-4o-mini-tts", example_voice: "alloy" },
        TtsPreset { id: "elevenlabs", label: "ElevenLabs", base_url: "https://api.elevenlabs.io/v1", wire_format: TtsWireFormat::Elevenlabs, example_model: "eleven_multilingual_v2", example_voice: "" },
        TtsPreset { id: "custom", label: "Custom", base_url: "", wire_format: TtsWireFormat::OpenaiSpeech, example_model: "tts-1", example_voice: "alloy" },
    ]
}

/// The preset of an id.
pub fn tts_preset(id: &str) -> Option<TtsPreset> {
    tts_presets().into_iter().find(|preset| preset.id == id)
}

/// What every read-aloud key's name begins with: a speech provider is only
/// ever given a secret kept for read aloud, never an account's key, a
/// sign-in's token or dictation's key.
pub const KEY_REF_PREFIX: &str = "tts:";

/// Whether `name` may name a speech provider's key: `tts:` and a name, one
/// word of at most 200 characters, nothing unprintable.
pub fn key_ref_ok(name: &str) -> bool {
    name.len() <= 200 && name.strip_prefix(KEY_REF_PREFIX).is_some_and(|rest| !rest.is_empty() && !rest.chars().any(|c| c.is_whitespace() || c.is_control()))
}

/// Whether `voice` may name a provider's voice: it goes into the
/// provider's address (ElevenLabs' `/text-to-speech/{voice}`), so nothing
/// that would leave that segment or change its query: no `/`, `?`, `#`,
/// `%`, `\` or `..`, and never only dots (`.` is the segment itself).
/// Anything else a provider names a voice by (`+`, `(`, `)`, `-`, `_`,
/// `.`, `:`) stays.
pub fn api_voice_ok(voice: &str) -> bool {
    !voice.contains(['/', '?', '#', '%', '\\']) && !voice.contains("..") && (voice.is_empty() || !voice.chars().all(|c| c == '.'))
}

// --------------------------------------------------------- local models

/// How a local model is run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TtsRuntime {
    /// Phonon, run by `ptts` (`gradium-ai/xn-ptts`).
    PhononPtts,
    /// Kokoro and Supertonic as ONNX, run by `sherpa-onnx-offline-tts`.
    SherpaOnnxTts,
}

impl TtsRuntime {
    /// Its name on the wire and on disk: `phonon_ptts`, `sherpa_onnx_tts`.
    pub fn key(self) -> &'static str {
        match self {
            TtsRuntime::PhononPtts => "phonon_ptts",
            TtsRuntime::SherpaOnnxTts => "sherpa_onnx_tts",
        }
    }
}

/// One voice of a local model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsVoice {
    /// As [`TtsConfig::local_voice`] names it: lowercase letters, digits
    /// and `_`.
    pub id: String,
    pub label: String,
    /// A BCP-47 tag (`en-US`, `en-GB`, `zh`), or `mul` for a voice that
    /// speaks every language of its model.
    pub language: String,
    /// The speaker's number in the model, for `sherpa_onnx_tts` (`--sid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<u32>,
    /// The voice's file in the model's folder, for `phonon_ptts`
    /// (`--voice`): one of the model's [`TtsLocalModel::files`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// Where a model's file is taken from an archive: the archive is the
/// file's `url`, `sha256` and `bytes`; the member kept is this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsUnpack {
    pub format: ArchiveFormat,
    /// The member, a plain path inside the archive.
    pub path: String,
    /// The member's SHA-256, in lowercase hex.
    pub sha256: String,
    pub bytes: u64,
}

/// One file of a local model, pinned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsModelFile {
    /// Its name in the model's folder: one plain name.
    pub name: String,
    pub url: String,
    /// Its SHA-256 (of the archive, for one unpacked), in lowercase hex.
    pub sha256: String,
    pub bytes: u64,
    /// Taken from an archive, rather than kept as fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpack: Option<TtsUnpack>,
}

/// One model of the verified catalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsLocalModel {
    pub id: String,
    pub label: String,
    /// BCP-47 tags of the languages it speaks with the files pinned.
    pub languages: Vec<String>,
    /// What it is best at, in a word or two.
    pub note: String,
    pub runtime: TtsRuntime,
    /// The weights' license, as its card names it (`Apache-2.0`,
    /// `OpenRAIL-M`).
    pub license: String,
    /// What else a member should know of where it comes from. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license_note: String,
    #[serde(default)]
    pub recommended: bool,
    /// The rate of the audio it makes.
    pub sample_rate: u32,
    /// The voice used when none is chosen: one of `voices`.
    pub default_voice: String,
    pub voices: Vec<TtsVoice>,
    pub files: Vec<TtsModelFile>,
}

impl TtsLocalModel {
    /// What is fetched for it.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }

    /// A voice of its own, by id.
    pub fn voice(&self, id: &str) -> Option<&TtsVoice> {
        self.voices.iter().find(|voice| voice.id == id)
    }
}

fn file(name: &str, url: String, sha256: &str, bytes: u64) -> TtsModelFile {
    TtsModelFile { name: name.into(), url, sha256: sha256.into(), bytes, unpack: None }
}

fn voice(id: &str, label: &str, language: &str, sid: Option<u32>, file: Option<&str>) -> TtsVoice {
    TtsVoice { id: id.into(), label: label.into(), language: language.into(), sid, file: file.map(Into::into) }
}

/// The verified catalog: each file pinned to a commit (or an official
/// release asset), its SHA-256 and its size, checked on Boat by running it.
///
/// - **Phonon 31M** (`gradium/phonon-31m-en`, Apache-2.0): the q8 weights,
///   config, tokenizer and default voice, the four files `ptts --model
///   <folder> --lang en --quant q8` reads offline, and eight English voices
///   of `gradium/phonon-voices` (Apache-2.0), each passed as `--voice
///   <file>`.
/// - **Kokoro-82M** (`csukuangfj/kokoro-int8-multi-lang-v1_0`, Apache-2.0):
///   sherpa-onnx v2.0 reads Kokoro without espeak-ng, by lexicon alone, so
///   it speaks the languages a lexicon is pinned for: American English
///   (sherpa-onnx's v2.0 `lexicon-en-us.txt`), British English and Chinese
///   (the model's own), with the English text-normalization FST
///   (`english-tn`, Apache-2.0) and the model's Chinese rule FSTs. Its
///   voices of those languages, by `--sid`.
/// - **Supertonic 3** (`csukuangfj2/sherpa-onnx-supertonic-3-tts-int8-2026-05-11`,
///   weights OpenRAIL-M as `Supertone/supertonic-3` licenses them): 31
///   languages by `--lang`, ten voices by `--sid`.
pub fn tts_local_catalog() -> Vec<TtsLocalModel> {
    const PHONON: &str = "https://huggingface.co/gradium/phonon-31m-en/resolve/0a1604157a6c659480e779361a61f809451d0d49";
    const VOICES: &str = "https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36";
    const KOKORO: &str = "https://huggingface.co/csukuangfj/kokoro-int8-multi-lang-v1_0/resolve/57adb37fc0e8d4bd430cfc1b8f8c2294945b9af2";
    const SHERPA_TTS: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models";
    const SUPERTONIC: &str = "https://huggingface.co/csukuangfj2/sherpa-onnx-supertonic-3-tts-int8-2026-05-11/resolve/cca5a0e6c96e1d2c720986bf7e75fcc81dee3ae4";
    vec![
        TtsLocalModel {
            id: "phonon-31m-en".into(),
            label: "Phonon 31M".into(),
            languages: vec!["en".into()],
            note: "Natural and fast".into(),
            runtime: TtsRuntime::PhononPtts,
            license: "Apache-2.0".into(),
            license_note: String::new(),
            recommended: true,
            sample_rate: 24_000,
            default_voice: "default".into(),
            voices: vec![
            voice("default", "Default", "en-US", None, Some("default-voice.safetensors")),
            voice("zoey", "Zoey", "en-US", None, Some("voice-zoey.safetensors")),
            voice("harper", "Harper", "en-US", None, Some("voice-harper.safetensors")),
            voice("trevor", "Trevor", "en-US", None, Some("voice-trevor.safetensors")),
            voice("preston", "Preston", "en-US", None, Some("voice-preston.safetensors")),
            voice("maeve", "Maeve", "en-GB", None, Some("voice-maeve.safetensors")),
            voice("pippa", "Pippa", "en-GB", None, Some("voice-pippa.safetensors")),
            voice("hugh", "Hugh", "en-GB", None, Some("voice-hugh.safetensors")),
            voice("edwin", "Edwin", "en-GB", None, Some("voice-edwin.safetensors")),
            ],
            files: vec![
                file("config.json", format!("{PHONON}/config.json"), "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85", 4_634),
                file("tokenizer.json", format!("{PHONON}/tokenizer.json"), "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936", 277_967),
                file("model.q8.gguf", format!("{PHONON}/model.q8.gguf"), "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae", 64_512_352),
                file("default-voice.safetensors", format!("{PHONON}/default-voice.safetensors"), "dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a", 256_136),
                file("voice-zoey.safetensors", format!("{VOICES}/voices/NbpkqMVS3CJeq2j8.safetensors"), "97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23", 256_136),
                file("voice-harper.safetensors", format!("{VOICES}/voices/4SZHfMpw-p46Ywgs.safetensors"), "6b3da6e2d796a20c51af892c482bd6509fb88267a221aff83c870843dee2a123", 256_136),
                file("voice-trevor.safetensors", format!("{VOICES}/voices/0zLApsZfVLLNaEGl.safetensors"), "dc1341c8937af5534e6bbcc5c0fc5e7c10312229b59061228074f93683fe2261", 256_136),
                file("voice-preston.safetensors", format!("{VOICES}/voices/qIxlZ7Ei8KvWlyQH.safetensors"), "6e04b84d3ae8751b22bca0a4f63936f9cb648f4f2182b2d0788071ea1c0b68a1", 256_136),
                file("voice-maeve.safetensors", format!("{VOICES}/voices/6PWnV0Nq4wu7RVBT.safetensors"), "56494ee67d533ad227ff0dfd0b1c13ff5aa91f1ad6e596e66c2986ba3005e844", 256_136),
                file("voice-pippa.safetensors", format!("{VOICES}/voices/uem82D50GRv2Dwma.safetensors"), "d41a8f01d6e33450f1ce062d332914da10beee99e585dab531750706f187c48a", 256_136),
                file("voice-hugh.safetensors", format!("{VOICES}/voices/YyKcxPG7iIgS3jsK.safetensors"), "3169d74b47a54d1eb15e4c243f56393abe9fe90c7e1c308ecf96ee67618b152a", 256_136),
                file("voice-edwin.safetensors", format!("{VOICES}/voices/zUCxzrOrugTSis03.safetensors"), "ff1d0735b8b45710462b1d1f846da040f970c6eb62c7c2f36dbfb8e5bde74f1e", 256_136),
            ],
        },
        TtsLocalModel {
            id: "kokoro-82m".into(),
            label: "Kokoro-82M".into(),
            languages: vec!["en-US".into(), "en-GB".into(), "zh".into()],
            note: "Many voices".into(),
            runtime: TtsRuntime::SherpaOnnxTts,
            license: "Apache-2.0".into(),
            license_note: String::new(),
            recommended: false,
            sample_rate: 24_000,
            default_voice: "af_heart".into(),
            voices: vec![
            voice("af_alloy", "Alloy", "en-US", Some(0), None),
            voice("af_aoede", "Aoede", "en-US", Some(1), None),
            voice("af_bella", "Bella", "en-US", Some(2), None),
            voice("af_heart", "Heart", "en-US", Some(3), None),
            voice("af_jessica", "Jessica", "en-US", Some(4), None),
            voice("af_kore", "Kore", "en-US", Some(5), None),
            voice("af_nicole", "Nicole", "en-US", Some(6), None),
            voice("af_nova", "Nova", "en-US", Some(7), None),
            voice("af_river", "River", "en-US", Some(8), None),
            voice("af_sarah", "Sarah", "en-US", Some(9), None),
            voice("af_sky", "Sky", "en-US", Some(10), None),
            voice("am_adam", "Adam", "en-US", Some(11), None),
            voice("am_echo", "Echo", "en-US", Some(12), None),
            voice("am_eric", "Eric", "en-US", Some(13), None),
            voice("am_fenrir", "Fenrir", "en-US", Some(14), None),
            voice("am_liam", "Liam", "en-US", Some(15), None),
            voice("am_michael", "Michael", "en-US", Some(16), None),
            voice("am_onyx", "Onyx", "en-US", Some(17), None),
            voice("am_puck", "Puck", "en-US", Some(18), None),
            voice("am_santa", "Santa", "en-US", Some(19), None),
            voice("bf_alice", "Alice", "en-GB", Some(20), None),
            voice("bf_emma", "Emma", "en-GB", Some(21), None),
            voice("bf_isabella", "Isabella", "en-GB", Some(22), None),
            voice("bf_lily", "Lily", "en-GB", Some(23), None),
            voice("bm_daniel", "Daniel", "en-GB", Some(24), None),
            voice("bm_fable", "Fable", "en-GB", Some(25), None),
            voice("bm_george", "George", "en-GB", Some(26), None),
            voice("bm_lewis", "Lewis", "en-GB", Some(27), None),
            voice("zf_xiaobei", "Xiaobei", "zh", Some(45), None),
            voice("zf_xiaoni", "Xiaoni", "zh", Some(46), None),
            voice("zf_xiaoxiao", "Xiaoxiao", "zh", Some(47), None),
            voice("zf_xiaoyi", "Xiaoyi", "zh", Some(48), None),
            voice("zm_yunjian", "Yunjian", "zh", Some(49), None),
            voice("zm_yunxi", "Yunxi", "zh", Some(50), None),
            voice("zm_yunxia", "Yunxia", "zh", Some(51), None),
            voice("zm_yunyang", "Yunyang", "zh", Some(52), None),
            ],
            files: vec![
                file("model.int8.onnx", format!("{KOKORO}/model.int8.onnx"), "75635ea3b85a32d00094dcdd61a258aba87c160f7c264c304a7b3ae9d734195e", 114_202_993),
                file("voices.bin", format!("{KOKORO}/voices.bin"), "1c5a5b983d3d50d8586d437a51f3faa2da7919ce76a013c081e65671a3447c29", 28_200_960),
                file("tokens.txt", format!("{KOKORO}/tokens.txt"), "6ebb6bb288f20f3ae8d004d3c2ca27697da27c037d75e81a60e2a6a663f95425", 687),
                file("lexicon-en-us.txt", format!("{SHERPA_TTS}/lexicon-en-us.txt"), "8b67ae549a465eee78f92ecb74644ad90c3c58ce65f19c68baf85878a10ef73a", 6_305_773),
                file("lexicon-gb-en.txt", format!("{KOKORO}/lexicon-gb-en.txt"), "c4cbb37316f62210dff52718a7afcaae24f50c032cc75ab47ae67b831d1049e7", 6_366_635),
                file("lexicon-zh.txt", format!("{KOKORO}/lexicon-zh.txt"), "902bc2d20ac7c449c5ecbbbb23c89d12119c03ed5b8ed27f114f0260c9e35229", 2_365_182),
                file("date-zh.fst", format!("{KOKORO}/date-zh.fst"), "eb8aa079ae3cb81d8f4404992f39d61a0cb990947512b5b8d1e54d1f6980e718", 59_154),
                file("number-zh.fst", format!("{KOKORO}/number-zh.fst"), "743f402181fcfebf76cc2f0546b71fa26476e626fbe4e460fb7b4c3a7a8bd5bd", 64_482),
                file("phone-zh.fst", format!("{KOKORO}/phone-zh.fst"), "1ac2b6fa56b1442320c4de7db08353bab8963a2b57f365eebcdd3a2d3562f8d7", 88_630),
                // Its publisher builds this one again under the same address
                // (`export-kokoro-english-tn.yaml`, `overwrite: true`), last on
                // 2026-12-31: a new build fails its pin, and Kokoro with it,
                // until it is pinned anew.
                TtsModelFile {
                    name: "english_tn.fst".into(),
                    url: format!("{SHERPA_TTS}/english-tn.tar.bz2"),
                    sha256: "edbe4f8168ac3831020fccfb6b450590ffd1c2125e3e91db8aa9fab91e73644c".into(),
                    bytes: 360_722,
                    unpack: Some(TtsUnpack { format: ArchiveFormat::TarBz2, path: "english-tn/english_tn.fst".into(), sha256: "513ffe21b20b9a572c2fcb8f81abd5bd9ae0a8e28fbd30454db652f8272f8216".into(), bytes: 5_605_218 }),
                },
            ],
        },
        TtsLocalModel {
            id: "supertonic-3".into(),
            label: "Supertonic 3".into(),
            languages: ["en", "ko", "ja", "ar", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it", "lt", "lv", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi"].map(String::from).to_vec(),
            note: "31 languages".into(),
            runtime: TtsRuntime::SherpaOnnxTts,
            license: "OpenRAIL-M".into(),
            license_note: "Upstream repository archived".into(),
            recommended: false,
            // 44.1 kHz, as sherpa-onnx v2.0.4 writes it (checked on Boat).
            sample_rate: 44_100,
            default_voice: "voice_1".into(),
            voices: vec![
            voice("voice_1", "Voice 1", "mul", Some(0), None),
            voice("voice_2", "Voice 2", "mul", Some(1), None),
            voice("voice_3", "Voice 3", "mul", Some(2), None),
            voice("voice_4", "Voice 4", "mul", Some(3), None),
            voice("voice_5", "Voice 5", "mul", Some(4), None),
            voice("voice_6", "Voice 6", "mul", Some(5), None),
            voice("voice_7", "Voice 7", "mul", Some(6), None),
            voice("voice_8", "Voice 8", "mul", Some(7), None),
            voice("voice_9", "Voice 9", "mul", Some(8), None),
            voice("voice_10", "Voice 10", "mul", Some(9), None),
            ],
            files: vec![
                file("duration_predictor.int8.onnx", format!("{SUPERTONIC}/duration_predictor.int8.onnx"), "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db", 3_700_147),
                file("text_encoder.int8.onnx", format!("{SUPERTONIC}/text_encoder.int8.onnx"), "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff", 36_416_150),
                file("vector_estimator.int8.onnx", format!("{SUPERTONIC}/vector_estimator.int8.onnx"), "20cd86fa5c6effedfda0e7cffe5b0569ca401c440a0c3a1d72bf39286c0db3fd", 78_400_833),
                file("vocoder.int8.onnx", format!("{SUPERTONIC}/vocoder.int8.onnx"), "e923d60f53f95eb1ce235f1dc33ec56d9c057823c96fa6f8acf98f32b0da6152", 25_991_073),
                file("tts.json", format!("{SUPERTONIC}/tts.json"), "42078d3aef1cd43ab43021f3c54f47d2d75ceb4e75f627f118890128b06a0d09", 8_253),
                file("unicode_indexer.bin", format!("{SUPERTONIC}/unicode_indexer.bin"), "8402ca48e5189a8950138580b0fff64db6f072f24ac07cd54ba8b2fbb9883b30", 262_144),
                file("voice.bin", format!("{SUPERTONIC}/voice.bin"), "67d5209b0ee8ce6c74105ffbe12fe6a7628aea3b4ba2fcb308a4a67938a93ce8", 517_168),
            ],
        },
    ]
}

/// Whether an id is one of the verified catalog's.
pub fn in_tts_catalog(id: &str) -> bool {
    tts_local_catalog().iter().any(|model| model.id == id)
}

/// The catalog's model of an id.
pub fn tts_model(id: &str) -> Option<TtsLocalModel> {
    tts_local_catalog().into_iter().find(|model| model.id == id)
}

// -------------------------------------------------------------- runners

/// A runner the hub installs itself: an official release archive, pinned
/// to its SHA-256 and size, and the files taken out of it. As
/// [`crate::dictation::RunnerArchive`], for a text-to-speech runtime.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsRunnerArchive {
    pub runtime: TtsRuntime,
    /// As Rust names it: `linux` or `macos`.
    pub os: String,
    /// As Rust names it: `x86_64` or `aarch64`.
    pub arch: String,
    /// The release, as its project tags it.
    pub version: String,
    pub url: String,
    /// The archive's SHA-256, in lowercase hex.
    pub sha256: String,
    pub bytes: u64,
    pub format: ArchiveFormat,
    /// The folder every file sits in inside the archive (`""` for none).
    #[serde(default)]
    pub root: String,
    /// The runner itself, under `root`.
    pub binary: String,
    /// Other programs kept beside the runner, each a plain file under
    /// `root`, made executable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_binaries: Vec<String>,
    /// The libraries it loads, each a plain file under `root`, kept beside
    /// it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub libs: Vec<RunnerLib>,
    /// The least glibc it runs with, on Linux (`2.35`). Empty: any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub min_glibc: String,
    /// The least macOS it runs on (`15`). Empty: any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub min_macos: String,
    /// The x86-64 level its CPU needs (`x86-64-v3`: AVX2, FMA, F16C).
    /// Empty: any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cpu_level: String,
}

impl TtsRunnerArchive {
    /// Every file taken out of the archive, `(where it is, where it is
    /// kept)`: the runner first, then its other programs, then its
    /// libraries.
    pub fn files(&self) -> Vec<(&str, &str)> {
        std::iter::once((self.binary.as_str(), self.binary.as_str()))
            .chain(self.extra_binaries.iter().map(|path| (path.as_str(), path.as_str())))
            .chain(self.libs.iter().map(|lib| (lib.path.as_str(), if lib.to.is_empty() { lib.path.as_str() } else { lib.to.as_str() })))
            .collect()
    }
}

/// The pinned runners: official release archives, each checked against
/// its SHA-256 and size before anything is taken out of it, all four
/// verified on Boat (their digests as GitHub and the release's own
/// `SHA256SUMS` publish them).
///
/// - Phonon: `gradium-ai/xn-ptts` v0.9.0's `ptts`, one archive a platform
///   (`ptts-0.9.0-<target>/ptts`). Linux needs glibc 2.35 or later, macOS
///   15 or later, and an x86-64 CPU x86-64-v3 (AVX2, FMA, F16C); it links
///   only the C library and `libgcc_s` on Linux. It writes one whole WAV
///   (24 kHz, 16-bit mono) when done (`-o /dev/stdout`, never `-o -`).
/// - Kokoro and Supertonic: `k2-fsa/sherpa-onnx` v2.0.4's `static` builds
///   (with text-to-speech), whose `sherpa-onnx-offline-tts` links only the
///   C library on Linux; kept apart from dictation's v2.0.3 runner.
pub fn tts_runner_catalog() -> Vec<TtsRunnerArchive> {
    const PTTS: &str = "https://github.com/gradium-ai/xn-ptts/releases/download/v0.9.0";
    const SHERPA: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4";
    let ptts = |os: &str, arch: &str, target: &str, sha256: &str, bytes: u64| TtsRunnerArchive {
        runtime: TtsRuntime::PhononPtts,
        os: os.into(),
        arch: arch.into(),
        version: "v0.9.0".into(),
        url: format!("{PTTS}/ptts-0.9.0-{target}.tar.gz"),
        sha256: sha256.into(),
        bytes,
        format: ArchiveFormat::TarGz,
        root: format!("ptts-0.9.0-{target}"),
        binary: "ptts".into(),
        extra_binaries: Vec::new(),
        libs: Vec::new(),
        min_glibc: if os == "linux" { "2.35".into() } else { String::new() },
        min_macos: if os == "macos" { "15".into() } else { String::new() },
        cpu_level: if arch == "x86_64" { "x86-64-v3".into() } else { String::new() },
    };
    let sherpa = |os: &str, arch: &str, flavor: &str, sha256: &str, bytes: u64| TtsRunnerArchive {
        runtime: TtsRuntime::SherpaOnnxTts,
        os: os.into(),
        arch: arch.into(),
        version: "v2.0.4".into(),
        url: format!("{SHERPA}/sherpa-onnx-v2.0.4-{flavor}.tar.bz2"),
        sha256: sha256.into(),
        bytes,
        format: ArchiveFormat::TarBz2,
        root: format!("sherpa-onnx-v2.0.4-{flavor}"),
        binary: "bin/sherpa-onnx-offline-tts".into(),
        extra_binaries: Vec::new(),
        libs: Vec::new(),
        min_glibc: String::new(),
        min_macos: String::new(),
        cpu_level: String::new(),
    };
    vec![
        ptts("linux", "x86_64", "x86_64-unknown-linux-gnu", "29ef8439d772bc67420f51279647fa6491bab4abac8c1e68de61a09b498bfdec", 9_604_141),
        ptts("linux", "aarch64", "aarch64-unknown-linux-gnu", "b463a12780c40ca01636352bf76caa5dd9fb0e461a3d048ff3e5451ee4c1cd39", 9_291_174),
        ptts("macos", "x86_64", "x86_64-apple-darwin", "ecc81d6f3a5b5ef2427a2ddf7a3e08a2dc652944f07740fea9f6138578bd6d07", 8_975_610),
        ptts("macos", "aarch64", "aarch64-apple-darwin", "18acf6351ddee4c8aa91459a2844319276b2c619c1cd35cbd647920f0d34b01a", 8_739_553),
        sherpa("linux", "x86_64", "linux-x64-static", "a2e7e02c39c31727f3066361c211f588c42c0a3eb8cd0554695fcb3f7b73142f", 433_899_363),
        sherpa("linux", "aarch64", "linux-aarch64-static", "431cbd001a24ba93fd7392cd5d43562b3393ce874b10cd408186b1afba41e9ab", 386_366_091),
        sherpa("macos", "x86_64", "osx-x64-static", "ce7e298329a8285a01d36338b3e75b044c001d4004b802d3d0d78fda5c866bfd", 314_183_909),
        sherpa("macos", "aarch64", "osx-arm64-static", "3b0f84c5ac7d703d835ccdb9b119673e3c64cfcb6ef66a20d793f4d04edd89c5", 274_859_943),
    ]
}

/// The pinned runner for a runtime on a platform (`std::env::consts`'s
/// `OS` and `ARCH`), if there is one.
pub fn pinned_tts_runner(catalog: &[TtsRunnerArchive], runtime: TtsRuntime, os: &str, arch: &str) -> Option<TtsRunnerArchive> {
    catalog.iter().find(|r| r.runtime == runtime && r.os == os && r.arch == arch).cloned()
}

// --------------------------------------------------------------- status

/// A catalog model with how it stands on the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TtsCatalogItem {
    pub id: String,
    pub label: String,
    pub languages: Vec<String>,
    pub note: String,
    pub runtime: TtsRuntime,
    pub license: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license_note: String,
    pub recommended: bool,
    pub bytes: u64,
    pub default_voice: String,
    pub voices: Vec<TtsVoice>,
    pub state: LocalModelState,
    /// Bytes received so far, while downloading.
    #[serde(default)]
    pub received: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_at: Option<Millis>,
    /// Whether it is the one in use.
    #[serde(default)]
    pub active: bool,
    /// What a download in progress fetches in all, the runner it needs
    /// included: `received` counts toward it. Left out, `bytes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    /// How the runner it needs stands. Left out when there is one.
    #[serde(default, skip_serializing_if = "RunnerState::is_available")]
    pub runner: RunnerState,
    /// Why the hub's install of its runner failed, or why its machine cannot
    /// run it (`missing`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_error: Option<String>,
}

impl TtsCatalogItem {
    /// A catalog model, not yet on the hub.
    pub fn of(model: &TtsLocalModel) -> TtsCatalogItem {
        TtsCatalogItem {
            id: model.id.clone(),
            label: model.label.clone(),
            languages: model.languages.clone(),
            note: model.note.clone(),
            runtime: model.runtime,
            license: model.license.clone(),
            license_note: model.license_note.clone(),
            recommended: model.recommended,
            bytes: model.bytes(),
            default_voice: model.default_voice.clone(),
            voices: model.voices.clone(),
            state: LocalModelState::NotInstalled,
            received: 0,
            error: None,
            installed_at: None,
            active: false,
            total_bytes: None,
            runner: RunnerState::Available,
            runner_error: None,
        }
    }
}

/// How read aloud stands on the hub. Never a secret's value, never text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TtsStatus {
    /// Whether the hub speaks replies now ([`TtsConfig::hub_configured`],
    /// and the local model installed).
    pub configured: bool,
    pub config: TtsConfig,
    /// Whether the hub keeps a secret under `config.key_ref`.
    pub key_present: bool,
    pub catalog: Vec<TtsCatalogItem>,
    pub presets: Vec<serde_json::Value>,
    /// Where the hub found a runner, by runtime; none found is left out.
    #[serde(default)]
    pub runners: std::collections::BTreeMap<String, String>,
    /// The most text one request takes ([`TTS_TEXT_MOST`]).
    #[serde(default = "text_most")]
    pub text_most: usize,
}

fn text_most() -> usize {
    TTS_TEXT_MOST
}

// ---------------------------------------------------------- commands

/// The arguments of `tts.status`: none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StatusRead {}

/// `tts.set_config`. Each field given replaces the one kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetTtsConfig {
    #[serde(default)]
    pub mode: Option<TtsMode>,
    /// A model of the verified catalog (`tts_status` lists them).
    #[serde(default)]
    pub local_model: Option<String>,
    /// A voice of the local model. Empty: its default.
    #[serde(default)]
    pub local_voice: Option<String>,
    /// `openai`, `elevenlabs` or `custom`. A preset fills in its address
    /// and format where they are not given.
    #[serde(default)]
    pub provider: Option<String>,
    /// HTTPS, or HTTP to this machine.
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub wire_format: Option<TtsWireFormat>,
    /// The model, as the provider names it.
    #[serde(default)]
    pub api_model: Option<String>,
    /// The voice, as the provider names it.
    #[serde(default)]
    pub api_voice: Option<String>,
    /// A kept secret's name for the provider's key: `tts:` and a name;
    /// empty, none. Left out when the provider or its address changes, no
    /// key goes to the new one.
    #[serde(default)]
    pub key_ref: Option<String>,
    /// The provider's key, as the member pasted it in Settings. The hub
    /// takes it out before the command is applied and keeps it in its key
    /// store under `key_ref`: it is never written (not serialized), not in
    /// the schema (no tool sends it) and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<PastedKey>,
}

/// `tts.local_model_download` and `tts.local_model_remove`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TtsLocalModelArgs {
    /// A model of the verified catalog.
    pub model_id: String,
    /// For a download: use the model once it and its runner are installed,
    /// unless how replies are read aloud was changed meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub activate: bool,
    /// For a removal: stop only the install of the runner the model waits
    /// on, the model kept (one in use too).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub runner_only: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex64(sha: &str) -> bool {
        sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    }

    #[test]
    fn it_is_a_part_of_the_app_the_hub_knows() {
        assert!(crate::features::PRODUCT_FEATURES.iter().any(|f| f.id == HUB_TTS_FEATURE));
    }

    /// Every runner is an official release, pinned, one a runtime and a
    /// platform, for the hub's four platforms; its files are plain paths
    /// inside it. Dictation's runners are left as they were.
    #[test]
    fn the_runners_are_pinned_official_releases_for_every_platform() {
        let runners = tts_runner_catalog();
        let mut seen = std::collections::HashSet::new();
        for pin in &runners {
            assert!(seen.insert((pin.runtime, pin.os.clone(), pin.arch.clone())), "two pins for {:?} {} {}", pin.runtime, pin.os, pin.arch);
            assert!(hex64(&pin.sha256), "{}", pin.url);
            assert!(pin.bytes > 1_000_000, "{}", pin.url);
            let (official, version, binary, format) = match pin.runtime {
                TtsRuntime::PhononPtts => ("https://github.com/gradium-ai/xn-ptts/releases/download/v0.9.0/", "v0.9.0", "ptts", ArchiveFormat::TarGz),
                TtsRuntime::SherpaOnnxTts => ("https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/", "v2.0.4", "bin/sherpa-onnx-offline-tts", ArchiveFormat::TarBz2),
            };
            assert!(pin.url.starts_with(official) && pin.version == version && pin.format == format, "{}", pin.url);
            assert!(!pin.url.contains("/main/") && !pin.url.contains("/latest/"), "{}", pin.url);
            let ext = if format == ArchiveFormat::TarGz { ".tar.gz" } else { ".tar.bz2" };
            assert!(runner_path_ok(&pin.root) && pin.url.ends_with(&format!("{}{ext}", pin.root)), "{}", pin.url);
            assert_eq!(pin.files(), [(binary, binary)], "{}", pin.url);
            for (from, to) in pin.files() {
                assert!(runner_path_ok(from) && runner_path_ok(to), "{from} -> {to}");
            }
            if pin.runtime == TtsRuntime::SherpaOnnxTts {
                assert!(pin.root.ends_with("-static"), "the static build, with text-to-speech: {}", pin.root);
            }
        }
        for runtime in [TtsRuntime::PhononPtts, TtsRuntime::SherpaOnnxTts] {
            for (os, arch) in [("linux", "x86_64"), ("linux", "aarch64"), ("macos", "x86_64"), ("macos", "aarch64")] {
                assert!(pinned_tts_runner(&runners, runtime, os, arch).is_some(), "{runtime:?} {os} {arch}");
            }
            assert!(pinned_tts_runner(&runners, runtime, "windows", "x86_64").is_none());
        }
        // What `ptts` needs of the machine is said, so the hub can tell a
        // machine it cannot run on.
        let ptts_x64 = pinned_tts_runner(&runners, TtsRuntime::PhononPtts, "linux", "x86_64").unwrap();
        assert_eq!((ptts_x64.min_glibc.as_str(), ptts_x64.cpu_level.as_str()), ("2.35", "x86-64-v3"));
        let ptts_mac = pinned_tts_runner(&runners, TtsRuntime::PhononPtts, "macos", "aarch64").unwrap();
        assert_eq!((ptts_mac.min_macos.as_str(), ptts_mac.cpu_level.as_str()), ("15", ""));
        // Dictation's own runner stays sherpa-onnx v2.0.3's, untouched.
        assert!(crate::dictation::runner_catalog().iter().filter(|r| r.runtime == crate::dictation::LocalRuntime::ParakeetOnnx).all(|r| r.version == "v2.0.3"));
        assert_eq!((TtsRuntime::PhononPtts.key(), TtsRuntime::SherpaOnnxTts.key()), ("phonon_ptts", "sherpa_onnx_tts"));
        assert_eq!(serde_json::to_value(TtsRuntime::SherpaOnnxTts).unwrap(), TtsRuntime::SherpaOnnxTts.key());
    }

    /// Every model file is pinned to an immutable Hugging Face commit, or
    /// to an official sherpa-onnx release asset, never `main`; every voice
    /// is one the runner can be given; a model's file names are plain and
    /// one each.
    #[test]
    fn the_catalog_is_pinned_and_every_voice_is_runnable() {
        let catalog = tts_local_catalog();
        let ids: Vec<&str> = catalog.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["phonon-31m-en", "kokoro-82m", "supertonic-3"]);
        assert_eq!(catalog.iter().filter(|m| m.recommended).map(|m| m.id.as_str()).collect::<Vec<_>>(), ["phonon-31m-en"]);
        for model in &catalog {
            assert!(!model.files.is_empty() && !model.voices.is_empty() && !model.languages.is_empty(), "{}", model.id);
            assert!(!model.license.is_empty() && [24_000, 44_100].contains(&model.sample_rate), "{}", model.id);
            assert!(model.voice(&model.default_voice).is_some(), "{}: its default voice is one of its own", model.id);
            let mut names = std::collections::HashSet::new();
            for file in &model.files {
                assert!(names.insert(file.name.as_str()), "{}: {} twice", model.id, file.name);
                assert!(runner_path_ok(&file.name) && !file.name.contains('/'), "{}", file.name);
                assert!(hex64(&file.sha256), "{}", file.name);
                assert!(file.bytes > 0, "{}", file.name);
                assert!(!file.url.contains("/main/") && !file.url.contains("/latest/"), "{}", file.url);
                let hf = file.url.strip_prefix("https://huggingface.co/").and_then(|rest| rest.split_once("/resolve/")).map(|(_, rest)| rest.split('/').next().unwrap_or_default());
                let release = file.url.starts_with("https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/");
                assert!(hf.is_some_and(|commit| commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit())) || release, "{}", file.url);
                if let Some(unpack) = &file.unpack {
                    assert!(runner_path_ok(&unpack.path) && hex64(&unpack.sha256) && unpack.bytes > 0, "{}", file.name);
                    assert!(file.url.ends_with(".tar.bz2") && unpack.format == ArchiveFormat::TarBz2, "{}", file.url);
                }
            }
            let mut voices = std::collections::HashSet::new();
            for voice in &model.voices {
                assert!(voices.insert(voice.id.as_str()), "{}: voice {} twice", model.id, voice.id);
                assert!(!voice.id.is_empty() && voice.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{}", voice.id);
                assert!(!voice.label.is_empty() && !voice.language.is_empty());
                match model.runtime {
                    TtsRuntime::PhononPtts => {
                        let file = voice.file.as_deref().unwrap_or_else(|| panic!("{} names its file", voice.id));
                        assert!(voice.sid.is_none() && names.contains(file), "{}: {file} is a file of the model", voice.id);
                    }
                    TtsRuntime::SherpaOnnxTts => assert!(voice.sid.is_some() && voice.file.is_none(), "{} names its speaker", voice.id),
                }
            }
        }
        // Kokoro: no espeak-ng in sherpa-onnx v2.0, so a lexicon for every
        // language it offers, and English numbers read by the TN FST.
        let kokoro = tts_model("kokoro-82m").unwrap();
        let names: Vec<&str> = kokoro.files.iter().map(|f| f.name.as_str()).collect();
        for needed in ["model.int8.onnx", "voices.bin", "tokens.txt", "lexicon-en-us.txt", "lexicon-gb-en.txt", "lexicon-zh.txt", "english_tn.fst"] {
            assert!(names.contains(&needed), "kokoro needs {needed}");
        }
        assert!(!names.iter().any(|n| n.contains("espeak")), "GPL-free: no espeak-ng data");
        assert_eq!(kokoro.languages, ["en-US", "en-GB", "zh"]);
        assert!(kokoro.voices.iter().all(|v| kokoro.languages.contains(&v.language) && v.sid.is_some_and(|sid| sid < 54)));
        assert_eq!(kokoro.voice("af_heart").and_then(|v| v.sid), Some(3));
        let supertonic = tts_model("supertonic-3").unwrap();
        assert_eq!((supertonic.license.as_str(), supertonic.languages.len(), supertonic.voices.len(), supertonic.sample_rate), ("OpenRAIL-M", 31, 10, 44_100));
        // sherpa-onnx takes a speaker past the last without a word: every
        // voice's is within the model's ten.
        assert!(supertonic.voices.iter().all(|v| v.sid.is_some_and(|sid| sid < 10)));
        assert!(!supertonic.license_note.is_empty(), "its upstream repository is archived, and said so");
        let phonon = tts_model("phonon-31m-en").unwrap();
        assert_eq!(phonon.license, "Apache-2.0");
        assert!(phonon.files.iter().any(|f| f.name == "model.q8.gguf"));
        assert!(in_tts_catalog("phonon-31m-en") && !in_tts_catalog("phonon-40m-en") && !in_tts_catalog(""));
        // What the hub fetches for each, in a size a screen can say.
        assert!((60_000_000..80_000_000).contains(&phonon.bytes()), "{}", phonon.bytes());
        assert!((150_000_000..170_000_000).contains(&kokoro.bytes()), "{}", kokoro.bytes());
        assert!((140_000_000..150_000_000).contains(&supertonic.bytes()), "{}", supertonic.bytes());
    }

    /// The presets, keys' names, addresses, bounds and session ids.
    #[test]
    fn presets_keys_addresses_and_bounds_are_checked() {
        let ids: Vec<&str> = tts_presets().iter().map(|p| p.id).collect();
        assert_eq!(ids, ["openai", "elevenlabs", "custom"]);
        let openai = tts_preset("openai").unwrap();
        assert_eq!((openai.base_url, openai.wire_format), ("https://api.openai.com/v1", TtsWireFormat::OpenaiSpeech));
        let eleven = tts_preset("elevenlabs").unwrap();
        assert_eq!((eleven.base_url, eleven.wire_format), ("https://api.elevenlabs.io/v1", TtsWireFormat::Elevenlabs));
        let custom = tts_preset("custom").unwrap();
        assert_eq!((custom.base_url, custom.wire_format), ("", TtsWireFormat::OpenaiSpeech));
        for preset in tts_presets() {
            assert!(preset.base_url.is_empty() || base_url_ok(preset.base_url), "{}", preset.id);
        }
        assert!(tts_preset("groq").is_none());
        assert!(key_ref_ok("tts:openai") && key_ref_ok("tts:eleven-labs_2"));
        for bad in ["tts:", "openai", "dictation:openai", "tts:a b", "tts:a\u{7}", "TTS:openai", &format!("tts:{}", "a".repeat(200))] {
            assert!(!key_ref_ok(bad), "{bad}");
        }
        assert!(base_url_ok("https://api.openai.com/v1") && base_url_ok("http://127.0.0.1:8880/v1") && base_url_ok("http://localhost/v1"));
        assert!(!base_url_ok("http://example.com/v1") && !base_url_ok("ftp://x") && !base_url_ok("https://") && !base_url_ok("http://localhost.evil.com/v1"));
        assert!(rate_ok(0.5) && rate_ok(1.0) && rate_ok(2.0) && !rate_ok(0.49) && !rate_ok(2.01) && !rate_ok(f32::NAN) && !rate_ok(f32::INFINITY));
        assert!(text_ok("Hi.") && text_ok(&"a".repeat(TTS_TEXT_MOST)) && !text_ok(&"a".repeat(TTS_TEXT_MOST + 1)) && !text_ok("  \n"));
        assert_eq!((TTS_TEXT_MOST, TTS_CHUNK_MOST, LOCAL_TTS_MOST), (32_768, 256 * 1024, 1));
        assert!(session_id_ok("5d1c2b7e-0a4f-4e8b-9c3d-6f2a1b0e9d77") && session_id_ok(&"a".repeat(64)));
        assert!(!session_id_ok("") && !session_id_ok(&"a".repeat(65)) && !session_id_ok("a b") && !session_id_ok("a/b") && !session_id_ok("ä"));
    }

    /// The row reads with nothing set as the device's voices, and is
    /// written flat; the hub speaks only once it is told enough.
    #[test]
    fn the_row_defaults_to_the_device_and_says_when_the_hub_speaks() {
        let row: Tts = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(row.config.mode, TtsMode::Device);
        assert!(!row.config.hub_configured());
        assert_eq!(serde_json::to_value(&row).unwrap(), serde_json::json!({ "mode": "device", "wire_format": "openai_speech", "rev": 0, "created_rev": 0 }));
        let local = TtsConfig { mode: TtsMode::Local, local_model: "kokoro-82m".into(), ..Default::default() };
        assert!(local.hub_configured());
        let flat = serde_json::to_value(Tts { config: local.clone(), rev: crate::Revision(3), created_rev: crate::Revision(2) }).unwrap();
        assert_eq!((flat["mode"].as_str(), flat["local_model"].as_str(), flat["rev"].as_u64()), (Some("local"), Some("kokoro-82m"), Some(3)));
        assert_eq!(serde_json::from_value::<Tts>(flat).unwrap().config, local);
        let api = TtsConfig { mode: TtsMode::Api, base_url: "https://api.openai.com/v1".into(), api_model: "gpt-4o-mini-tts".into(), ..Default::default() };
        assert!(api.hub_configured());
        let eleven = TtsConfig { wire_format: TtsWireFormat::Elevenlabs, ..api.clone() };
        assert!(!eleven.hub_configured(), "ElevenLabs needs a voice");
        assert!(TtsConfig { api_voice: "v".into(), ..eleven }.hub_configured());
        assert!(!TtsConfig { mode: TtsMode::Local, ..Default::default() }.hub_configured());
    }

    /// A pasted key is read, never written, shown or in the schema; the
    /// install arguments read as before without their flags.
    #[test]
    fn a_pasted_key_is_read_but_never_written_nor_shown() {
        let set: SetTtsConfig = serde_json::from_value(serde_json::json!({ "mode": "api", "provider": "openai", "key": "sk-secret-value" })).unwrap();
        assert_eq!(set.key.as_ref().map(|k| k.0.as_str()), Some("sk-secret-value"));
        assert!(!serde_json::to_string(&set).unwrap().contains("sk-secret-value"));
        assert!(!format!("{set:?}").contains("sk-secret-value"));
        let schema = serde_json::to_string(&schemars::schema_for!(SetTtsConfig)).unwrap();
        assert!(!schema.contains("\"key\""), "{schema}");
        let command: crate::Command = serde_json::from_value(serde_json::json!({ "name": "tts.set_config", "args": { "mode": "api", "key": "sk-secret-value" } })).unwrap();
        assert!(!serde_json::to_string(&command).unwrap().contains("sk-secret-value"));
        let plain: TtsLocalModelArgs = serde_json::from_value(serde_json::json!({ "model_id": "kokoro-82m" })).unwrap();
        assert!(!plain.activate && !plain.runner_only);
        assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::json!({ "model_id": "kokoro-82m" }));
    }

    /// A provider's voice id stays in its segment of the address: nothing
    /// that leaves it or starts a query, and the characters voices are
    /// named by stay.
    #[test]
    fn an_api_voice_stays_in_its_segment_of_the_address() {
        for ok in ["", "alloy", "21m00Tcm4TlvDq8ikWAM", "en-US+Wavenet(F)", "voice_1.v2", "a.b", "nova:hd"] {
            assert!(api_voice_ok(ok), "{ok}");
        }
        for bad in ["../admin", ".", "..", "...", "a/b", "v?x=1", "v#f", "v%2F", "a\\b", "v..1"] {
            assert!(!api_voice_ok(bad), "{bad}");
        }
    }

    /// A status with nothing past the first fields reads; an item from the
    /// catalog starts as not installed with its runner said as there.
    #[test]
    fn a_status_reads_and_an_item_starts_from_its_model() {
        let status: TtsStatus = serde_json::from_value(serde_json::json!({ "configured": false, "config": {}, "key_present": false, "catalog": [], "presets": [] })).unwrap();
        assert_eq!((status.text_most, status.runners.len()), (TTS_TEXT_MOST, 0));
        let item = TtsCatalogItem::of(&tts_model("supertonic-3").unwrap());
        assert_eq!((item.state, item.runner, item.active, item.license.as_str()), (LocalModelState::NotInstalled, RunnerState::Available, false, "OpenRAIL-M"));
        let value = serde_json::to_value(&item).unwrap();
        assert!(value.get("runner").is_none() && value.get("total_bytes").is_none());
        assert_eq!(serde_json::from_value::<TtsCatalogItem>(value).unwrap(), item);
    }
}
