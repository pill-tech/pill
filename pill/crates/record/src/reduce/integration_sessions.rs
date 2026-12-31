//! Metered integration sessions (NI-P4): what the hub saw start, what was
//! done with them, and their stop, step by step. The record keeps each
//! session so one still running outlives a restart and every screen sees
//! it; the hub's reaper decides when one is stopped, and stops it at its
//! provider. Never a secret: a label, the provider's own id, a plain
//! `https://` address and a scrubbed error are all a row holds.
//!
//! - `hub.integration_session_upsert`: a new session, `active`; one kept
//!   already and still active takes its label, address and activity again.
//!   A metered session's end is held to an hour from its start
//!   (`INTEGRATION_SESSION_HARD_TTL_MS`); a vault's is its own time, at
//!   most a day. A cloud sandbox has one screen at a time: a second session
//!   of one still running, or owing a stop, is refused.
//! - `hub.integration_session_heartbeat`: something was done with it: its
//!   idle time starts again, and its screenshots are counted.
//! - `integration.session_stop`: the member's Stop: `stopping` at once (a
//!   vault's connection locked in the same step), for the hub to stop it
//!   at its provider.
//! - `hub.integration_session_stop`: the hub's steps of a stop: `stopping`,
//!   then `stopped`, `reaped` or `teardown_failed` (a failed one may be
//!   stopped again).
//! - `hub.integration_vault_lock`: a vault's connection locked, and the
//!   session that kept it open stopped.

use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, Ctx, R};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

/// A plain `https://` address given for a session: none for another.
fn kept_url(given: Option<&str>) -> Option<String> {
    given.and_then(https_url)
}

fn millis(ms: u64) -> Millis {
    Millis::try_from(ms).unwrap_or(Millis::MAX)
}

/// Takes `given` where it is, and says whether that changed what was kept.
fn keep_given<T: PartialEq>(kept: &mut Option<T>, given: Option<T>) -> bool {
    let changed = given.is_some() && given != *kept;
    if changed {
        *kept = given;
    }
    changed
}

/// Refuses a second live session of one cloud sandbox's screen: who drives it
/// is one row's word, and each input is weighed by that row alone.
fn one_screen(ctx: &Ctx, of: &IntegrationSessionId, on: Option<&SandboxProviderId>, sandbox: &str) -> R<()> {
    let Some(on) = on else { return Ok(()) };
    let live = ctx.list::<IntegrationSessionRow>("state IN ('active', 'stopping', 'teardown_failed')", &[])?;
    match live.iter().find(|row| row.id != *of && row.sandbox_provider.as_ref() == Some(on) && row.provider_session_id == sandbox) {
        Some(row) => conflict(format!("`{sandbox}` has a screen already (`{}`)", row.id)),
        None => Ok(()),
    }
}

pub(crate) fn upsert(ctx: &mut Ctx, a: &IntegrationSessionUpsert) -> R<Output> {
    if pill_proto::integration_id_check(&a.integration_id).is_err() {
        return invalid(format!("`{}` is no integration's id", a.integration_id));
    }
    let label = session_label(&a.label);
    let provider = provider_session_id(&a.provider_session_id);
    let live_url = kept_url(a.live_url.as_deref());
    if let Some(mut row) = ctx.get::<IntegrationSessionRow>(a.session_id.as_str())? {
        if row.state != IntegrationSessionState::Active {
            return skipped("that session is no longer running");
        }
        if row.kind != a.kind || row.integration_id != a.integration_id {
            return invalid("a session keeps its kind and integration");
        }
        let on = a.sandbox_provider.as_ref().or(row.sandbox_provider.as_ref());
        let sandbox = if provider.is_empty() { &row.provider_session_id } else { &provider };
        if on != row.sandbox_provider.as_ref() || *sandbox != row.provider_session_id {
            one_screen(ctx, &row.id, on, sandbox)?;
        }
        let mut changed = false;
        if !label.is_empty() && label != row.label {
            row.label = label;
            changed = true;
        }
        if !provider.is_empty() && provider != row.provider_session_id {
            row.provider_session_id = provider;
            changed = true;
        }
        if live_url.is_some() && live_url != row.live_url {
            row.live_url = live_url;
            changed = true;
        }
        if ctx.now > row.last_activity_at {
            row.last_activity_at = ctx.now;
            changed = true;
        }
        // A vault opened again keeps one session, open until its new time.
        if row.kind == IntegrationSessionKind::VaultUnlock {
            if let Some(until) = a.expires_at.filter(|until| *until > ctx.now) {
                let until = until.min(ctx.now.saturating_add(millis(INTEGRATION_VAULT_UNLOCK_MOST_MS)));
                if row.expires_at != Some(until) {
                    row.expires_at = Some(until);
                    changed = true;
                }
            }
        }
        changed |= keep_given(&mut row.sandbox_os, a.sandbox_os);
        changed |= keep_given(&mut row.live_stream_mode, a.live_stream_mode);
        changed |= keep_given(&mut row.width, a.width);
        changed |= keep_given(&mut row.height, a.height);
        changed |= keep_given(&mut row.controller, a.controller);
        // Handed back, the agent goes on, whether or not that is said too.
        let handed_back = (a.controller == Some(ScreenController::Agent) && row.agent_paused == Some(true)).then_some(false);
        changed |= keep_given(&mut row.agent_paused, a.agent_paused.or(handed_back));
        changed |= keep_given(&mut row.sandbox_provider, a.sandbox_provider.clone());
        changed |= keep_given(&mut row.sandbox_made, a.sandbox_made);
        if !changed {
            return skipped("it was kept so already");
        }
        ctx.put(&mut row)?;
        // The workspace's revision, which every screen is sent changes by,
        // moves with an event alone.
        ctx.emit(
            EventKind::IntegrationSessionUpdated,
            ctx::row_ref(&row),
            json!({
                "session": row.id,
                "kind": row.kind,
                "live_stream_mode": row.live_stream_mode,
                "controller": row.controller,
                "agent_paused": row.agent_paused,
            }),
        );
        return Ok(Output::Done);
    }
    let idle_ttl_ms = a.idle_ttl_ms.unwrap_or(INTEGRATION_SESSION_IDLE_TTL_MS).clamp(INTEGRATION_SESSION_IDLE_TTL_LEAST_MS, INTEGRATION_SESSION_HARD_TTL_MS);
    let expires_at = if a.kind.metered() {
        let ceiling = ctx.now.saturating_add(millis(INTEGRATION_SESSION_HARD_TTL_MS));
        Some(a.expires_at.map_or(ceiling, |given| given.min(ceiling)))
    } else {
        let Some(until) = a.expires_at else {
            return invalid("a vault is opened until a time (`expires_at`)");
        };
        if until <= ctx.now {
            return invalid("a vault's time is already past");
        }
        Some(until.min(ctx.now.saturating_add(millis(INTEGRATION_VAULT_UNLOCK_MOST_MS))))
    };
    one_screen(ctx, &a.session_id, a.sandbox_provider.as_ref(), &provider)?;
    let id = ctx.new_id(RowKind::IntegrationSession, &Some(a.session_id.clone()))?;
    let label = if label.is_empty() { default_label(a.kind).to_owned() } else { label };
    let mut row = IntegrationSessionRow {
        id,
        kind: a.kind,
        integration_id: a.integration_id.clone(),
        profile_id: a.profile_id.clone(),
        thread_id: a.thread_id.clone(),
        project_id: a.project_id.clone(),
        node_id: a.node_id.clone(),
        provider_session_id: provider,
        label,
        live_url,
        state: IntegrationSessionState::Active,
        stop_reason: None,
        error: None,
        started_at: ctx.now,
        last_activity_at: ctx.now,
        idle_ttl_ms,
        expires_at,
        stopped_at: None,
        frame_count: 0,
        sandbox_os: a.sandbox_os,
        live_stream_mode: a.live_stream_mode,
        width: a.width,
        height: a.height,
        controller: a.controller,
        agent_paused: a.agent_paused,
        sandbox_provider: a.sandbox_provider.clone(),
        sandbox_made: a.sandbox_made,
        created_rev: Revision::ZERO,
        rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationSessionStarted,
        ctx::row_ref(&row),
        json!({
            "session": row.id,
            "kind": row.kind,
            "integration_id": row.integration_id,
            "thread": row.thread_id,
            "provider_session_id": row.provider_session_id,
            "expires_at": row.expires_at,
        }),
    );
    Ok(super::created(&row))
}

/// What a session is called when the hub gave it no label.
fn default_label(kind: IntegrationSessionKind) -> &'static str {
    match kind {
        IntegrationSessionKind::RunCloudIos => "iOS Simulator",
        IntegrationSessionKind::RunCloudAndroid => "Android Emulator",
        IntegrationSessionKind::BrowserUseCloud => "Cloud Browser",
        IntegrationSessionKind::VaultUnlock => "Vault",
        IntegrationSessionKind::SandboxDesktop => "Cloud Desktop",
        IntegrationSessionKind::SandboxAndroid => "Android Phone",
    }
}

pub(crate) fn heartbeat(ctx: &mut Ctx, a: &IntegrationSessionHeartbeat) -> R<Output> {
    let mut row: IntegrationSessionRow = ctx.need(a.session_id.as_str())?;
    if row.state != IntegrationSessionState::Active {
        return skipped("that session is no longer running");
    }
    let live_url = kept_url(a.live_url.as_deref());
    let mut changed = false;
    if ctx.now > row.last_activity_at {
        row.last_activity_at = ctx.now;
        changed = true;
    }
    if a.frames > 0 {
        row.frame_count = row.frame_count.saturating_add(a.frames);
        changed = true;
    }
    if live_url.is_some() && live_url != row.live_url {
        row.live_url = live_url;
        changed = true;
    }
    if !changed {
        return skipped("nothing new was done with it");
    }
    ctx.put(&mut row)?;
    ctx.emit(EventKind::IntegrationSessionUpdated, ctx::row_ref(&row), json!({ "session": row.id, "frame_count": row.frame_count }));
    Ok(Output::Done)
}

/// The member's Stop: `stopping` now; a vault's connection is locked in
/// the same step, so nothing reads it open after this.
pub(crate) fn member_stop(ctx: &mut Ctx, a: &IntegrationSessionStop) -> R<Output> {
    let by = ctx.member("integration.session_stop")?;
    let mut row: IntegrationSessionRow = ctx.need(a.session_id.as_str())?;
    match row.state {
        IntegrationSessionState::Active | IntegrationSessionState::TeardownFailed => {}
        IntegrationSessionState::Stopping => return skipped("it is being stopped already"),
        IntegrationSessionState::Stopped | IntegrationSessionState::Reaped => return skipped("it was stopped already"),
    }
    // Stopped again after a stop that failed: what it said stays until
    // this one ends, so the hub knows the member is ending one it could not
    // stop.
    if row.state != IntegrationSessionState::TeardownFailed {
        row.error = None;
    }
    row.state = IntegrationSessionState::Stopping;
    row.stop_reason = Some(IntegrationSessionStopReason::Manual);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::IntegrationSessionStopAsked, ctx::row_ref(&row), json!({ "session": row.id, "kind": row.kind, "thread": row.thread_id, "by": by }));
    if row.kind == IntegrationSessionKind::VaultUnlock {
        lock_connection(ctx, &row.integration_id, Some(&row.id), IntegrationSessionStopReason::Manual)?;
    }
    Ok(Output::Done)
}

pub(crate) fn hub_stop(ctx: &mut Ctx, a: &IntegrationSessionEnd) -> R<Output> {
    let mut row: IntegrationSessionRow = ctx.need(a.session_id.as_str())?;
    if row.state.ended() {
        return skipped("it was stopped already");
    }
    match a.state {
        IntegrationSessionState::Active => return invalid("a stop never makes a session active again"),
        IntegrationSessionState::Stopping => {
            if row.state == IntegrationSessionState::Stopping {
                return skipped("it is being stopped already");
            }
            row.state = IntegrationSessionState::Stopping;
            row.stop_reason = a.reason.or(row.stop_reason);
            row.error = None;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::IntegrationSessionStopping, ctx::row_ref(&row), json!({ "session": row.id, "reason": row.stop_reason }));
        }
        IntegrationSessionState::Stopped | IntegrationSessionState::Reaped => {
            row.state = a.state;
            row.stop_reason = a.reason.or(row.stop_reason);
            // Ended by the member though its provider never took the stop:
            // what it last said is kept, scrubbed.
            row.error = a.error.as_deref().map(session_error).filter(|e| !e.is_empty());
            row.stopped_at = Some(ctx.now);
            // A live view of what ended is no one's to open.
            row.live_url = None;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::IntegrationSessionEnded, ctx::row_ref(&row), json!({ "session": row.id, "state": row.state, "reason": row.stop_reason }));
        }
        IntegrationSessionState::TeardownFailed => {
            let error = a.error.as_deref().map(session_error).filter(|e| !e.is_empty()).unwrap_or_else(|| "its provider did not take the stop".to_owned());
            if row.state == IntegrationSessionState::TeardownFailed && row.error.as_deref() == Some(error.as_str()) {
                return skipped("it was found so already");
            }
            row.state = IntegrationSessionState::TeardownFailed;
            row.stop_reason = a.reason.or(row.stop_reason);
            row.error = Some(error);
            ctx.put(&mut row)?;
            ctx.emit(EventKind::IntegrationSessionEnded, ctx::row_ref(&row), json!({ "session": row.id, "state": row.state, "reason": row.stop_reason, "error": row.error }));
        }
    }
    Ok(Output::Done)
}

pub(crate) fn vault_lock(ctx: &mut Ctx, a: &IntegrationVaultLock) -> R<Output> {
    let reason = a.reason.unwrap_or(IntegrationSessionStopReason::Manual);
    let mut changed = lock_connection(ctx, &a.integration_id, a.session_id.as_ref(), reason)?;
    if let Some(id) = &a.session_id {
        let mut row: IntegrationSessionRow = ctx.need(id.as_str())?;
        if row.kind != IntegrationSessionKind::VaultUnlock || row.integration_id != a.integration_id {
            return invalid("that session is not this vault's");
        }
        if !row.state.ended() {
            let reason = row.stop_reason.unwrap_or(reason);
            row.state = if reason.reaps() { IntegrationSessionState::Reaped } else { IntegrationSessionState::Stopped };
            row.stop_reason = Some(reason);
            row.error = None;
            row.stopped_at = Some(ctx.now);
            row.live_url = None;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::IntegrationSessionEnded, ctx::row_ref(&row), json!({ "session": row.id, "state": row.state, "reason": row.stop_reason }));
            changed = true;
        }
    }
    if !changed {
        return skipped("the vault is locked already");
    }
    Ok(Output::Done)
}

/// Locks a vault's connection (one with a vault alone): whether it was
/// open.
fn lock_connection(ctx: &mut Ctx, integration_id: &str, session: Option<&IntegrationSessionId>, reason: IntegrationSessionStopReason) -> R<bool> {
    let connection = ctx.list::<IntegrationConnectionRow>("integration_id = ?1", &[rusqlite::types::Value::Text(integration_id.to_owned())])?.into_iter().next();
    let Some(mut connection) = connection else { return Ok(false) };
    if connection.vault_state.is_none() || connection.vault_state == Some(VaultState::Locked) {
        return Ok(false);
    }
    connection.vault_state = Some(VaultState::Locked);
    ctx.put(&mut connection)?;
    ctx.emit(EventKind::IntegrationVaultLocked, ctx::row_ref(&connection), json!({ "integration_id": integration_id, "session": session, "reason": reason }));
    Ok(true)
}
