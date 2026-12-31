//! Metered media and 3D renders (NI-W7): long renders at Runway,
//! ElevenLabs, Replicate and a local Blender, tracked by the hub so a turn
//! never waits on one and no credit is spent unseen.
//!
//! - [`MediaCostEstimate`]: what a render is expected to cost (credits, a
//!   USD range, GPU time) before it starts, and whether it waits for a
//!   person's yes ([`needs_confirmation`]).
//! - [`MediaRenderJob`] (`rnd_…`): one render as the hub keeps it, its
//!   [`MediaRenderState`] (monotonic once terminal), its structured
//!   [`MediaRenderProgress`], and what it delivers: a `final_deliverable`
//!   registered as a Deliverable, or a `working_asset` kept beside its
//!   parent and left out of the Deliverables rail until promoted.
//!
//! Kept by the hub (`media_renders.sqlite`), never the record's: no schema
//! change. Nothing here names a person or spends anything.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::deliverable::DeliverableRole;
use crate::ids::{DeliverableId, Millis, ProjectId, ThreadId};

/// The most renders one list gives.
pub const MEDIA_RENDERS_LIST_MOST: u32 = 200;
/// How many renders a list gives when not told.
pub const MEDIA_RENDERS_LIST_DEFAULT: u32 = 50;
/// The longest a hub-run render may take before it is timed out (never
/// retried on its own: a retry could be billed twice).
pub const MEDIA_RENDER_TIMEOUT_MOST_S: u64 = 600;
/// How long a hub-run render may take when not told.
pub const MEDIA_RENDER_TIMEOUT_DEFAULT_S: u64 = 300;
/// The longest label, operation, model or profile, in characters.
pub const MEDIA_RENDER_TEXT_MOST: usize = 200;
/// The longest error kept, in characters.
pub const MEDIA_RENDER_ERROR_MOST: usize = 500;
/// The most warnings or reasons one estimate keeps.
pub const MEDIA_ESTIMATE_NOTES_MOST: usize = 8;
/// The most outputs one batch asks for.
pub const MEDIA_BATCH_MOST: u32 = 100;

/// At or above this much (USD, the range's top) a render waits for a yes.
pub const CONFIRM_USD_AT: f64 = 0.50;
/// At or above this many credits a render waits for a yes.
pub const CONFIRM_CREDITS_AT: f64 = 50.0;
/// At or above this many outputs at once a render waits for a yes.
pub const CONFIRM_BATCH_AT: u32 = 2;
/// At or above this many Blender frames a render waits for a yes.
pub const CONFIRM_BLENDER_FRAMES_AT: u32 = 24;
/// At or above this many ElevenLabs characters a render waits for a yes.
pub const CONFIRM_ELEVENLABS_CHARS_AT: u32 = 5_000;

/// Where a render runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaProvider {
    Runway,
    Elevenlabs,
    Replicate,
    Blender,
}

impl MediaProvider {
    pub const ALL: [MediaProvider; 4] = [MediaProvider::Runway, MediaProvider::Elevenlabs, MediaProvider::Replicate, MediaProvider::Blender];

    pub fn as_str(self) -> &'static str {
        match self {
            MediaProvider::Runway => "runway",
            MediaProvider::Elevenlabs => "elevenlabs",
            MediaProvider::Replicate => "replicate",
            MediaProvider::Blender => "blender",
        }
    }

    /// The integration's catalog id.
    pub fn integration(self) -> &'static str {
        self.as_str()
    }

    pub fn parse(text: &str) -> Option<MediaProvider> {
        MediaProvider::ALL.into_iter().find(|p| p.as_str().eq_ignore_ascii_case(text.trim()))
    }
}

/// How a render stands. `succeeded`, `failed`, `canceled` and `timed_out`
/// are terminal: a render never leaves one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaRenderState {
    AwaitingApproval,
    Queued,
    Running,
    Succeeded,
    Failed,
    Canceled,
    TimedOut,
}

impl MediaRenderState {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaRenderState::AwaitingApproval => "awaiting_approval",
            MediaRenderState::Queued => "queued",
            MediaRenderState::Running => "running",
            MediaRenderState::Succeeded => "succeeded",
            MediaRenderState::Failed => "failed",
            MediaRenderState::Canceled => "canceled",
            MediaRenderState::TimedOut => "timed_out",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, MediaRenderState::Succeeded | MediaRenderState::Failed | MediaRenderState::Canceled | MediaRenderState::TimedOut)
    }

    /// Waiting, queued or running: what a tray shows.
    pub fn is_active(self) -> bool {
        !self.is_terminal()
    }

    /// Whether a render may move from `self` to `to`: never out of a
    /// terminal state, never back to waiting for a yes once it went on.
    pub fn may_become(self, to: MediaRenderState) -> bool {
        if self.is_terminal() {
            return self == to;
        }
        match to {
            MediaRenderState::AwaitingApproval => self == MediaRenderState::AwaitingApproval,
            // A render only goes on once approved: `media_render.approve`.
            MediaRenderState::Queued => matches!(self, MediaRenderState::Queued),
            MediaRenderState::Running => matches!(self, MediaRenderState::Queued | MediaRenderState::Running),
            MediaRenderState::Succeeded | MediaRenderState::Failed | MediaRenderState::TimedOut => matches!(self, MediaRenderState::Queued | MediaRenderState::Running),
            MediaRenderState::Canceled => true,
        }
    }
}

/// One labeled figure a card or an ask shows (`Estimate` · `$0.80–$1.20`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CostFigure {
    pub label: String,
    pub value: String,
}

/// What a render is expected to cost, before it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaCostEstimate {
    pub provider: MediaProvider,
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default = "one")]
    pub batch_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_est: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usd_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usd_max: Option<f64>,
    #[serde(default = "usd")]
    pub currency: String,
    /// `credits`, `chars`, `gpu-sec` or `local-gpu`.
    pub billing_unit: String,
    /// Expected wall time, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_est_s: Option<f64>,
    #[serde(default)]
    pub local_compute: bool,
    #[serde(default)]
    pub requires_confirmation: bool,
    /// Why it waits for a yes: `cost`, `credits`, `batch`, `frames`,
    /// `characters`, `asked`, `unlisted_rate` (no price is known for it).
    #[serde(default)]
    pub confirmation_reasons: Vec<String>,
    /// `provider_live`, `catalog_model` or `local_estimate`.
    pub quote_source: String,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub ask_figures: Vec<CostFigure>,
}

fn one() -> u32 {
    1
}

fn usd() -> String {
    "USD".to_owned()
}

/// How far a render has come.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaRenderProgress {
    /// `queued`, `allocating`, `rendering`, `encoding`, `uploading` or
    /// `complete`.
    pub stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_current: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_total: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_s: Option<u64>,
}

/// The stages a render's progress names.
pub const MEDIA_RENDER_STAGES: [&str; 6] = ["queued", "allocating", "rendering", "encoding", "uploading", "complete"];

impl MediaRenderProgress {
    /// Checked and held in range: a known stage, a percent of 100 at most,
    /// a frame no later than the last.
    pub fn checked(mut self) -> Result<MediaRenderProgress, String> {
        let stage = self.stage.trim().to_ascii_lowercase();
        if !MEDIA_RENDER_STAGES.contains(&stage.as_str()) {
            return Err(format!("`progress.stage` is one of {}", MEDIA_RENDER_STAGES.join(", ")));
        }
        self.stage = stage;
        if let Some(p) = self.percent {
            self.percent = Some(p.min(100));
        }
        if let (Some(cur), Some(total)) = (self.frame_current, self.frame_total) {
            if cur > total {
                self.frame_current = Some(total);
            }
        }
        if self.percent.is_none() {
            if let (Some(cur), Some(total)) = (self.frame_current, self.frame_total) {
                if total > 0 {
                    self.percent = Some(((u64::from(cur) * 100) / u64::from(total)).min(100) as u8);
                }
            }
        }
        Ok(self)
    }
}

/// One render, as the hub keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaRenderJob {
    /// `rnd_…`.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub provider: MediaProvider,
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub state: MediaRenderState,
    /// What its output becomes: a Deliverable, or a working asset.
    #[serde(default)]
    pub output_role: DeliverableRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_deliverable: Option<DeliverableId>,
    /// The deliverable its output was registered as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliverable_id: Option<DeliverableId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliverable_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The provider's own task id (Runway's, Replicate's prediction).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_estimate: Option<MediaCostEstimate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_credits: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<MediaRenderProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<Millis>,
    /// Who said yes to its cost, when it waited for one or was started
    /// with `approved: true` over the threshold: `member` or `agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<ApprovedBy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_at: Option<Millis>,
}

/// Who approved a render's cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovedBy {
    /// The owner, from its card.
    Member,
    /// The thread itself (`approved: true`).
    Agent,
}

impl MediaRenderJob {
    /// Its output's role when none is said: a working asset when it is
    /// made for a parent, else a final deliverable.
    pub fn default_role(parent: Option<&DeliverableId>) -> DeliverableRole {
        if parent.is_some() {
            DeliverableRole::WorkingAsset
        } else {
            DeliverableRole::FinalDeliverable
        }
    }
}

/// Whether a render id is one the hub mints: `rnd_` and 26 base-32 ULID
/// characters (or a demo's shorter one of the same alphabet).
pub fn is_render_id(id: &str) -> bool {
    crate::deliverable::render_job_id(id).is_ok()
}

// --------------------------------------------------------------- arguments

/// A provider's own quote, when it gives one: it wins over the catalog's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveQuote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usd_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usd_max: Option<f64>,
}

/// `media_render_estimate`, and the cost part of `media_render_start`
/// (flattened there: a field neither knows is refused, never dropped).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaEstimateArgs {
    /// `runway`, `elevenlabs`, `replicate` or `blender`.
    pub provider: MediaProvider,
    /// e.g. `image_to_video`, `text_to_speech`, `sound_effects`, `predict`, `render`.
    pub operation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Outputs asked for at once; 1 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_count: Option<u32>,
    /// Seconds of video or audio per output, or of the source an ElevenLabs
    /// transcript, dub, lipsync, voice change or noise removal is billed by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    /// Frames (Blender).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<u32>,
    /// Characters of text (ElevenLabs speech).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_count: Option<u32>,
    /// Seconds one frame or prediction takes (Blender, Replicate GPU).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds_per_output: Option<f64>,
    /// Replicate's hardware, e.g. `nvidia-l40s`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<String>,
    /// Wait for a yes whatever it costs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_confirmation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_quote: Option<LiveQuote>,
}

fn finite(value: Option<f64>, what: &str) -> Result<Option<f64>, String> {
    match value {
        Some(v) if !v.is_finite() || v < 0.0 => Err(format!("`{what}` is a number, 0 or more")),
        other => Ok(other),
    }
}

/// The longest output, in seconds of video or audio, an estimate takes.
pub const MEDIA_DURATION_MOST_S: f64 = 3_600.0;
/// The longest recording, in seconds, an ElevenLabs estimate billed by its
/// source takes ([`ElevenlabsWork::by_source`]): 10 hours, the longest it
/// transcribes.
pub const MEDIA_SOURCE_MOST_S: f64 = 36_000.0;
/// The longest one output may take on a GPU, in seconds.
pub const MEDIA_SECONDS_PER_OUTPUT_MOST: f64 = 86_400.0;
/// The most frames or characters an estimate takes.
pub const MEDIA_COUNT_MOST: u32 = 1_000_000;

/// A finite number from 0 up to `most`.
fn bounded_number(value: Option<f64>, what: &str, most: f64) -> Result<Option<f64>, String> {
    match finite(value, what)? {
        Some(v) if v > most => Err(format!("`{what}` is at most {most}")),
        other => Ok(other),
    }
}

/// Text held to [`MEDIA_RENDER_TEXT_MOST`] characters on one line.
pub fn render_text(text: &str, what: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("`{what}` cannot be empty"));
    }
    if text.chars().count() > MEDIA_RENDER_TEXT_MOST || text.chars().any(char::is_control) {
        return Err(format!("`{what}` is one line of at most {MEDIA_RENDER_TEXT_MOST} characters"));
    }
    Ok(text.to_owned())
}

/// An error cut to [`MEDIA_RENDER_ERROR_MOST`] characters, on one line.
pub fn render_error(text: &str) -> String {
    let flat: String = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.chars().take(MEDIA_RENDER_ERROR_MOST).collect()
}

// ---------------------------------------------------------------- estimate

/// An operation or a tool's name in one form, to tell it by: lower case,
/// `_` for whatever is no letter or digit.
pub fn normalized_operation(operation: &str) -> String {
    operation.trim().chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// What a Runway operation makes, where the catalog prices it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunwayWork {
    /// Billed per image.
    Image,
    /// Billed per second of video.
    Video,
    /// Anything else Runway bills (an ad, a workflow, an analysis, audio, 3D):
    /// the catalog has no price for it.
    Unlisted,
}

impl RunwayWork {
    /// What `operation` names, in whatever case and separators: whole names
    /// alone, so `analyze_image` is no image made.
    pub fn of(operation: &str) -> RunwayWork {
        match normalized_operation(operation).as_str() {
            "text_to_image" | "image_to_image" | "generate_image" => RunwayWork::Image,
            "image_to_video" | "text_to_video" | "video_to_video" | "generate_video" | "upscale_video" | "video_upscale" | "act_two" | "character_performance" => RunwayWork::Video,
            _ => RunwayWork::Unlisted,
        }
    }
}

/// One Runway credit in dollars.
const RUNWAY_USD_PER_CREDIT: f64 = 0.01;

/// Runway's credits per second of video, by model (1 credit = $0.01).
fn runway_credits_per_second(model: &str) -> Option<f64> {
    Some(match model {
        "gen4_turbo" | "gen3a_turbo" | "act_two" => 5.0,
        "gen4_aleph" => 15.0,
        "upscale_v1" => 2.0,
        "veo3" => 40.0,
        _ => return None,
    })
}

/// Runway's credits per image, by model.
fn runway_credits_per_image(model: &str) -> Option<f64> {
    Some(match model {
        "gen4_image" => 8.0,
        "gen4_image_turbo" => 2.0,
        _ => return None,
    })
}

/// Replicate's dollars per second of hardware.
fn replicate_hardware_usd_per_s(hardware: &str) -> Option<f64> {
    Some(match hardware {
        "cpu" => 0.000_100,
        "nvidia-t4" => 0.000_225,
        "nvidia-l40s" => 0.000_975,
        "nvidia-a100-80gb" => 0.001_400,
        "nvidia-h100" => 0.001_525,
        _ => return None,
    })
}

/// Replicate's fixed dollars per output, for models billed by output.
fn replicate_usd_per_output(model: &str) -> Option<f64> {
    let name = model.rsplit('/').next().unwrap_or(model);
    Some(match name {
        "flux-schnell" => 0.003,
        "flux-dev" => 0.025,
        "flux-1.1-pro" | "flux-pro" => 0.04,
        "flux-1.1-pro-ultra" => 0.06,
        "recraft-v3" => 0.04,
        "ideogram-v3-turbo" => 0.03,
        _ => return None,
    })
}

/// What an ElevenLabs operation makes, by what it is billed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElevenlabsWork {
    /// Text read aloud, by its characters: whatever names nothing below.
    Speech,
    SoundEffects,
    Music,
    Transcript,
    Dubbing,
    Lipsync,
    /// Voice changing and noise removal.
    VoiceChange,
    Image,
    Video,
    VideoUpscale,
    /// A command run in its sandbox, billed by the second at a rate it does
    /// not list.
    Sandbox,
    /// A Flow's nodes or an app, by their tool's own name, and the Flow nodes
    /// no price is listed for, by theirs: its characters say nothing of it.
    Unlisted,
}

impl ElevenlabsWork {
    /// What `operation` names, in whatever case and separators. Work on a
    /// recording is told first (`dub_video`); of the rest, what is made
    /// counts before what it is made with or for (`video_with_sound`,
    /// `music_for_video`).
    pub fn of(operation: &str) -> ElevenlabsWork {
        let op = normalized_operation(operation);
        if matches!(op.as_str(), "creative_generate_in_flow" | "creative_run_flow_nodes" | "creative_run_app" | "composition" | "audio_effects" | "reframe") {
            return ElevenlabsWork::Unlisted;
        }
        let has = |parts: &[&str]| parts.iter().any(|part| op.contains(part));
        // Whole words: `describe` is no `scribe`, `dubstep` no dub.
        let word = |words: &[&str]| op.split('_').any(|w| words.contains(&w));
        if word(&["dub", "dubs", "dubbed", "dubbing"]) {
            return ElevenlabsWork::Dubbing;
        }
        if has(&["lipsync", "lip_sync"]) {
            return ElevenlabsWork::Lipsync;
        }
        if has(&["transcri", "speech_to_text"]) || word(&["scribe", "stt"]) {
            return ElevenlabsWork::Transcript;
        }
        if has(&["speech_to_speech", "voice_chang", "change_voice", "isolat", "noise_remov", "remove_noise", "remove_background_noise", "denois"]) {
            return ElevenlabsWork::VoiceChange;
        }
        let made = ["_with_", "_for_"].iter().filter_map(|joint| op.find(joint)).min().map_or(op.as_str(), |at| &op[..at]);
        // Last: one that also names what the catalog prices keeps its price.
        let sandbox = || has(&["sandbox"]).then_some(ElevenlabsWork::Sandbox);
        Self::made(made).or_else(|| Self::made(&op)).or_else(sandbox).unwrap_or(ElevenlabsWork::Speech)
    }

    /// What is made from nothing recorded, by `op`'s words. None where it
    /// names none of them.
    fn made(op: &str) -> Option<ElevenlabsWork> {
        let has = |parts: &[&str]| parts.iter().any(|part| op.contains(part));
        Some(if has(&["text_to_speech", "voiceover", "narrat"]) || op.split('_').any(|w| w == "tts") {
            ElevenlabsWork::Speech
        } else if has(&["upscal"]) && has(&["video"]) {
            ElevenlabsWork::VideoUpscale
        } else if has(&["to_video", "generate_video", "video_generat", "avatar"]) {
            ElevenlabsWork::Video
        } else if has(&["music"]) {
            ElevenlabsWork::Music
        } else if has(&["sound", "sfx"]) {
            ElevenlabsWork::SoundEffects
        } else if has(&["video"]) {
            ElevenlabsWork::Video
        } else if has(&["image"]) {
            ElevenlabsWork::Image
        } else {
            return None;
        })
    }

    /// Whether it is billed by how long the recording given to it is.
    pub fn by_source(self) -> bool {
        matches!(self, ElevenlabsWork::Transcript | ElevenlabsWork::Dubbing | ElevenlabsWork::Lipsync | ElevenlabsWork::VoiceChange | ElevenlabsWork::VideoUpscale)
    }

    /// Its lowest and highest credits per second (per image for
    /// [`ElevenlabsWork::Image`]), as elevenlabs.io/pricing gave them on
    /// 2026-12-27: apart where each model has a price of its own, which only
    /// its tools' `estimate_only` tells. None for what `estimate` prices by
    /// characters or by whether a length was asked for, and for what has no
    /// listed rate (a sandbox, a Flow, an app). A dub is priced for one language.
    fn credit_rate(self, model: Option<&str>) -> Option<(f64, f64)> {
        Some(match self {
            ElevenlabsWork::Speech | ElevenlabsWork::SoundEffects | ElevenlabsWork::Music | ElevenlabsWork::Sandbox | ElevenlabsWork::Unlisted => return None,
            ElevenlabsWork::Transcript => (330.0 / 60.0, 330.0 / 60.0),
            ElevenlabsWork::VoiceChange => (1_000.0 / 60.0, 1_000.0 / 60.0),
            // 3,000 a minute on v1, 13,500 on v2 and v2.5 (the default).
            ElevenlabsWork::Dubbing if model.is_some_and(|m| m.to_ascii_lowercase().contains("v1")) => (50.0, 50.0),
            ElevenlabsWork::Dubbing => (225.0, 225.0),
            // "From 67"; its API's 4K price ($4.95 a minute) at the credits
            // a dub's ($2.20) comes to.
            ElevenlabsWork::Lipsync => (67.0, 506.25),
            ElevenlabsWork::Image => (250.0, 2_650.0),
            ElevenlabsWork::Video => (234.0, 5_000.0),
            // "From 1,000": no top is given, so a video's.
            ElevenlabsWork::VideoUpscale => (1_000.0, 5_000.0),
        })
    }
}

/// ElevenLabs credits in dollars, lowest and highest: about $0.12–$0.30 per
/// 1,000, by plan.
fn elevenlabs_usd(low: f64, high: f64) -> (Option<f64>, Option<f64>) {
    (Some(low / 1000.0 * 0.12), Some(high / 1000.0 * 0.30))
}

fn money(usd: f64) -> String {
    if usd < 0.01 && usd > 0.0 {
        "<$0.01".to_owned()
    } else {
        format!("${usd:.2}")
    }
}

/// A USD range as a card shows it: `$0.80` or `$0.80–$1.20`.
pub fn usd_range(min: Option<f64>, max: Option<f64>) -> Option<String> {
    match (min, max) {
        (Some(a), Some(b)) if (a - b).abs() < 0.005 => Some(money(b)),
        (Some(a), Some(b)) => Some(format!("{}–{}", money(a), money(b))),
        (None, Some(b)) | (Some(b), None) => Some(money(b)),
        (None, None) => None,
    }
}

/// Seconds as a card shows them: `40s`, `2m`, `1h 5m`.
pub fn short_duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        let (m, rest) = (s / 60, s % 60);
        if rest == 0 { format!("{m}m") } else { format!("{m}m {rest}s") }
    } else {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    }
}

/// Whether, and why, a render waits for a person's yes (the thresholds
/// above, or `require_confirmation`).
pub fn needs_confirmation(estimate: &MediaCostEstimate, asked: bool) -> Vec<String> {
    let mut why = Vec::new();
    if estimate.usd_max.is_some_and(|usd| usd >= CONFIRM_USD_AT) {
        why.push("cost".to_owned());
    }
    if estimate.credits_est.is_some_and(|c| c >= CONFIRM_CREDITS_AT) {
        why.push("credits".to_owned());
    }
    if estimate.batch_count >= CONFIRM_BATCH_AT {
        why.push("batch".to_owned());
    }
    if estimate.provider == MediaProvider::Blender && estimate.frame_count.is_some_and(|f| f >= CONFIRM_BLENDER_FRAMES_AT) {
        why.push("frames".to_owned());
    }
    if estimate.provider == MediaProvider::Elevenlabs && estimate.character_count.is_some_and(|c| c >= CONFIRM_ELEVENLABS_CHARS_AT) {
        why.push("characters".to_owned());
    }
    if asked {
        why.push("asked".to_owned());
    }
    why
}

/// What a render is expected to cost, from the catalog's tables (or the
/// provider's own quote, `live_quote`). What neither prices is never
/// guessed at: it waits for a yes (`unlisted_rate`). Never spends anything.
pub fn estimate(args: &MediaEstimateArgs) -> Result<MediaCostEstimate, String> {
    let operation = render_text(&args.operation, "operation")?;
    let model = args.model.as_deref().map(|m| render_text(m, "model")).transpose()?;
    let batch = args.batch_count.unwrap_or(1);
    if batch == 0 || batch > MEDIA_BATCH_MOST {
        return Err(format!("`batch_count` is 1 to {MEDIA_BATCH_MOST}"));
    }
    let by_source = args.provider == MediaProvider::Elevenlabs && ElevenlabsWork::of(&operation).by_source();
    let duration = bounded_number(args.duration_s, "duration_s", if by_source { MEDIA_SOURCE_MOST_S } else { MEDIA_DURATION_MOST_S })?;
    let per_output = bounded_number(args.seconds_per_output, "seconds_per_output", MEDIA_SECONDS_PER_OUTPUT_MOST)?;
    for (count, what) in [(args.frame_count, "frame_count"), (args.character_count, "character_count")] {
        if count.is_some_and(|n| n > MEDIA_COUNT_MOST) {
            return Err(format!("`{what}` is at most {MEDIA_COUNT_MOST}"));
        }
    }
    let live = args.live_quote.clone().unwrap_or_default();
    let (live_credits, live_min, live_max) = (finite(live.credits, "live_quote.credits")?, finite(live.usd_min, "live_quote.usd_min")?, finite(live.usd_max, "live_quote.usd_max")?);
    let quoted = live_credits.is_some() || live_min.is_some() || live_max.is_some();
    // No price is known for it, neither the catalog's nor a quote.
    let mut unlisted = false;
    // Its model is not the catalog's: priced at the default rate.
    let mut default_rate = false;
    let b = f64::from(batch);
    let mut warnings: Vec<String> = Vec::new();
    let mut credits: Option<f64> = None;
    let (mut usd_min, mut usd_max): (Option<f64>, Option<f64>);
    let duration_est: Option<f64>;
    let mut local = false;
    let mut source = "catalog_model";
    let billing_unit;
    match args.provider {
        MediaProvider::Runway => {
            billing_unit = "credits";
            let work = RunwayWork::of(&operation);
            if work == RunwayWork::Unlisted {
                if !quoted {
                    unlisted = true;
                    warnings.push("Unlisted operation · confirmation required".into());
                }
                (usd_min, usd_max) = (None, None);
                duration_est = duration.filter(|s| *s > 0.0);
            } else {
                let per_image = work == RunwayWork::Image;
                let m = model.as_deref().unwrap_or(if per_image { "gen4_image" } else { "gen4_turbo" });
                let secs = duration.unwrap_or(5.0);
                let rate = if per_image { runway_credits_per_image(m) } else { runway_credits_per_second(m) };
                let rate = rate.unwrap_or_else(|| {
                    unlisted = !quoted;
                    default_rate = true;
                    if per_image { 8.0 } else { 5.0 }
                });
                let each = if per_image { rate } else { rate * secs };
                let c = each * b;
                credits = Some(c);
                usd_min = Some(c * RUNWAY_USD_PER_CREDIT);
                usd_max = Some(c * RUNWAY_USD_PER_CREDIT);
                duration_est = Some(if per_image { 20.0 } else { 45.0 + secs * 6.0 });
            }
        }
        MediaProvider::Elevenlabs => {
            let work = ElevenlabsWork::of(&operation);
            // Credits for one output, lowest and highest, and its time; none
            // where the catalog has no price for it.
            let priced = match (work, work.credit_rate(model.as_deref())) {
                (ElevenlabsWork::Image, Some((low, high))) => Some((low, high, 20.0)),
                (_, Some((low, high))) => {
                    let secs = match duration.filter(|s| *s > 0.0) {
                        Some(secs) => secs,
                        None if work.by_source() => return Err("`duration_s` says how long the recording is: ElevenLabs bills this operation by its source's length".into()),
                        None => 5.0,
                    };
                    let takes_s = match work {
                        ElevenlabsWork::Transcript => 5.0 + secs * 0.05,
                        ElevenlabsWork::VoiceChange => 5.0 + secs * 0.5,
                        ElevenlabsWork::Video => 45.0 + secs * 6.0,
                        _ => 30.0 + secs,
                    };
                    Some((low * secs, high * secs, takes_s))
                }
                (ElevenlabsWork::SoundEffects | ElevenlabsWork::Music, None) => {
                    let music = work == ElevenlabsWork::Music;
                    // A length of nothing is none asked for, never free.
                    let asked = duration.filter(|s| *s > 0.0);
                    let secs = asked.unwrap_or(if music { 30.0 } else { 5.0 });
                    let per = if music { secs * 80.0 } else if asked.is_some() { secs * 40.0 } else { 200.0 };
                    Some((per, per, 5.0 + secs * 0.5))
                }
                (ElevenlabsWork::Sandbox | ElevenlabsWork::Unlisted, None) => {
                    if !quoted {
                        unlisted = true;
                        let why = if work == ElevenlabsWork::Sandbox { "Sandbox credits billed per second · unlisted rate" } else { "Unlisted operation · confirmation required" };
                        warnings.push(why.into());
                    }
                    None
                }
                // No dry run quotes it, so no quote stands in for its text.
                (_, None) if args.character_count.is_none() && normalized_operation(&operation) == "creative_design_voice" => {
                    return Err("`character_count` says how much preview text `creative_design_voice` reads: it has no dry run, so `live_quote` alone does not price it".into());
                }
                // Its own quote alone: what it is billed by was not said.
                (_, None) if args.character_count.is_none() && quoted => None,
                (_, None) => {
                    let chars = args.character_count.ok_or("`character_count` says how much text an ElevenLabs speech render reads: for anything else, name it in `operation` (`transcription`, `dubbing`, `text_to_video`), or give the credits its own dry run quoted in `live_quote`")?;
                    let flash = model.as_deref().is_some_and(|m| m.contains("flash") || m.contains("turbo"));
                    let c = f64::from(chars) * if flash { 0.5 } else { 1.0 };
                    Some((c, c, 3.0 + f64::from(chars) / 400.0))
                }
            };
            billing_unit = if work == ElevenlabsWork::Speech && priced.is_some() { "chars" } else { "credits" };
            if let Some((low, high, takes_s)) = priced {
                // Its own quote is one model's: no range is shown beside it.
                if low < high && live_credits.is_none() {
                    warnings.push("Rate varies by model · highest shown".into());
                }
                credits = Some(high * b);
                (usd_min, usd_max) = elevenlabs_usd(low * b, high * b);
                duration_est = Some(takes_s);
            } else {
                (usd_min, usd_max) = (None, None);
                duration_est = duration.filter(|s| *s > 0.0);
            }
        }
        MediaProvider::Replicate => {
            match model.as_deref().and_then(replicate_usd_per_output) {
                Some(each) => {
                    billing_unit = "credits";
                    usd_min = Some(each * b);
                    usd_max = Some(each * b);
                    duration_est = Some(per_output.unwrap_or(8.0) * b);
                }
                None => {
                    billing_unit = "gpu-sec";
                    let hardware = args.hardware.as_deref().unwrap_or("nvidia-a100-80gb");
                    let rate = replicate_hardware_usd_per_s(hardware).unwrap_or_else(|| {
                        warnings.push("Unlisted hardware · A100 rate".into());
                        0.001_400
                    });
                    let secs = per_output.unwrap_or(30.0) * b;
                    if model.is_none() || per_output.is_none() {
                        warnings.push("GPU time estimated".into());
                    }
                    usd_min = Some(rate * secs * 0.5);
                    usd_max = Some(rate * secs * 1.5);
                    duration_est = Some(secs);
                }
            }
        }
        MediaProvider::Blender => {
            billing_unit = "local-gpu";
            local = true;
            source = "local_estimate";
            let frames = args.frame_count.unwrap_or(1).max(1);
            let engine_eevee = model.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains("eevee"));
            let each = per_output.unwrap_or(if engine_eevee { 2.0 } else { 10.0 });
            duration_est = Some(each * f64::from(frames) * b);
            usd_min = Some(0.0);
            usd_max = Some(0.0);
        }
    }
    // The catalog's figures, kept: a provider's own quote is shown, but
    // never lowers what waits for a yes (the gate takes the higher).
    let (catalog_credits, catalog_usd_max) = (credits, usd_max);
    if quoted {
        source = "provider_live";
        // ElevenLabs (`estimate_only`) and Runway (`estimate_cost`) quote
        // credits alone: in dollars as their tables' are.
        if let (Some(c), None, None) = (live_credits, live_min, live_max) {
            match args.provider {
                MediaProvider::Elevenlabs => (usd_min, usd_max) = elevenlabs_usd(c, c),
                MediaProvider::Runway => (usd_min, usd_max) = (Some(c * RUNWAY_USD_PER_CREDIT), Some(c * RUNWAY_USD_PER_CREDIT)),
                MediaProvider::Replicate | MediaProvider::Blender => {}
            }
        }
        credits = live_credits.or(credits);
        usd_min = live_min.or(live_max).or(usd_min);
        usd_max = live_max.or(live_min).or(usd_max);
    }
    if let (Some(a), Some(b)) = (usd_min, usd_max) {
        if a > b {
            usd_min = Some(b);
            usd_max = Some(a);
        }
    }
    if default_rate {
        // Whether the default rate, over the quote, is what the gate holds.
        let over = |rate: Option<f64>, said: Option<f64>| rate.zip(said).is_some_and(|(rate, said)| rate - said > 1e-6);
        let priced_by = if !quoted {
            "default rate"
        } else if over(catalog_credits, credits) || over(catalog_usd_max, usd_max) {
            "default-rate floor"
        } else {
            "provider quote"
        };
        warnings.push(format!("Unlisted model · {priced_by}"));
    }
    let mut estimate = MediaCostEstimate {
        provider: args.provider,
        operation,
        model,
        batch_count: batch,
        duration_s: duration,
        frame_count: args.frame_count,
        character_count: args.character_count,
        credits_est: credits.map(|c| (c * 100.0).round() / 100.0),
        usd_min: usd_min.map(|u| (u * 10_000.0).round() / 10_000.0),
        usd_max: usd_max.map(|u| (u * 10_000.0).round() / 10_000.0),
        currency: usd(),
        billing_unit: billing_unit.to_owned(),
        duration_est_s: duration_est.map(f64::round),
        local_compute: local,
        requires_confirmation: false,
        confirmation_reasons: Vec::new(),
        quote_source: source.to_owned(),
        warnings,
        ask_figures: Vec::new(),
    };
    let gate = MediaCostEstimate {
        credits_est: higher(estimate.credits_est, catalog_credits),
        usd_max: higher(estimate.usd_max, catalog_usd_max),
        ..estimate.clone()
    };
    let mut reasons = needs_confirmation(&gate, args.require_confirmation);
    if unlisted {
        reasons.push("unlisted_rate".to_owned());
    }
    estimate.requires_confirmation = !reasons.is_empty();
    estimate.confirmation_reasons = reasons;
    estimate.warnings.truncate(MEDIA_ESTIMATE_NOTES_MOST);
    estimate.ask_figures = figures(&estimate, None);
    Ok(estimate)
}

/// The higher of two figures, either one alone when the other is not known.
fn higher(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// The estimate's labeled figures (`Estimate`, `Batch`, `Est. time`,
/// `Output`), as a card or an ask shows them: no sentence, no id.
pub fn figures(estimate: &MediaCostEstimate, role: Option<DeliverableRole>) -> Vec<CostFigure> {
    let mut out = Vec::new();
    let cost = if estimate.local_compute {
        Some("Local GPU".to_owned())
    } else {
        match (usd_range(estimate.usd_min, estimate.usd_max), estimate.credits_est) {
            (Some(usd), Some(c)) if estimate.billing_unit == "credits" => Some(format!("{usd} · {} credits", c.round() as u64)),
            (Some(usd), _) => Some(usd),
            (None, Some(c)) => Some(format!("{} credits", c.round() as u64)),
            (None, None) => None,
        }
    };
    if let Some(cost) = cost {
        out.push(CostFigure { label: "Estimate".into(), value: cost });
    }
    out.push(CostFigure { label: "Batch".into(), value: estimate.batch_count.to_string() });
    if let Some(secs) = estimate.duration_est_s {
        out.push(CostFigure { label: "Est. time".into(), value: format!("~{}", short_duration(secs)) });
    }
    if let Some(role) = role {
        out.push(CostFigure { label: "Output".into(), value: if role.is_final() { "Deliverable".into() } else { "Working asset".into() } });
    }
    out
}

// ---------------------------------------------------------- render reads

/// `media_renders.list`: renders the caller sees, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaRendersListArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_deliverable: Option<DeliverableId>,
    /// Only those waiting for a yes, queued or running.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_only: bool,
    /// 50 when left out, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `media_renders.get`, `media_render.approve`, `media_render.cancel`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaRenderOn {
    pub render: String,
}

/// The hub's own commands of renders: never the record's.
pub const MEDIA_RENDER_APPROVE_COMMAND: &str = "media_render.approve";
pub const MEDIA_RENDER_CANCEL_COMMAND: &str = "media_render.cancel";
pub const MEDIA_RENDER_UPSERT_COMMAND: &str = "media_render.upsert";
/// Every one of them.
pub const MEDIA_RENDER_COMMANDS: [&str; 3] = [MEDIA_RENDER_APPROVE_COMMAND, MEDIA_RENDER_CANCEL_COMMAND, MEDIA_RENDER_UPSERT_COMMAND];
/// The app's reads of renders.
pub const MEDIA_RENDERS_LIST_READ: &str = "media_renders.list";
pub const MEDIA_RENDERS_GET_READ: &str = "media_renders.get";
pub const MEDIA_RENDER_READS: [&str; 2] = [MEDIA_RENDERS_LIST_READ, MEDIA_RENDERS_GET_READ];

#[cfg(test)]
mod tests {
    use super::*;

    fn args(provider: MediaProvider, operation: &str) -> MediaEstimateArgs {
        MediaEstimateArgs {
            provider,
            operation: operation.into(),
            model: None,
            batch_count: None,
            duration_s: None,
            frame_count: None,
            character_count: None,
            seconds_per_output: None,
            hardware: None,
            require_confirmation: false,
            live_quote: None,
        }
    }

    #[test]
    fn media_render_runway_single_clip_is_under_the_threshold_and_a_batch_waits() {
        let one = estimate(&MediaEstimateArgs { model: Some("gen4_turbo".into()), duration_s: Some(5.0), ..args(MediaProvider::Runway, "image_to_video") }).unwrap();
        assert_eq!(one.credits_est, Some(25.0));
        assert_eq!((one.usd_min, one.usd_max), (Some(0.25), Some(0.25)));
        assert!(!one.requires_confirmation, "{one:?}");
        assert_eq!(one.billing_unit, "credits");
        assert_eq!(one.quote_source, "catalog_model");
        let three = estimate(&MediaEstimateArgs { model: Some("gen4_turbo".into()), duration_s: Some(10.0), batch_count: Some(3), ..args(MediaProvider::Runway, "image_to_video") }).unwrap();
        assert_eq!(three.credits_est, Some(150.0));
        assert!(three.requires_confirmation);
        assert_eq!(three.confirmation_reasons, ["cost", "credits", "batch"]);
        let labels: Vec<&str> = three.ask_figures.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["Estimate", "Batch", "Est. time"]);
        assert_eq!(three.ask_figures[0].value, "$1.50 · 150 credits");
    }

    #[test]
    fn media_render_thresholds_for_each_provider() {
        let blender = estimate(&MediaEstimateArgs { frame_count: Some(24), ..args(MediaProvider::Blender, "render") }).unwrap();
        assert!(blender.local_compute && blender.requires_confirmation);
        assert_eq!(blender.confirmation_reasons, ["frames"]);
        assert_eq!(blender.quote_source, "local_estimate");
        assert_eq!(blender.billing_unit, "local-gpu");
        assert_eq!(blender.ask_figures[0].value, "Local GPU");
        let still = estimate(&MediaEstimateArgs { frame_count: Some(1), ..args(MediaProvider::Blender, "render") }).unwrap();
        assert!(!still.requires_confirmation);
        let speech = estimate(&MediaEstimateArgs { character_count: Some(5_000), model: Some("eleven_flash_v2_5".into()), ..args(MediaProvider::Elevenlabs, "text_to_speech") }).unwrap();
        assert!(speech.confirmation_reasons.contains(&"characters".to_owned()), "{speech:?}");
        assert!(estimate(&args(MediaProvider::Elevenlabs, "text_to_speech")).is_err(), "speech says its characters");
        let sfx = estimate(&MediaEstimateArgs { duration_s: Some(1.0), ..args(MediaProvider::Elevenlabs, "sound_effects") }).unwrap();
        assert!(!sfx.requires_confirmation, "{sfx:?}");
        let asked = estimate(&MediaEstimateArgs { require_confirmation: true, ..sfx_args() }).unwrap();
        assert_eq!(asked.confirmation_reasons, ["asked"]);
        let flux = estimate(&MediaEstimateArgs { model: Some("black-forest-labs/flux-schnell".into()), ..args(MediaProvider::Replicate, "predict") }).unwrap();
        assert_eq!(flux.usd_max, Some(0.003));
        let gpu = estimate(&MediaEstimateArgs { model: Some("someone/custom".into()), seconds_per_output: Some(600.0), ..args(MediaProvider::Replicate, "predict") }).unwrap();
        assert_eq!(gpu.billing_unit, "gpu-sec");
        assert!(gpu.requires_confirmation, "{gpu:?}");
    }

    fn sfx_args() -> MediaEstimateArgs {
        MediaEstimateArgs { duration_s: Some(1.0), ..args(MediaProvider::Elevenlabs, "sound_effects") }
    }

    /// What ElevenLabs bills by length or by output is priced so, never by a
    /// few characters given with it, and waits for a yes.
    #[test]
    fn media_render_elevenlabs_work_is_priced_by_its_own_unit() {
        let eleven = |operation: &str, duration_s: Option<f64>| MediaEstimateArgs { duration_s, character_count: Some(12), ..args(MediaProvider::Elevenlabs, operation) };
        for (operation, duration_s, credits, usd) in [
            ("speech_to_text", Some(600.0), 3_300.0, (0.396, 0.99)),
            ("Transcribe audio", Some(60.0), 330.0, (0.0396, 0.099)),
            ("dubbing", Some(60.0), 13_500.0, (1.62, 4.05)),
            ("audio-isolation", Some(60.0), 1_000.0, (0.12, 0.3)),
            ("speech_to_speech", Some(60.0), 1_000.0, (0.12, 0.3)),
            ("lipsync", Some(10.0), 5_062.5, (0.0804, 1.5188)),
            ("text_to_video", Some(8.0), 40_000.0, (0.2246, 12.0)),
            ("flows video create", None, 25_000.0, (0.1404, 7.5)),
            ("upscale_video", Some(2.0), 10_000.0, (0.24, 3.0)),
            ("text_to_image", None, 2_650.0, (0.03, 0.795)),
        ] {
            let said = estimate(&eleven(operation, duration_s)).unwrap_or_else(|why| panic!("{operation}: {why}"));
            assert_eq!((said.credits_est, said.billing_unit.as_str()), (Some(credits), "credits"), "{operation}");
            assert_eq!((said.usd_min, said.usd_max), (Some(usd.0), Some(usd.1)), "{operation}");
            assert!(said.requires_confirmation, "{operation}: {said:?}");
            assert_eq!(said.warnings.is_empty(), !["lipsync", "text_to_video", "flows video create", "upscale_video", "text_to_image"].contains(&operation), "{operation}: {:?}", said.warnings);
        }
        // A length of 0 is priced as one left out, never as nothing.
        for (operation, credits) in [("sound_effects", 200.0), ("music", 2_400.0), ("text_to_video", 25_000.0)] {
            for duration_s in [None, Some(0.0)] {
                let said = estimate(&eleven(operation, duration_s)).unwrap();
                assert_eq!((said.credits_est, said.requires_confirmation), (Some(credits), true), "{operation} {duration_s:?}");
            }
        }
        // Each language of a dub is billed; v1 costs less.
        let dubs = estimate(&MediaEstimateArgs { batch_count: Some(3), model: Some("dubbing_v1".into()), ..eleven("dubbing", Some(60.0)) }).unwrap();
        assert_eq!(dubs.credits_est, Some(9_000.0));
        // No length, or none at all, is never priced as nothing.
        for operation in ["speech_to_text", "dub_video", "lip-sync", "voice_changer", "noise_removal", "video_upscale"] {
            for duration_s in [None, Some(0.0)] {
                let why = estimate(&eleven(operation, duration_s)).unwrap_err();
                assert!(why.contains("`duration_s`"), "{operation}: {why}");
            }
        }
        // Its own quote is shown, in dollars too; the range still asks.
        let quoted = estimate(&MediaEstimateArgs { live_quote: Some(LiveQuote { credits: Some(40.0), usd_min: None, usd_max: None }), ..eleven("text_to_video", Some(5.0)) }).unwrap();
        assert_eq!((quoted.credits_est, quoted.usd_min, quoted.usd_max), (Some(40.0), Some(0.0048), Some(0.012)));
        assert!(quoted.requires_confirmation && quoted.warnings.is_empty(), "{quoted:?}");
        // A recording may be longer than an output is.
        assert!(estimate(&eleven("transcription", Some(MEDIA_SOURCE_MOST_S))).is_ok());
        assert!(estimate(&eleven("transcription", Some(MEDIA_SOURCE_MOST_S + 1.0))).is_err());
        assert!(estimate(&eleven("text_to_video", Some(MEDIA_DURATION_MOST_S + 1.0))).is_err());
    }

    #[test]
    fn media_render_elevenlabs_operations_are_told_apart() {
        use ElevenlabsWork::*;
        for (operation, work) in [
            ("text_to_speech", Speech),
            ("TTS", Speech),
            ("video voiceover", Speech),
            ("voice_design", Speech),
            ("sound_effects", SoundEffects),
            ("text-to-sound-effects", SoundEffects),
            ("sound_effects_for_video", SoundEffects),
            ("music", Music),
            ("music_for_video", Music),
            ("stt", Transcript),
            ("creative_transcribe_audio", Transcript),
            ("dub_video", Dubbing),
            ("lip_sync_video", Lipsync),
            ("voice changer", VoiceChange),
            ("remove_background_noise", VoiceChange),
            ("image_to_video", Video),
            ("generate_video_with_sound", Video),
            ("video_with_sound", Video),
            ("video with voiceover", Video),
            ("clip_with_sound", SoundEffects),
            ("video_with_dubbing", Dubbing),
            ("dubbed_video", Dubbing),
            ("dubstep_music", Music),
            ("describe_image", Image),
            ("subscribe", Speech),
            ("scribe_v2", Transcript),
            ("avatar", Video),
            ("video-to-music", Music),
            ("edit_image", Image),
            ("image_upscale", Image),
            ("video_upscaling", VideoUpscale),
            // Flow nodes with no listed price, by their whole name alone.
            ("composition", Unlisted),
            ("audio-effects", Unlisted),
            ("Reframe", Unlisted),
            ("music_composition", Music),
            ("reframe_video", Video),
        ] {
            assert_eq!(ElevenlabsWork::of(operation), work, "{operation}");
        }
    }

    /// What the catalog has no price for: a quote prices it, and with none it
    /// waits for a yes, no figure made up.
    #[test]
    fn media_render_elevenlabs_takes_a_quote_alone_and_never_guesses_a_sandbox() {
        let quote = |credits: f64| Some(LiveQuote { credits: Some(credits), usd_min: None, usd_max: None });
        let eleven = |operation: &str, live_quote: Option<LiveQuote>| MediaEstimateArgs { duration_s: Some(30.0), live_quote, ..args(MediaProvider::Elevenlabs, operation) };
        for operation in ["creative_execute_sandbox", "Execute sandbox", "sandbox"] {
            assert_eq!(ElevenlabsWork::of(operation), ElevenlabsWork::Sandbox, "{operation}");
            let said = estimate(&eleven(operation, None)).unwrap();
            assert_eq!((said.credits_est, said.usd_min, said.usd_max, said.duration_est_s), (None, None, None, Some(30.0)), "{operation}");
            assert_eq!((said.billing_unit.as_str(), said.quote_source.as_str(), said.requires_confirmation), ("credits", "catalog_model", true), "{operation}");
            assert_eq!(said.confirmation_reasons, ["unlisted_rate"], "{operation}");
            assert_eq!(said.warnings, ["Sandbox credits billed per second · unlisted rate"], "{operation}");
            // A length says nothing of its rate; nor do characters.
            let odd = estimate(&MediaEstimateArgs { duration_s: Some(0.0), character_count: Some(1), ..eleven(operation, None) }).unwrap();
            assert_eq!((odd.credits_est, odd.duration_est_s, odd.requires_confirmation), (None, None, true), "{operation}");
        }
        // One that names what the catalog prices keeps that price.
        assert_eq!(ElevenlabsWork::of("sandbox_text_to_video"), ElevenlabsWork::Video);
        // A Flow or an app makes any kind, and no price is listed for three of
        // a Flow's nodes: a character says nothing of them. Priced as music, a
        // sound or a video, those three would wait whatever they were quoted.
        for operation in ["creative_generate_in_flow", "creative_run_flow_nodes", "creative_run_app", "Creative run app", "composition", "audio_effects", "reframe"] {
            assert_eq!(ElevenlabsWork::of(operation), ElevenlabsWork::Unlisted, "{operation}");
            for live_quote in [None, Some(LiveQuote::default())] {
                let said = estimate(&MediaEstimateArgs { character_count: Some(1), ..eleven(operation, live_quote) }).unwrap();
                assert_eq!((said.credits_est, said.usd_min, said.usd_max, said.billing_unit.as_str()), (None, None, None, "credits"), "{operation}");
                assert_eq!((said.requires_confirmation, said.confirmation_reasons.as_slice()), (true, ["unlisted_rate".to_owned()].as_slice()), "{operation}");
                assert_eq!(said.warnings, ["Unlisted operation · confirmation required"], "{operation}");
            }
            let quoted = estimate(&MediaEstimateArgs { character_count: Some(1), ..eleven(operation, quote(40.0)) }).unwrap();
            assert_eq!((quoted.credits_est, quoted.billing_unit.as_str(), quoted.requires_confirmation), (Some(40.0), "credits", false), "{operation}: {quoted:?}");
            let unsaid = estimate(&MediaEstimateArgs { duration_s: None, ..eleven(operation, quote(40.0)) }).unwrap();
            assert_eq!((unsaid.credits_est, unsaid.duration_est_s, unsaid.requires_confirmation), (Some(40.0), None, false), "{operation}: {unsaid:?}");
        }
        for operation in ["creative_execute_sandbox", "run_app", "creative_run_app", "composition", "audio_effects", "reframe", "llm", "creative_generate_in_flow", "creative_run_flow_nodes", "text_to_speech"] {
            let low = estimate(&eleven(operation, quote(40.0))).unwrap_or_else(|why| panic!("{operation}: {why}"));
            assert_eq!((low.credits_est, low.usd_min, low.usd_max, low.duration_est_s), (Some(40.0), Some(0.0048), Some(0.012), Some(30.0)), "{operation}");
            assert_eq!((low.billing_unit.as_str(), low.quote_source.as_str()), ("credits", "provider_live"), "{operation}");
            assert!(!low.requires_confirmation && low.warnings.is_empty(), "{operation}: {low:?}");
            let high = estimate(&eleven(operation, quote(400.0))).unwrap();
            assert_eq!(high.confirmation_reasons, ["credits"], "{operation}");
        }
        // Dollars alone are a quote too.
        let usd = estimate(&eleven("creative_run_app", Some(LiveQuote { usd_max: Some(0.8), ..Default::default() }))).unwrap();
        assert_eq!((usd.credits_est, usd.usd_min, usd.usd_max), (None, Some(0.8), Some(0.8)));
        assert_eq!(usd.confirmation_reasons, ["cost"]);
        // Neither, or a quote that says nothing.
        for live_quote in [None, Some(LiveQuote::default())] {
            let why = estimate(&eleven("run_app", live_quote.clone())).unwrap_err();
            assert!(why.contains("`character_count`") && why.contains("`live_quote`"), "{why}");
            assert!(estimate(&eleven("creative_execute_sandbox", live_quote)).unwrap().requires_confirmation);
        }
        // What its source's length prices still says it, quoted or not.
        for operation in ["transcription", "dubbing", "lipsync", "voice_changer", "video_upscale"] {
            let why = estimate(&MediaEstimateArgs { duration_s: None, ..eleven(operation, quote(1.0)) }).unwrap_err();
            assert!(why.contains("`duration_s`"), "{operation}: {why}");
        }
    }

    #[test]
    fn media_render_runway_prices_only_what_the_catalog_lists() {
        let quote = |credits: f64| Some(LiveQuote { credits: Some(credits), usd_min: None, usd_max: None });
        for operation in ["text_to_image", "image_to_image", "generate_image", "Text to Image", "generate-image"] {
            let said = estimate(&args(MediaProvider::Runway, operation)).unwrap();
            assert_eq!((said.credits_est, said.duration_est_s, said.requires_confirmation), (Some(8.0), Some(20.0), false), "{operation}");
        }
        for operation in ["image_to_video", "text_to_video", "video_to_video", "generate_video", "upscale_video", "video_upscale", "act_two", "character_performance", "Image-to-Video"] {
            let said = estimate(&args(MediaProvider::Runway, operation)).unwrap();
            assert_eq!((said.credits_est, said.usd_max, said.requires_confirmation), (Some(25.0), Some(0.25), false), "{operation}");
            assert!(said.warnings.is_empty(), "{operation}: {said:?}");
        }
        for operation in [
            "create_ad", "run_workflow", "analyze_image", "analyze_video", "analyze_audio", "generate_3d_model", "generate_music", "generate_sound_effect", "generate_speech", "message_agent_run", "answer_agent_run", "swap_character", "localize_ad",
            "remove_image_background", "upscale_image", "edit_video", "something new",
        ] {
            let bare = estimate(&MediaEstimateArgs { model: Some("gen4_turbo".into()), duration_s: Some(5.0), ..args(MediaProvider::Runway, operation) }).unwrap();
            assert_eq!((bare.credits_est, bare.usd_min, bare.usd_max, bare.duration_est_s), (None, None, None, Some(5.0)), "{operation}");
            assert_eq!((bare.billing_unit.as_str(), bare.requires_confirmation), ("credits", true), "{operation}");
            assert_eq!(bare.confirmation_reasons, ["unlisted_rate"], "{operation}");
            assert_eq!(bare.warnings, ["Unlisted operation · confirmation required"], "{operation}");
            assert_eq!(bare.ask_figures[0].label, "Batch", "no figure made up: {bare:?}");
            let low = estimate(&MediaEstimateArgs { live_quote: quote(12.0), ..args(MediaProvider::Runway, operation) }).unwrap();
            assert_eq!((low.credits_est, low.usd_min, low.usd_max, low.duration_est_s), (Some(12.0), Some(0.12), Some(0.12), None), "{operation}");
            assert_eq!((low.quote_source.as_str(), low.requires_confirmation, low.warnings.len()), ("provider_live", false, 0), "{operation}: {low:?}");
            let high = estimate(&MediaEstimateArgs { live_quote: quote(60.0), ..args(MediaProvider::Runway, operation) }).unwrap();
            assert_eq!(high.confirmation_reasons, ["cost", "credits"], "{operation}");
        }
        let batch = estimate(&MediaEstimateArgs { batch_count: Some(2), require_confirmation: true, ..args(MediaProvider::Runway, "create_ad") }).unwrap();
        assert_eq!(batch.confirmation_reasons, ["batch", "asked", "unlisted_rate"]);
    }

    /// A model the catalog does not list waits for a yes unless Runway
    /// quoted it; a quote still never goes under the default rate's gate.
    #[test]
    fn media_render_runway_unlisted_model_waits_unless_quoted() {
        for (operation, model, credits) in [("generate_video", "seedance-2.0", 10.0), ("image_to_video", "gen4_image", 10.0), ("generate_image", "gpt-image-2", 8.0)] {
            let of = |live_quote| estimate(&MediaEstimateArgs { model: Some(model.into()), duration_s: Some(2.0), live_quote, ..args(MediaProvider::Runway, operation) }).unwrap();
            let bare = of(None);
            assert_eq!((bare.credits_est, bare.requires_confirmation), (Some(credits), true), "{operation} {model}");
            assert_eq!(bare.confirmation_reasons, ["unlisted_rate"], "{operation} {model}");
            assert_eq!(bare.warnings, ["Unlisted model · default rate"], "{operation} {model}");
            let quoted = of(Some(LiveQuote { credits: Some(30.0), usd_min: None, usd_max: None }));
            assert_eq!((quoted.credits_est, quoted.usd_min, quoted.usd_max, quoted.requires_confirmation), (Some(30.0), Some(0.3), Some(0.3), false), "{operation} {model}");
            assert_eq!(quoted.warnings, ["Unlisted model · provider quote"], "{operation} {model}");
        }
    }

    /// An unlisted model's warning names what its gate holds: the quote, or
    /// the default rate where that is higher, in credits or in dollars.
    #[test]
    fn media_render_runway_unlisted_model_says_whether_its_quote_or_the_default_rate_holds() {
        let of = |duration_s: f64, live_quote: LiveQuote| estimate(&MediaEstimateArgs { model: Some("seedance-2.0".into()), duration_s: Some(duration_s), live_quote: Some(live_quote), ..args(MediaProvider::Runway, "generate_video") }).unwrap();
        let credits = |credits: f64| LiveQuote { credits: Some(credits), ..Default::default() };
        let usd = |usd: f64| LiveQuote { usd_max: Some(usd), ..Default::default() };
        // 7 s at the default rate: 35 credits, $0.35.
        for (quote, says) in [
            (credits(35.0), "provider quote"),
            (credits(40.0), "provider quote"),
            (credits(34.0), "default-rate floor"),
            (credits(0.0), "default-rate floor"),
            (usd(0.35), "provider quote"),
            (usd(0.4), "provider quote"),
            (usd(0.34), "default-rate floor"),
            (LiveQuote { usd_min: Some(0.4), ..Default::default() }, "provider quote"),
            (LiveQuote { credits: Some(40.0), usd_min: None, usd_max: Some(0.1) }, "default-rate floor"),
            (LiveQuote { credits: Some(10.0), usd_min: None, usd_max: Some(0.4) }, "default-rate floor"),
        ] {
            let said = of(7.0, quote.clone());
            assert_eq!(said.warnings, [format!("Unlisted model · {says}")], "{quote:?}");
            assert!(!said.requires_confirmation, "{quote:?}: {said:?}");
        }
        // 20 s: 100 credits, $1. The floor is why a lower quote still waits.
        for quote in [credits(1.0), usd(0.01)] {
            let low = of(20.0, quote.clone());
            assert_eq!((low.warnings.as_slice(), low.confirmation_reasons.as_slice()), (["Unlisted model · default-rate floor".to_owned()].as_slice(), ["cost".to_owned(), "credits".to_owned()].as_slice()), "{quote:?}");
        }
        // A listed model says neither, quoted or not.
        for live_quote in [None, Some(credits(1.0)), Some(credits(90.0))] {
            let listed = estimate(&MediaEstimateArgs { model: Some("gen4_turbo".into()), live_quote, ..args(MediaProvider::Runway, "generate_video") }).unwrap();
            assert!(listed.warnings.is_empty(), "{listed:?}");
        }
    }

    /// A designed voice has no dry run, so a quote never stands in for its
    /// text, nor lowers what its text costs. Other speech goes by a quote alone.
    #[test]
    fn media_render_a_designed_voice_is_priced_by_its_text_whatever_is_quoted() {
        let of = |operation: &str, character_count: Option<u32>, credits: Option<f64>| estimate(&MediaEstimateArgs { character_count, live_quote: credits.map(|credits| LiveQuote { credits: Some(credits), ..Default::default() }), ..args(MediaProvider::Elevenlabs, operation) });
        for operation in ["creative_design_voice", "Creative design voice", "creative-design-voice"] {
            for credits in [None, Some(1.0), Some(5_000.0)] {
                let why = of(operation, None, credits).unwrap_err();
                assert!(why.contains("`character_count`") && why.contains("no dry run"), "{operation} {credits:?}: {why}");
            }
            let low = of(operation, Some(6_000), Some(1.0)).unwrap();
            assert_eq!((low.credits_est, low.billing_unit.as_str(), low.quote_source.as_str()), (Some(1.0), "chars", "provider_live"), "{operation}");
            assert_eq!(low.confirmation_reasons, ["cost", "credits", "characters"], "{operation}");
            assert!(!of(operation, Some(40), None).unwrap().requires_confirmation, "{operation}");
        }
        for operation in ["text_to_speech", "creative_generate_speech", "run_app"] {
            assert!(!of(operation, None, Some(1.0)).unwrap().requires_confirmation, "{operation}");
        }
    }

    #[test]
    fn media_render_live_quote_wins_and_bad_numbers_are_refused() {
        let live = estimate(&MediaEstimateArgs { live_quote: Some(LiveQuote { credits: Some(10.0), usd_min: Some(0.1), usd_max: Some(0.12) }), ..args(MediaProvider::Runway, "image_to_video") }).unwrap();
        assert_eq!((live.quote_source.as_str(), live.credits_est, live.usd_max), ("provider_live", Some(10.0), Some(0.12)));
        assert!(estimate(&MediaEstimateArgs { duration_s: Some(f64::NAN), ..args(MediaProvider::Runway, "image_to_video") }).is_err());
        assert!(estimate(&MediaEstimateArgs { batch_count: Some(0), ..args(MediaProvider::Runway, "image_to_video") }).is_err());
        assert!(estimate(&MediaEstimateArgs { batch_count: Some(MEDIA_BATCH_MOST + 1), ..args(MediaProvider::Runway, "image_to_video") }).is_err());
        assert!(estimate(&args(MediaProvider::Runway, " ")).is_err());
        // A quote's own numbers, whatever would have been made of them.
        for (provider, operation) in [(MediaProvider::Runway, "create_ad"), (MediaProvider::Runway, "image_to_video"), (MediaProvider::Elevenlabs, "creative_execute_sandbox"), (MediaProvider::Elevenlabs, "creative_run_app"), (MediaProvider::Blender, "render")] {
            for bad in [f64::NAN, f64::INFINITY, -1.0] {
                for (field, quote) in [("credits", LiveQuote { credits: Some(bad), ..Default::default() }), ("usd_min", LiveQuote { usd_min: Some(bad), ..Default::default() }), ("usd_max", LiveQuote { usd_max: Some(bad), ..Default::default() })] {
                    let why = estimate(&MediaEstimateArgs { live_quote: Some(quote), ..args(provider, operation) }).unwrap_err();
                    assert!(why.contains(&format!("`live_quote.{field}`")), "{operation}: {why}");
                }
            }
        }
    }

    #[test]
    fn media_render_terminal_states_never_regress() {
        use MediaRenderState::*;
        for terminal in [Succeeded, Failed, Canceled, TimedOut] {
            for to in [AwaitingApproval, Queued, Running, Succeeded, Failed, Canceled, TimedOut] {
                assert_eq!(terminal.may_become(to), terminal == to, "{terminal:?} -> {to:?}");
            }
        }
        assert!(!AwaitingApproval.may_become(Running), "approval goes through media_render.approve");
        assert!(!AwaitingApproval.may_become(Succeeded));
        assert!(AwaitingApproval.may_become(Canceled));
        assert!(Queued.may_become(Running) && Running.may_become(Succeeded) && Running.may_become(TimedOut));
        assert!(!Running.may_become(Queued) && !Running.may_become(AwaitingApproval));
    }

    #[test]
    fn media_render_progress_is_held_in_range() {
        let p = MediaRenderProgress { stage: "Rendering".into(), frame_current: Some(30), frame_total: Some(24), ..Default::default() }.checked().unwrap();
        assert_eq!((p.stage.as_str(), p.frame_current, p.percent), ("rendering", Some(24), Some(100)));
        let p = MediaRenderProgress { stage: "rendering".into(), frame_current: Some(16), frame_total: Some(24), ..Default::default() }.checked().unwrap();
        assert_eq!(p.percent, Some(66));
        assert!(MediaRenderProgress { stage: "thinking".into(), ..Default::default() }.checked().is_err());
    }

    #[test]
    fn media_render_job_wire_shape_and_role_default() {
        assert_eq!(MediaRenderJob::default_role(None), DeliverableRole::FinalDeliverable);
        let parent: DeliverableId = "del_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
        assert_eq!(MediaRenderJob::default_role(Some(&parent)), DeliverableRole::WorkingAsset);
        let job: MediaRenderJob = serde_json::from_value(serde_json::json!({
            "id": "rnd_01ARZ3NDEKTSV4RRFFQ69G5FA1", "provider": "blender", "operation": "render", "label": "Hero turntable",
            "state": "running", "output_role": "working_asset", "created_at": 1, "updated_at": 2,
            "progress": { "stage": "rendering", "percent": 64, "frame_current": 16, "frame_total": 24, "elapsed_ms": 72000, "eta_s": 40 }
        }))
        .unwrap();
        assert_eq!(job.state, MediaRenderState::Running);
        let said = serde_json::to_value(&job).unwrap();
        assert_eq!(said["output_role"], "working_asset");
        assert_eq!(said["state"], "running");
        assert!(is_render_id(&job.id) && !is_render_id("del_01ARZ3NDEKTSV4RRFFQ69G5FA1") && !is_render_id("rnd_../x"));
    }

    #[test]
    fn media_render_live_quote_never_lowers_the_gate() {
        // A 10 s Veo 3 clip is 400 credits ($4) in the catalog; a quote of
        // 10 credits ($0.10) is shown, but the render still waits for a yes.
        let low = estimate(&MediaEstimateArgs { model: Some("veo3".into()), duration_s: Some(10.0), live_quote: Some(LiveQuote { credits: Some(10.0), usd_min: Some(0.1), usd_max: Some(0.1) }), ..args(MediaProvider::Runway, "image_to_video") }).unwrap();
        assert_eq!((low.credits_est, low.usd_max, low.quote_source.as_str()), (Some(10.0), Some(0.1), "provider_live"));
        assert!(low.requires_confirmation, "{low:?}");
        assert!(low.confirmation_reasons.contains(&"credits".to_owned()) && low.confirmation_reasons.contains(&"cost".to_owned()), "{low:?}");
        // Nor does one of credits alone, for Runway or for speech.
        let alone = LiveQuote { credits: Some(1.0), usd_min: None, usd_max: None };
        let video = estimate(&MediaEstimateArgs { duration_s: Some(20.0), live_quote: Some(alone.clone()), ..args(MediaProvider::Runway, "generate_video") }).unwrap();
        assert_eq!((video.usd_max, video.confirmation_reasons.as_slice()), (Some(0.01), ["cost".to_owned(), "credits".to_owned()].as_slice()));
        for operation in ["text_to_speech", "run_app"] {
            let speech = estimate(&MediaEstimateArgs { character_count: Some(6_000), live_quote: Some(alone.clone()), ..args(MediaProvider::Elevenlabs, operation) }).unwrap();
            assert_eq!((speech.credits_est, speech.billing_unit.as_str()), (Some(1.0), "chars"), "{operation}");
            assert_eq!(speech.confirmation_reasons, ["cost", "credits", "characters"], "{operation}");
        }
        // A higher quote than the catalog's raises it.
        let high = estimate(&MediaEstimateArgs { model: Some("gen4_turbo".into()), duration_s: Some(2.0), live_quote: Some(LiveQuote { credits: Some(90.0), usd_min: None, usd_max: Some(0.9) }), ..args(MediaProvider::Runway, "image_to_video") }).unwrap();
        assert!(high.requires_confirmation);
    }

    #[test]
    fn media_render_arguments_are_bounded_and_strict() {
        for (duration, per_output) in [(Some(MEDIA_DURATION_MOST_S + 1.0), None), (None, Some(MEDIA_SECONDS_PER_OUTPUT_MOST + 1.0)), (Some(f64::INFINITY), None)] {
            let refused = estimate(&MediaEstimateArgs { duration_s: duration, seconds_per_output: per_output, ..args(MediaProvider::Replicate, "predict") });
            assert!(refused.is_err(), "{duration:?} {per_output:?}");
        }
        assert!(estimate(&MediaEstimateArgs { frame_count: Some(MEDIA_COUNT_MOST + 1), ..args(MediaProvider::Blender, "render") }).is_err());
        let typo = serde_json::from_value::<MediaEstimateArgs>(serde_json::json!({ "provider": "runway", "operation": "image_to_video", "aproved": true }));
        assert!(typo.is_err(), "an unknown field is refused, never dropped");
        let job: MediaRenderJob = serde_json::from_value(serde_json::json!({
            "id": "rnd_01ARZ3NDEKTSV4RRFFQ69G5FA1", "provider": "runway", "operation": "image_to_video", "label": "Teaser",
            "state": "queued", "created_at": 1, "updated_at": 2, "approved_by": "agent", "approved_at": 2
        }))
        .unwrap();
        assert_eq!(job.approved_by, Some(ApprovedBy::Agent));
    }

    #[test]
    fn media_render_short_numbers() {
        assert_eq!(short_duration(40.0), "40s");
        assert_eq!(short_duration(72.0), "1m 12s");
        assert_eq!(short_duration(120.0), "2m");
        assert_eq!(usd_range(Some(0.8), Some(1.2)).as_deref(), Some("$0.80–$1.20"));
        assert_eq!(usd_range(Some(0.001), Some(0.001)).as_deref(), Some("<$0.01"));
    }
}
