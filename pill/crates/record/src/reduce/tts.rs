//! Read aloud's settings: the one `tts` row.
//!
//! The record checks what it can see: a local model is one of the verified
//! catalog's and a voice one of its own, a provider's address is HTTPS (or
//! this machine), a key's name is one kept for read aloud. What it cannot
//! see (whether a model is on the hub's disk, whether a secret is kept
//! under a key's name) the hub checks before the command comes.
//!
//! The device's own voice, its pace and listening after stay the
//! workspace's (`workspace.set_read_aloud`), as before.

use pill_proto::tts::*;
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, invalid, Ctx, R};

/// The row as it is, or a new one.
fn row(ctx: &Ctx) -> R<Tts> {
    Ok(ctx.get::<Tts>(TTS_KEY)?.unwrap_or_default())
}

/// A model or voice id as a provider takes it: one word.
fn word_ok(value: &str, what: &str) -> R<String> {
    let value = value.trim();
    if value.chars().count() > 200 || value.contains(char::is_whitespace) || value.contains(char::is_control) {
        return invalid(format!("{what} is one word of at most 200 characters, as the provider names it"));
    }
    Ok(value.to_owned())
}

pub(crate) fn set_config(ctx: &mut Ctx, a: &SetTtsConfig) -> R<Output> {
    let mut row = row(ctx)?;
    let mut t = row.config.clone();
    let (was_provider, was_url) = (t.provider.clone(), t.base_url.clone());
    if let Some(mode) = a.mode {
        t.mode = mode;
    }
    if let Some(local) = &a.local_model {
        let local = local.trim();
        if !local.is_empty() && !in_tts_catalog(local) {
            return invalid(format!("`{local}` is not a verified local speech model; tts_status lists them"));
        }
        // Another model: the voice chosen for the one before is not its.
        if local != t.local_model && a.local_voice.is_none() {
            t.local_voice.clear();
        }
        t.local_model = local.to_owned();
    }
    if let Some(voice) = &a.local_voice {
        t.local_voice = voice.trim().to_owned();
    }
    // Only a change to the local model or its voice checks the voice: a
    // voice kept from before, since dropped or renamed in the catalog,
    // never stops an unrelated change (to the cloud provider, say).
    if (a.local_model.is_some() || a.local_voice.is_some()) && !t.local_voice.is_empty() {
        let known = tts_model(&t.local_model).is_some_and(|model| model.voice(&t.local_voice).is_some());
        if !known {
            return invalid(format!("`{}` is not a voice of the local model; tts_status lists each model's voices", t.local_voice));
        }
    }
    if let Some(provider) = &a.provider {
        let provider = provider.trim().to_ascii_lowercase();
        let preset = match provider.as_str() {
            "" => None,
            id => Some(tts_preset(id).ok_or_else(|| ctx::Stop::from(Rejected::invalid("a provider is `openai`, `elevenlabs` or `custom`")))?),
        };
        // A preset chosen anew brings its address and format, unless given.
        if provider != t.provider {
            if let Some(preset) = &preset {
                if a.base_url.is_none() && !preset.base_url.is_empty() {
                    t.base_url = preset.base_url.to_owned();
                }
                if a.wire_format.is_none() {
                    t.wire_format = preset.wire_format;
                }
            }
        }
        t.provider = provider;
    }
    if let Some(url) = &a.base_url {
        let url = url.trim().trim_end_matches('/');
        if !url.is_empty() && !base_url_ok(url) {
            return invalid("a provider's address is https://, or http:// to this machine");
        }
        t.base_url = url.to_owned();
    }
    if let Some(format) = a.wire_format {
        t.wire_format = format;
    }
    if let Some(model) = &a.api_model {
        t.api_model = word_ok(model, "a model id")?;
    }
    if let Some(voice) = &a.api_voice {
        let voice = word_ok(voice, "a voice id")?;
        if !voice.is_empty() && !api_voice_ok(&voice) {
            return invalid("a voice id goes into the provider's address: no `/`, `?`, `#`, `%`, `\\` or `..`");
        }
        t.api_voice = voice;
    }
    match &a.key_ref {
        Some(key_ref) => {
            let key_ref = key_ref.trim();
            if !key_ref.is_empty() && !key_ref_ok(key_ref) {
                return invalid(format!("`key_ref` names a read-aloud key: `{KEY_REF_PREFIX}` and a name, one word"));
            }
            t.key_ref = key_ref.to_owned();
        }
        // Another provider, or another address, is never sent the key kept
        // for the one before: a key goes with where it was given for.
        None if t.provider != was_provider || t.base_url != was_url => t.key_ref.clear(),
        None => {}
    }
    match t.mode {
        TtsMode::Device => {}
        TtsMode::Local if t.local_model.is_empty() => return invalid("reading aloud on the hub names one of the verified models (`local_model`)"),
        TtsMode::Local => {}
        TtsMode::Api => {
            if t.provider.is_empty() {
                t.provider = "custom".into();
            }
            if t.base_url.is_empty() {
                return invalid("a cloud provider needs its address (`base_url`)");
            }
            if t.api_model.is_empty() {
                return invalid("a cloud provider needs a model id (`api_model`), any it takes");
            }
            if t.wire_format == TtsWireFormat::Elevenlabs && t.api_voice.is_empty() {
                return invalid("ElevenLabs needs a voice id (`api_voice`)");
            }
        }
    }
    if t == row.config {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    row.config = t;
    ctx.put(&mut row)?;
    let t = &row.config;
    ctx.emit(
        EventKind::TtsConfigSet,
        ctx::row_ref(&row),
        json!({ "mode": t.mode, "local_model": t.local_model, "local_voice": t.local_voice, "provider": t.provider, "base_url": t.base_url, "wire_format": t.wire_format, "api_model": t.api_model, "api_voice": t.api_voice, "key_ref": t.key_ref }),
    );
    Ok(Output::Done)
}

pub(crate) fn local_model_download(ctx: &mut Ctx, a: &TtsLocalModelArgs) -> R<Output> {
    let id = a.model_id.trim();
    if !in_tts_catalog(id) {
        return invalid(format!("`{id}` is not a verified local speech model; tts_status lists them"));
    }
    // `activate`: the hub uses the model once it and its runner are
    // installed, as the member who asked.
    let detail = if a.activate { json!({ "model_id": id, "activate": true }) } else { json!({ "model_id": id }) };
    ctx.emit(EventKind::TtsModelRequested, RowRef::new(RowKind::Tts, TTS_KEY), detail);
    Ok(Output::Done)
}

pub(crate) fn local_model_remove(ctx: &mut Ctx, a: &TtsLocalModelArgs) -> R<Output> {
    let id = a.model_id.trim();
    if !in_tts_catalog(id) {
        return invalid(format!("`{id}` is not a verified local speech model"));
    }
    // Only the runner's install stopped: the model stays, in use or not.
    if a.runner_only {
        ctx.emit(EventKind::TtsModelRemoved, RowRef::new(RowKind::Tts, TTS_KEY), json!({ "model_id": id, "runner_only": true }));
        return Ok(Output::Done);
    }
    let row = row(ctx)?;
    if row.config.mode == TtsMode::Local && row.config.local_model == id {
        return invalid("it is the model in use: choose another model, or read aloud on the device, first");
    }
    ctx.emit(EventKind::TtsModelRemoved, RowRef::new(RowKind::Tts, TTS_KEY), json!({ "model_id": id }));
    Ok(Output::Done)
}
