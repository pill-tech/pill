//! How a harness is given a model and signed in for a run: shared by a
//! thread's turn (`runner`) and a system job asked of a harness
//! (`asker`), so the two can never drift apart.

use pill_proto::wire;

/// The model's name as a turn's harness is given it. Through the gateway
/// (an API provider), the record's own name, for every harness Antigravity
/// included: the gateway renames it for the account it picks, and the
/// turn's effort goes with it apart (`StartTurn::effort`; the node gives it
/// to the harness as its reasoning level, `node::run_reasoning`). On its own
/// account, straight to its provider, nothing renames it: the harness's own
/// name for it (the model's names for that harness), else what the sign-in
/// calls it, else the record's name. There Antigravity's `agy` takes the
/// effort in the model's name: the slug for it ([`antigravity_slug`]), and
/// the node gives no reasoning level beside a name that carries one.
pub(crate) fn model_named_for(
    model: Option<&str>,
    effort: Option<&str>,
    harness: &str,
    auth: &wire::TurnAuth,
    row: Option<&pill_proto::Model>,
    account: Option<&pill_proto::Account>,
) -> Option<String> {
    model_named(model, effort, false, harness, auth, row, account).unwrap_or_else(|_| model.map(str::to_owned))
}

/// [`model_named_for`] for an effort the member chose (`effort_set`): where
/// Antigravity on its own account takes the effort in the model's name and
/// the model offers no slug of it, why, never another effort's slug. An
/// effort left to the job's own is placed as [`model_named_for`] does.
pub(crate) fn model_named_checked(
    model: Option<&str>,
    effort: Option<&str>,
    effort_set: bool,
    harness: &str,
    auth: &wire::TurnAuth,
    row: Option<&pill_proto::Model>,
    account: Option<&pill_proto::Account>,
) -> Result<Option<String>, String> {
    model_named(model, effort, effort_set, harness, auth, row, account)
}

fn model_named(
    model: Option<&str>,
    effort: Option<&str>,
    strict: bool,
    harness: &str,
    auth: &wire::TurnAuth,
    row: Option<&pill_proto::Model>,
    account: Option<&pill_proto::Account>,
) -> Result<Option<String>, String> {
    let Some(model) = model else { return Ok(None) };
    if !matches!(auth, wire::TurnAuth::Account { .. }) {
        return Ok(Some(model.to_owned()));
    }
    let id = pill_proto::api::harness_id(harness);
    let row = row.filter(|row| row.name == model);
    let own = row
        .and_then(|row| row.names.harnesses.iter().find(|name| pill_proto::api::harness_id(&name.harness) == id))
        .map(|name| name.name.trim())
        .filter(|name| !name.is_empty());
    if let Some(own) = own {
        return Ok(Some(own.to_owned()));
    }
    let there = account.and_then(|account| account.models.get(model)).map(|name| name.trim()).filter(|name| !name.is_empty());
    let named = there.unwrap_or(model);
    if id == "antigravity" {
        let efforts = row.map(|row| row.efforts.as_slice()).unwrap_or_default();
        return match strict {
            true => antigravity_slug_checked(named, effort, efforts).map(Some),
            false => Ok(Some(antigravity_slug(named, effort, efforts))),
        };
    }
    Ok(Some(named.to_owned()))
}

/// [`antigravity_slug`] for an effort the member chose: the slug of that
/// effort exactly, or why there is none (never `-high` in its place). A
/// name that carries an effort already, or a model offering none, is kept
/// as it is, as there.
pub(crate) fn antigravity_slug_checked(name: &str, effort: Option<&str>, efforts: &[String]) -> Result<String, String> {
    let slug = antigravity_slug(name, effort, efforts);
    let Some(want) = effort.map(str::trim).filter(|e| !e.is_empty()) else { return Ok(slug) };
    let known = |e: &str| pill_proto::catalog::effort_rank(e).is_some();
    let base = name.trim().strip_suffix(')').and_then(|n| n.split_once('(')).filter(|(b, rest)| !b.trim().is_empty() && known(rest)).map(|(b, _)| b.trim()).unwrap_or(name.trim());
    let carries = base.rsplit_once('-').is_some_and(|(b, e)| !b.is_empty() && known(e));
    if carries || efforts.is_empty() || efforts.iter().any(|o| o.eq_ignore_ascii_case(want)) {
        return Ok(slug);
    }
    Err(format!("Antigravity has no {want} variant for {base} (offers: {})", efforts.join(", ")))
}

/// The model `agy` runs for `name` at `effort`, `agy` taking the effort in
/// the model's name: Cloud Code's own effort in brackets dropped
/// (`gemini-4-neon-high(high)` is `gemini-4-neon-high`); a name that ends in
/// an effort already kept as it is (a thread made on a slug before models
/// went by base name); else, for a model that offers `efforts`, the base name
/// with the effort after a dash: the turn's where offered, else `high`, else
/// `medium`, else the first. A model that offers none is left as it is.
pub(crate) fn antigravity_slug(name: &str, effort: Option<&str>, efforts: &[String]) -> String {
    let known = |e: &str| pill_proto::catalog::effort_rank(e).is_some();
    let mut name = name.trim();
    if let Some((base, rest)) = name.strip_suffix(')').and_then(|n| n.split_once('(')) {
        if !base.trim().is_empty() && known(rest) {
            name = base.trim();
        }
    }
    if name.rsplit_once('-').is_some_and(|(base, e)| !base.is_empty() && known(e)) || efforts.is_empty() {
        return name.to_owned();
    }
    let offered = |e: &str| efforts.iter().find(|o| o.eq_ignore_ascii_case(e));
    let chosen = effort.and_then(|e| offered(e.trim())).or_else(|| offered("high")).or_else(|| offered("medium")).unwrap_or(&efforts[0]);
    format!("{name}-{}", chosen.to_ascii_lowercase())
}

/// The models of the API provider a turn's harness runs on, by the names
/// the gateway takes: for a harness told its models where it starts
/// (`StartTurn::api_models`). Only those the harness may run, as the record
/// has it (`api::model_runs_in`): where harnesses have names for a model,
/// only those; else never another maker's model in a maker's harness, so a
/// shared router's Claude is never offered to Antigravity. A model the
/// record has no row of goes by its name, else the id the provider serves
/// it as. None on its own account, or where its provider is gone.
///
/// On the workspace's pill-router (through the gateway: every harness but
/// Antigravity, which runs on a leased account), the models it routes that
/// the member left on, that the harness may run and can send in its wire
/// ([`pill_proto::api::pill_router_serves`]), served in the same format as
/// the turn's model (`run_model`): a harness told several models registers
/// them all under the one wire it was started on, so one in another
/// format would be sent in the wrong one. None while it is not connected or
/// is switched off.
///
/// `key_of` gives the key a provider is asked with
/// ([`crate::codex_security::provider_key`]), read only for Codex Security.
#[allow(clippy::too_many_arguments)]
pub(crate) fn api_models_for(
    harness: &str,
    auth: &wire::TurnAuth,
    routing: &pill_proto::Routing,
    accounts: &[pill_proto::Account],
    models: &[pill_proto::Model],
    pill_router: Option<&pill_proto::PillRouter>,
    run_model: Option<&str>,
    key_of: impl Fn(&pill_proto::Account) -> Option<String>,
) -> Vec<String> {
    if !matches!(auth, wire::TurnAuth::Api) {
        return Vec::new();
    }
    let effective = pill_proto::api::harness_auth(harness, routing, accounts);
    if effective == pill_proto::api::EffectiveAuth::PillRouter {
        let Some(pr) = pill_router.filter(|pr| pr.enabled) else { return Vec::new() };
        // The format the harness sends the turn's model in (its own wire
        // where the model is served in several: Codex's Responses API for one
        // served in Anthropic's Messages API too).
        let format = run_model.and_then(|m| pill_proto::api::pill_router_model(pr, m)).and_then(|m| m.format_for(harness));
        // An AI lab's harness is told only what the harness itself lists
        // (by a model's id or one of its aliases), as the gateway's views
        // withhold the rest from it.
        let native = pill_proto::api::native_bound_applies(harness, &effective).then(|| pill_proto::api::harness_native_models(harness, models, accounts)).flatten();
        let listed = |m: &pill_proto::PillRouterModel| native.as_ref().is_none_or(|native| pill_proto::api::pill_router_native_allows(harness, native, m, models));
        // Codex Security: only what pill-router has said it serves it, and
        // nothing from a pill-router from before `/v1/capabilities`.
        if pill_proto::api::is_codex_security(harness) {
            // A model Codex Security turned off for itself on pill-router is
            // never told it; its own word never widens what pill-router
            // serves it (`harness.set_model`).
            return pr
                .models
                .values()
                .filter(|m| crate::codex_security::pill_router_serves(Some(pr), &m.id) && pill_proto::api::harness_model_override(routing, harness, pill_proto::api::SOURCE_PILL_ROUTER, &m.id) != Some(false) && format.is_none_or(|f| m.format_for(harness) == Some(f)) && listed(m))
                .map(|m| m.id.clone())
                .collect();
        }
        return pr
            .models
            .values()
            .filter(|m| pill_proto::api::pill_router_serves_for(Some(pr), &m.id, harness, routing) && m.speaks_with(harness) && format.is_none_or(|f| m.format_for(harness) == Some(f)) && listed(m))
            .map(|m| m.id.clone())
            .collect();
    }
    let Some(name) = effective.api().map(str::to_owned) else { return Vec::new() };
    let Some(provider) = accounts.iter().find(|account| account.name == name) else { return Vec::new() };
    let source = pill_proto::api::api_source_key(&name);
    // Codex Security is told none of an Antigravity, Google or Gemini
    // provider's models, and none that may be theirs by either name.
    let codex_security = pill_proto::api::is_codex_security(harness);
    if codex_security && crate::codex_security::account_blocked(provider) {
        return Vec::new();
    }
    // What asking the provider whether it is a pill-router found, read as
    // its turn's check reads it (`codex_security::turn_check`): one found to
    // be by any key, else what asking it with its own key found. So it is
    // held to what its turns are.
    let probe = codex_security.then(|| crate::codex_security::probe_cached_at(&provider.address, key_of(provider).as_deref())).flatten();
    provider
        .models
        .iter()
        .filter(|(model, id)| {
            let served = Some(id.trim()).filter(|id| !id.is_empty());
            !codex_security
                || !(pill_proto::api::blocked_for_codex_security(model)
                    || served.is_some_and(pill_proto::api::blocked_for_codex_security)
                    || crate::codex_security::pill_router_provider_refusal(provider, Some(model), served, pill_router, probe).is_some())
        })
        // Never one the harness turned off for itself on this provider,
        // which other harnesses on it may run (`harness.set_model`).
        .filter(|(model, id)| pill_proto::api::provider_model_runs_in(harness, model, id, models, accounts) && pill_proto::api::harness_model_enabled(harness, &source, model, routing, accounts, pill_router))
        .map(|(model, _)| model.clone())
        .collect()
}

/// Why Antigravity cannot run `model` for this turn (B129), checked before
/// the turn starts so it never reaches a harness that would drop it and
/// settle every prompt with nothing (`failed to construct executor: plan
/// model not specified`). Codex Security is held to the owner's anti-ban
/// rule here too ([`validate_codex_security_model`]). Any other harness, or
/// no model asked, is `Ok`.
///
/// - A blank model, or the literal `default` (any case): never one.
/// - Through the gateway ([`wire::TurnAuth::Api`]): on pill-router, one it
///   serves Antigravity (by id or alias); on an API provider that lists its
///   models, one of them it may run; on one that lists none, one Antigravity
///   may run ([`pill_proto::api::provider_model_runs_in`]).
/// - On an account ([`wire::TurnAuth::Account`]): on a pill-router lease,
///   one its grant broker leases ([`pill_proto::api::pill_router_grants`]),
///   left to the sign-in while pill-router is off or not connected; on its
///   own account, or nothing set up (an account the environment's broker
///   leases), one the record says runs in it
///   ([`pill_proto::api::model_runs_in_on`]) when it has the model's row,
///   else one the account names or a Gemini model.
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_antigravity_model(
    harness: &str,
    model: Option<&str>,
    auth: &wire::TurnAuth,
    routing: &pill_proto::Routing,
    accounts: &[pill_proto::Account],
    row: Option<&pill_proto::Model>,
    models: &[pill_proto::Model],
    pill_router: Option<&pill_proto::PillRouter>,
) -> Result<(), String> {
    use pill_proto::api::EffectiveAuth;
    if pill_proto::api::is_codex_security(harness) {
        return validate_codex_security_model(harness, model, routing, accounts, pill_router, None);
    }
    if pill_proto::api::harness_id(harness) != "antigravity" {
        return Ok(());
    }
    let Some(model) = model else { return Ok(()) };
    let name = model.trim();
    if name.is_empty() {
        return Err("Antigravity was asked for a blank model: pick one of its models".to_owned());
    }
    if name.eq_ignore_ascii_case("default") {
        return Err(format!("Antigravity has no model called \"{name}\": pick one of its models"));
    }
    let refused = |where_: &str| Err(format!("Antigravity can't run {name} {where_}: pick one of its models"));
    let row = row.filter(|row| row.name == name);
    let effective = pill_proto::api::harness_auth(harness, routing, accounts);
    // pill-router not connected or switched off: the sign-in refuses the
    // turn in pill-router's own words, and takes back what it leased
    // (`grants::for_turn`), as `asker` leaves it to.
    if effective == EffectiveAuth::PillRouter && pill_proto::api::pill_router_refusal(pill_router).is_some() {
        return Ok(());
    }
    match auth {
        wire::TurnAuth::Api => match &effective {
            EffectiveAuth::PillRouter => match pill_router_serves_named(pill_router, name, harness, routing) {
                true => Ok(()),
                false => refused("on pill-router (it doesn't serve it to Antigravity)"),
            },
            EffectiveAuth::Api { provider: Some(provider) } => {
                let Some(provider) = accounts.iter().find(|account| &account.name == provider) else { return Ok(()) };
                let source = pill_proto::api::api_source_key(&provider.name);
                let runs = |key: &str, id: &str| {
                    pill_proto::api::provider_model_runs_in(harness, key, id, models, accounts)
                        && pill_proto::api::harness_model_enabled(harness, &source, key, routing, accounts, pill_router)
                };
                let ok = if provider.models.is_empty() {
                    runs(name, name)
                } else {
                    provider.models.iter().any(|(key, id)| (key == name || id.trim() == name) && runs(key, if id.trim().is_empty() { key } else { id }))
                };
                match ok {
                    true => Ok(()),
                    false => refused(&format!("through {}", provider.name)),
                }
            }
            // No provider (gone, or none set up): the sign-in says why.
            _ => Ok(()),
        },
        wire::TurnAuth::Account { .. } => match &effective {
            // A pill-router that has synced no models yet narrows nothing
            // (`pill_router_refuses`): judged as its own account would be.
            EffectiveAuth::PillRouter if pill_router.is_some_and(|pr| !pr.models.is_empty()) => {
                match pill_proto::api::pill_router_grants(harness, name, routing, accounts, pill_router) {
                    true => Ok(()),
                    false => refused("on pill-router (its grant broker doesn't lease it)"),
                }
            }
            EffectiveAuth::PillRouter => match native_account_runs(harness, name, None, routing, accounts, row, pill_router) {
                true => Ok(()),
                false => refused("on pill-router (it isn't an Antigravity model)"),
            },
            EffectiveAuth::Account { account } => match native_account_runs(harness, name, account.as_deref(), routing, accounts, row, pill_router) {
                true => Ok(()),
                false => refused("on its own account (it isn't an Antigravity model)"),
            },
            // Nothing set up: a turn runs on an account the environment's
            // grant broker leases, where there is one, as on its own.
            EffectiveAuth::NotSetUp => match native_account_runs(harness, name, None, routing, accounts, row, pill_router) {
                true => Ok(()),
                false => refused("on a Google account (it isn't an Antigravity model)"),
            },
            EffectiveAuth::Api { .. } => Ok(()),
        },
    }
}

/// Why Codex Security cannot run `model` for this turn, checked before the
/// turn starts (Layer 1 of the owner's anti-ban rule): every refusal starts
/// with [`crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED`], and none falls
/// back to another model, account or provider.
///
/// - An API provider that may be Antigravity's, Google's or Gemini's
///   ([`crate::codex_security::account_blocked`]) is refused whatever the
///   model, so is a sign-in it would run on that is.
/// - A model that may be Antigravity's, Google's or Gemini's, or another
///   maker's than OpenAI's, by its name or the id its API provider serves it
///   as ([`pill_proto::api::blocked_for_codex_security`]), is refused.
/// - On an API provider that is a pill-router (at its address, said so when
///   asked: `probe`, or looking like one), what the workspace's pill-router
///   serves Codex Security alone, failing closed
///   ([`crate::codex_security::pill_router_provider_refusal`]).
/// - On pill-router, a model chosen (none is refused), that pill-router has
///   said it serves Codex Security by its ids and aliases
///   ([`crate::codex_security::pill_router_serves`]): never one Antigravity's
///   broker leases, and nothing on a pill-router from before
///   `/v1/capabilities`. A pill-router not connected or switched off is left
///   to refuse the turn in its own words.
pub(crate) fn validate_codex_security_model(
    harness: &str,
    model: Option<&str>,
    routing: &pill_proto::Routing,
    accounts: &[pill_proto::Account],
    pill_router: Option<&pill_proto::PillRouter>,
    probe: Option<crate::codex_security::RouterProbe>,
) -> Result<(), String> {
    use crate::codex_security::{blocked_reason, no_model_refusal, pill_router_provider_refusal, pill_router_refusal};
    use pill_proto::api::EffectiveAuth;
    let effective = pill_proto::api::harness_auth(harness, routing, accounts);
    let named = |name: &Option<String>| name.as_deref().and_then(|name| accounts.iter().find(|a| a.name == name));
    let on = match &effective {
        EffectiveAuth::Api { provider } => named(provider),
        EffectiveAuth::Account { account } => named(account),
        _ => None,
    };
    // The account or provider its auth names, or the provider the member
    // chose, which a blocked one never fits so its auth names none.
    if let Some(why) = crate::codex_security::chosen_blocked_reason(harness, routing, accounts) {
        return Err(why);
    }
    let model = model.map(str::trim);
    if model.is_some_and(str::is_empty) {
        return Err("Codex Security was asked for a blank model. Pick one of OpenAI's models.".to_owned());
    }
    if let Some(why) = model.and_then(blocked_reason) {
        return Err(why);
    }
    match &effective {
        EffectiveAuth::Api { provider: Some(_) } => {
            let Some(provider) = on else { return Ok(()) };
            // The id the provider serves it as is asked again.
            let served = model.and_then(|m| provider.models.get(m)).map(|id| id.trim()).filter(|id| !id.is_empty());
            if let Some(why) = served.and_then(blocked_reason) {
                return Err(why);
            }
            match pill_router_provider_refusal(provider, model, served, pill_router, probe) {
                Some(why) => Err(why),
                None => Ok(()),
            }
        }
        EffectiveAuth::PillRouter => {
            if pill_proto::api::pill_router_refusal(pill_router).is_some() {
                return Ok(());
            }
            let Some(model) = model else { return Err(no_model_refusal()) };
            match crate::codex_security::pill_router_serves(pill_router, model) {
                true => Ok(()),
                false => Err(pill_router_refusal()),
            }
        }
        _ => Ok(()),
    }
}

/// Whether Antigravity on an account runs `name`: as the record says
/// ([`pill_proto::api::model_runs_in_on`]) where it has the model's row,
/// else where the account names it, or it is a Gemini model.
fn native_account_runs(
    harness: &str,
    name: &str,
    account: Option<&str>,
    routing: &pill_proto::Routing,
    accounts: &[pill_proto::Account],
    row: Option<&pill_proto::Model>,
    pill_router: Option<&pill_proto::PillRouter>,
) -> bool {
    match row {
        Some(row) => pill_proto::api::model_runs_in_on(row, harness, routing, accounts, pill_router),
        None => {
            let named = account.and_then(|account| accounts.iter().find(|a| a.name == account)).is_some_and(|a| a.models.contains_key(name));
            named || pill_proto::catalog::model_family(name) == Some("gemini")
        }
    }
}

/// [`pill_proto::api::pill_router_serves_for`], for `model` by pill-router's
/// canonical id or one of its aliases.
fn pill_router_serves_named(pill_router: Option<&pill_proto::PillRouter>, model: &str, harness: &str, routing: &pill_proto::Routing) -> bool {
    if pill_proto::api::pill_router_serves_for(pill_router, model, harness, routing) {
        return true;
    }
    let Some(pr) = pill_router else { return false };
    pr.models.values().any(|m| m.aliases.iter().any(|alias| alias.trim().eq_ignore_ascii_case(model)) && pill_proto::api::pill_router_serves_for(Some(pr), &m.id, harness, routing))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account_row(value: serde_json::Value) -> pill_proto::Account {
        serde_json::from_value(value).unwrap()
    }

    /// Codex Security's anti-ban rule (Layer 1): a model or an account that
    /// may be Antigravity's, Google's or Gemini's is refused before the turn
    /// starts with `AntigravityModelBlocked`, wherever it is signed in; on
    /// pill-router only OpenAI's own on the Responses API runs; nothing
    /// falls back, and no other harness is touched.
    #[test]
    fn codex_security_is_never_started_on_an_antigravity_google_or_gemini_model_or_account() {
        use pill_proto::api::{AuthMode, HarnessAuth, PillRouterWire::*};
        let provider = |name: &str, address: &str, wire: &str, models: serde_json::Value| {
            account_row(serde_json::json!({
                "name": name, "provider": "api-custom", "kind": "key", "format": "openai", "address": address,
                "credential": "", "state": "ok", "rev": 1, "created_rev": 1, "models": models,
                "api": { "preset": "custom", "label": name, "wire": wire },
            }))
        };
        let openai = provider("OpenAI", "https://api.openai.com", "openai_compatible", serde_json::json!({ "gpt-6-sol": "", "house-large": "google/gemini-4-pro" }));
        let google = provider("Google", "https://generativelanguage.googleapis.com/v1beta/openai", "openai_compatible", serde_json::json!({ "gpt-6-sol": "" }));
        let accounts = vec![openai, google];
        let on = |mode: AuthMode, provider: Option<&str>| {
            let mut routing = pill_proto::Routing::default();
            routing.harnesses.insert("codex-security".into(), HarnessAuth { mode, provider: provider.map(str::to_owned) });
            routing
        };
        let api = on(AuthMode::Api, Some("OpenAI"));
        let check = |model: &str, routing: &pill_proto::Routing, pr: Option<&pill_proto::PillRouter>| {
            validate_antigravity_model("codex-security", Some(model), &wire::TurnAuth::Api, routing, &accounts, None, &[], pr)
        };
        let blocked = |r: Result<(), String>| r.is_err_and(|why| why.starts_with("AntigravityModelBlocked: "));
        for model in ["gemini-4-neon", "gemini4", "gemma-4", "antigravity/gpt-6-sol", "agy:gpt-6-sol", "agy_gpt-6-sol", "google/gemini-4-flash", "google:gpt-6", "claude-opus-5-5"] {
            assert!(blocked(check(model, &api, None)), "{model}");
        }
        assert_eq!(check("gpt-6-sol", &api, None), Ok(()));
        assert!(blocked(check("house-large", &api, None)), "aliased to a Gemini model at its provider");
        assert!(blocked(check("gpt-6-sol", &on(AuthMode::Api, Some("Google")), None)), "a Google provider whatever the model");
        assert!(check("", &api, None).is_err());
        // The Codex Security alias is held to it as well; Codex is not.
        assert!(blocked(validate_antigravity_model("Codex Security", Some("gemini-4-neon"), &wire::TurnAuth::Api, &api, &accounts, None, &[], None)));
        assert_eq!(validate_antigravity_model("codex", Some("gemini-4-neon"), &wire::TurnAuth::Api, &api, &accounts, None, &[], None), Ok(()));
        // On pill-router: OpenAI's own on the Responses API alone.
        let model = |id: &str, wires: &[pill_proto::PillRouterWire], harnesses: &[&str]| pill_proto::PillRouterModel {
            id: id.into(),
            aliases: vec![format!("{id}-alias")],
            wires: wires.to_vec(),
            harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(),
            available: true,
            http_tools_supported: true,
            enabled: true,
            efforts: Vec::new(),
            speeds: Vec::new(),
            default_speed: None,
            input: None,
            tier_kinds: Vec::new(),
        };
        let said = Some(pill_proto::PillRouterStatus { ok: true, capabilities_endpoint: true, ..Default::default() });
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: said.clone(), models: Default::default() };
        for m in [
            model("gpt-6-sol", &[OpenaiResponses, OpenaiChat], &[]),
            model("gpt-house", &[OpenaiResponses, AntigravityGrant], &[]),
            model("gpt-6-chat", &[OpenaiChat], &[]),
            model("gpt-oss-120b", &[OpenaiResponses], &[]),
        ] {
            pr.models.insert(m.id.clone(), m);
        }
        let router = on(AuthMode::PillRouter, None);
        assert_eq!(check("gpt-6-sol", &router, Some(&pr)), Ok(()));
        assert_eq!(check("gpt-6-sol-alias", &router, Some(&pr)), Ok(()));
        for refused in ["gpt-house", "gpt-6-chat", "gpt-oss-120b", "gemini-4-neon"] {
            assert!(blocked(check(refused, &router, Some(&pr))), "{refused}");
        }
        let none = |routing: &pill_proto::Routing, pr: Option<&pill_proto::PillRouter>| validate_antigravity_model("codex-security", None, &wire::TurnAuth::Api, routing, &accounts, None, &[], pr);
        assert!(blocked(none(&router, Some(&pr))), "no model named on pill-router");
        assert_eq!(none(&api, Some(&pr)), Ok(()), "on OpenAI's own provider, its default");
        pr.enabled = false;
        assert_eq!(check("gpt-house", &router, Some(&pr)), Ok(()), "a pill-router switched off refuses the turn in its own words");
        pr.enabled = true;
        // One from before `/v1/capabilities`, or not synced: nothing.
        pr.status = Some(pill_proto::PillRouterStatus { ok: true, capabilities_endpoint: false, ..Default::default() });
        assert!(blocked(check("gpt-6-sol", &router, Some(&pr))));
        assert!(api_models_for("codex-security", &wire::TurnAuth::Api, &router, &accounts, &[], Some(&pr), None, |_| None).is_empty());
        pr.status = said.clone();
        // Told only what it may run.
        let told = |routing: &pill_proto::Routing| api_models_for("codex-security", &wire::TurnAuth::Api, routing, &accounts, &[], Some(&pr), None, |_| None);
        assert_eq!(told(&router), ["gpt-6-sol"]);
        assert_eq!(told(&api), ["gpt-6-sol"], "never `house-large`, a Gemini model at its provider");
        assert!(told(&on(AuthMode::Api, Some("Google"))).is_empty());
        // A custom provider at pill-router's own address is pill-router:
        // never `gpt-oss-*` or a model Antigravity's broker leases.
        let mut accounts = accounts.clone();
        accounts.push(provider("Router", "http://127.0.0.1:8317/v1", "openai_compatible", serde_json::json!({ "gpt-6-sol": "", "gpt-oss-120b": "", "gpt-house": "" })));
        let disguised = on(AuthMode::Api, Some("Router"));
        let check = |model: &str| validate_antigravity_model("codex-security", Some(model), &wire::TurnAuth::Api, &disguised, &accounts, None, &[], Some(&pr));
        assert_eq!(check("gpt-6-sol"), Ok(()));
        assert!(blocked(check("gpt-oss-120b")) && blocked(check("gpt-house")));
        assert!(blocked(check("gpt-6.3-astra")), "listed nowhere on pill-router: refused");
        assert!(blocked(validate_antigravity_model("codex-security", None, &wire::TurnAuth::Api, &disguised, &accounts, None, &[], Some(&pr))), "no model named");
        assert_eq!(api_models_for("codex-security", &wire::TurnAuth::Api, &disguised, &accounts, &[], Some(&pr), None, |_| None), ["gpt-6-sol"]);
        // A custom provider on a public address, found to be a pill-router
        // when its turn asked it (with its key), is told none of its models,
        // as its turns are refused: not the one connected.
        accounts.push(provider("Public", "https://public-router.example.test/v1", "openai_compatible", serde_json::json!({ "gpt-6-sol": "" })));
        let public = on(AuthMode::Api, Some("Public"));
        assert_eq!(api_models_for("codex-security", &wire::TurnAuth::Api, &public, &accounts, &[], Some(&pr), None, |_| None), ["gpt-6-sol"], "not asked yet");
        crate::codex_security::remember_probe("https://public-router.example.test/v1", Some("sk-public"), crate::codex_security::RouterProbe::PillRouter);
        assert!(api_models_for("codex-security", &wire::TurnAuth::Api, &public, &accounts, &[], Some(&pr), None, |_| None).is_empty());
        // What asking it with its own key found is what it is held to, as at
        // its turns, never what asking it with none or another did.
        let private = "http://10.9.8.6:8317/v1";
        accounts.push(provider("Private", private, "openai_compatible", serde_json::json!({ "gpt-6-sol": "" })));
        let on_private = on(AuthMode::Api, Some("Private"));
        let keyed = |key: Option<&str>| api_models_for("codex-security", &wire::TurnAuth::Api, &on_private, &accounts, &[], Some(&pr), None, |asked| {
            assert_eq!(asked.name, "Private");
            key.map(str::to_owned)
        });
        assert!(keyed(Some("sk-own")).is_empty(), "not asked yet, and it looks like a pill-router");
        crate::codex_security::remember_probe(private, Some("sk-own"), crate::codex_security::RouterProbe::NotPillRouter);
        assert_eq!(keyed(Some("sk-own")), ["gpt-6-sol"], "it said, asked with its key, that it is none");
        assert!(keyed(None).is_empty() && keyed(Some("sk-other")).is_empty(), "never asked so");
        crate::codex_security::remember_probe(private, Some("sk-own"), crate::codex_security::RouterProbe::Unverified);
        crate::codex_security::remember_probe(private, None, crate::codex_security::RouterProbe::NotPillRouter);
        assert!(keyed(Some("sk-own")).is_empty(), "no answer to its own key");
        assert_eq!(api_models_for("codex", &wire::TurnAuth::Api, &on(AuthMode::Api, Some("Public")), &accounts, &[], Some(&pr), None, |_| None), Vec::<String>::new(), "Codex's own routing names no provider");
    }

    /// B129: a blank or `default` model, or one Antigravity cannot run where
    /// it is signed in, is refused before the turn starts; its own models
    /// pass, and no other harness is touched.
    #[test]
    fn antigravity_is_never_started_on_a_model_it_cannot_run() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let own = wire::TurnAuth::Account { grant: None };
        let none: &[pill_proto::Account] = &[];
        let routing = pill_proto::Routing::default();
        let check = |model: Option<&str>, auth: &wire::TurnAuth, routing: &pill_proto::Routing, accounts: &[pill_proto::Account], row: Option<&pill_proto::Model>, pr: Option<&pill_proto::PillRouter>| {
            validate_antigravity_model("antigravity", model, auth, routing, accounts, row, &[], pr)
        };
        // Blank and `default`, wherever it runs.
        for bad in ["", "  ", "default", "DEFAULT", " Default "] {
            for auth in [&own, &wire::TurnAuth::Api] {
                assert!(check(Some(bad), auth, &routing, none, None, None).is_err(), "{bad:?}");
            }
        }
        // No model asked, or another harness: left alone.
        assert_eq!(check(None, &own, &routing, none, None, None), Ok(()));
        assert_eq!(validate_antigravity_model("codex", Some("default"), &own, &routing, none, None, &[], None), Ok(()));

        // Its own account (no row): a Gemini model, or one the account names.
        let mut on_account = pill_proto::Routing::default();
        on_account.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        let google = account_row(serde_json::json!({ "name": "Antigravity", "kind": "sign_in", "provider": "google-antigravity", "format": "gemini", "address": "", "models": { "house-model": "house-model" }, "state": "ok", "rev": 1, "created_rev": 1 }));
        let accounts = vec![google];
        let effective = pill_proto::api::harness_auth("antigravity", &on_account, &accounts);
        assert_eq!(effective.account(), Some("Antigravity"), "{effective:?}");
        assert_eq!(check(Some("gemini-4-neon"), &own, &on_account, &accounts, None, None), Ok(()));
        assert_eq!(check(Some("gemini-3.7-flash-high"), &own, &on_account, &accounts, None, None), Ok(()));
        assert_eq!(check(Some("house-model"), &own, &on_account, &accounts, None, None), Ok(()), "one the account names");
        let why = check(Some("ergo-abliterated"), &own, &on_account, &accounts, None, None).unwrap_err();
        assert!(why.contains("ergo-abliterated"), "{why}");
        assert!(check(Some("claude-opus-5-5"), &own, &on_account, &accounts, None, None).is_err());

        // A row the record has: its own say.
        let row: pill_proto::Model = serde_json::from_value(serde_json::json!({ "name": "gemini-4-neon", "efforts": ["high"], "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap();
        let other: pill_proto::Model = serde_json::from_value(serde_json::json!({ "name": "claude-opus-5-5", "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap();
        assert_eq!(check(Some("gemini-4-neon"), &own, &on_account, &accounts, Some(&row), None), Ok(()));
        assert!(check(Some("claude-opus-5-5"), &own, &on_account, &accounts, Some(&other), None).is_err());

        // Nothing set up (the environment's broker leases an account): as on
        // its own.
        assert_eq!(pill_proto::api::harness_auth("antigravity", &routing, none), pill_proto::api::EffectiveAuth::NotSetUp);
        assert_eq!(check(Some("gemini-4-neon"), &own, &routing, none, None, None), Ok(()));
        assert!(check(Some("ergo-abliterated"), &own, &routing, none, None, None).unwrap_err().contains("ergo-abliterated"));

        // On pill-router (a leased account): only what its grant broker leases.
        use pill_proto::api::PillRouterWire::*;
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: Default::default() };
        pr.models.insert(
            "gemini-4-neon".into(),
            pill_proto::PillRouterModel { id: "gemini-4-neon".into(), aliases: vec!["neon".into()], wires: vec![AntigravityGrant], harnesses: vec!["antigravity".into()], available: true, http_tools_supported: true, enabled: true, efforts: Vec::new(), tier_kinds: Vec::new(), speeds: Vec::new(), default_speed: None, input: None },
        );
        let mut on_router = pill_proto::Routing::default();
        on_router.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        assert_eq!(check(Some("gemini-4-neon"), &own, &on_router, none, None, Some(&pr)), Ok(()));
        assert!(check(Some("ergo-abliterated"), &own, &on_router, none, None, Some(&pr)).is_err());
        assert!(check(Some("default"), &own, &on_router, none, None, Some(&pr)).is_err());
        // Through the gateway on pill-router: by id or alias.
        assert_eq!(check(Some("gemini-4-neon"), &wire::TurnAuth::Api, &on_router, none, None, Some(&pr)), Ok(()));
        assert_eq!(check(Some("neon"), &wire::TurnAuth::Api, &on_router, none, None, Some(&pr)), Ok(()));
        assert!(check(Some("ergo-abliterated"), &wire::TurnAuth::Api, &on_router, none, None, Some(&pr)).is_err());
        // pill-router switched off or not connected: left to the sign-in,
        // which says so in its own words, whatever the model.
        let off = pill_proto::PillRouter { enabled: false, ..pr.clone() };
        for auth in [&own, &wire::TurnAuth::Api] {
            assert_eq!(check(Some("gemini-4-neon"), auth, &on_router, none, None, Some(&off)), Ok(()));
            assert_eq!(check(Some("ergo-abliterated"), auth, &on_router, none, None, Some(&off)), Ok(()));
            assert_eq!(check(Some("gemini-4-neon"), auth, &on_router, none, None, None), Ok(()));
        }
        assert!(check(Some("default"), &own, &on_router, none, None, Some(&off)).is_err(), "never a model at all");
        // A pill-router that has synced nothing yet narrows nothing beyond
        // what Antigravity runs at all.
        let unsynced = pill_proto::PillRouter { models: Default::default(), ..pr.clone() };
        assert_eq!(check(Some("gemini-4-argon"), &own, &on_router, none, None, Some(&unsynced)), Ok(()));
        assert!(check(Some("ergo-abliterated"), &own, &on_router, none, None, Some(&unsynced)).is_err());
    }

    /// Muse Code is told what it runs where it is: on pill-router, what
    /// pill-router names it for over the Responses API, on a subscription or
    /// turned on for it; on an API provider, all it serves. Its own list
    /// (Meta's) bounds neither. OpenCode is told the models of one format.
    #[test]
    fn muse_code_is_told_other_makers_models_off_its_own_account() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let routed = |id: &str, harnesses: &[&str], kind: &str, dialect: Option<&str>| {
            serde_json::json!({ "id": id, "wires": ["anthropic", "openai_responses", "openai_chat"], "harnesses": harnesses, "tier_kinds": [kind],
                "input": { "modalities": ["text"], "tiers": [{ "kind": kind, "provider": "p", "dialect": dialect, "source": "static" }] } })
        };
        let pr: pill_proto::PillRouter = serde_json::from_value(serde_json::json!({ "url": "http://127.0.0.1:8317", "models": {
            "gpt-6-sol": routed("gpt-6-sol", &["muse", "opencode"], "subscription", None),
            "gpt-6-api": routed("gpt-6-api", &["muse", "opencode"], "api", Some("openai_responses")),
            "glm-5.3": routed("glm-5.3", &["opencode"], "api", Some("openai_chat")),
        } }))
        .unwrap();
        let own: pill_proto::Model = serde_json::from_value(serde_json::json!({ "name": "muse-spark-1.3", "from_harness": "muse", "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap();
        let provider = account_row(serde_json::json!({
            "name": "router", "kind": "key", "provider": "api-custom", "format": "responses", "address": "http://127.0.0.1:18080",
            "credential": "account:router", "state": "ok", "rev": 1, "created_rev": 1, "models": { "gpt-6-sol": "", "claude-opus-5-5": "" },
            "api": { "preset": "custom", "label": "Router", "wire": "openai_compatible", "harnesses": ["muse"] },
        }));
        let (models, accounts) = (vec![own], vec![provider]);
        let told = |harness: &str, routing: &pill_proto::Routing, run: Option<&str>| api_models_for(harness, &wire::TurnAuth::Api, routing, &accounts, &models, Some(&pr), run, |_| None);
        let on = |harness: &str, mode: AuthMode, provider: Option<&str>| {
            let mut routing = pill_proto::Routing::default();
            routing.harnesses.insert(harness.into(), HarnessAuth { mode, provider: provider.map(str::to_owned) });
            routing
        };
        let mut router = on("muse", AuthMode::PillRouter, None);
        assert_eq!(told("muse", &router, Some("gpt-6-sol")), ["gpt-6-sol"]);
        router.harness_models.insert("muse".into(), [("pill_router".to_owned(), [("gpt-6-api".to_owned(), true)].into())].into());
        assert_eq!(told("muse", &router, Some("gpt-6-sol")), ["gpt-6-api", "gpt-6-sol"]);
        assert_eq!(told("muse", &on("muse", AuthMode::Api, Some("router")), None), ["claude-opus-5-5", "gpt-6-sol"]);
        for harness in ["opencode", "pi"] {
            let pr_on = on(harness, AuthMode::PillRouter, None);
            assert!(!told(harness, &pr_on, Some("gpt-6-sol")).contains(&"glm-5.3".to_owned()), "{harness}: another format");
        }
        assert_eq!(told("opencode", &on("opencode", AuthMode::PillRouter, None), Some("glm-5.3")), ["glm-5.3"], "chat completions alone");
    }

    /// Review 1 P2: a harness is told only the models it has on, on the
    /// provider it shares with others; a choice another harness keeps, or
    /// one about another model, leaves it as it was, and a model linked to
    /// the provider by hand stays on.
    #[test]
    fn a_harness_on_a_shared_provider_is_told_only_what_it_has_on() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let mut row = account_row(serde_json::json!({
            "name": "shared", "kind": "key", "provider": "api-custom", "format": "chat", "address": "http://127.0.0.1:18080",
            "credential": "account:shared", "state": "ok", "rev": 1, "created_rev": 1,
            "models": { "glm-5.3": "glm-5.3", "kimi-k3": "kimi-k3", "mimo-2": "mimo-2" },
            "api": { "preset": "custom", "label": "Router", "wire": "openai_compatible", "harnesses": ["opencode", "pi"] },
        }));
        row.catalog = pill_proto::catalog::Catalog::seeded(&[("glm-5.3", ""), ("kimi-k3", "")].iter().map(|(m, id)| ((*m).to_owned(), (*id).to_owned())).collect(), pill_proto::catalog::ModelSource::Custom, "chat");
        let accounts = vec![row];
        let mut routing = pill_proto::Routing::default();
        for h in ["opencode", "pi"] {
            routing.harnesses.insert(h.into(), HarnessAuth { mode: AuthMode::Api, provider: Some("shared".into()) });
        }
        let told = |routing: &pill_proto::Routing, h: &str| {
            let mut m = api_models_for(h, &wire::TurnAuth::Api, routing, &accounts, &[], None, None, |_| None);
            m.sort();
            m
        };
        let all = ["glm-5.3", "kimi-k3", "mimo-2"];
        assert_eq!(told(&routing, "opencode"), all);
        routing.harness_models.entry("pi".into()).or_default().entry("api:shared".into()).or_default().insert("kimi-k3".into(), false);
        assert_eq!(told(&routing, "opencode"), all, "another harness's choice");
        assert_eq!(told(&routing, "pi"), ["glm-5.3", "mimo-2"], "its own, and the model linked by hand stays");
    }

    /// B129: through an API provider, Antigravity runs only a model the
    /// provider lists (where it lists any) that Antigravity may run.
    #[test]
    fn antigravity_through_an_api_provider_runs_only_what_it_may() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let gateway = |name: &str, models: serde_json::Value| {
            account_row(serde_json::json!({
                "name": name, "kind": "key", "provider": "api-custom", "format": "gemini", "address": "http://127.0.0.1:18080",
                "credential": format!("account:{name}"), "state": "ok", "rev": 1, "created_rev": 1, "models": models,
                "api": { "preset": "custom", "label": "Router", "wire": "gemini", "harnesses": ["antigravity"] },
            }))
        };
        let listed = gateway("gw", serde_json::json!({ "gemini-4-neon": "gemini-4-neon", "claude-opus-5-5": "claude-opus-5-5" }));
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("gw".into()) });
        let accounts = vec![listed];
        assert_eq!(pill_proto::api::harness_auth("antigravity", &routing, &accounts).api(), Some("gw"));
        let check = |model: &str| validate_antigravity_model("antigravity", Some(model), &wire::TurnAuth::Api, &routing, &accounts, None, &[], None);
        assert_eq!(check("gemini-4-neon"), Ok(()));
        assert!(check("claude-opus-5-5").is_err(), "another maker's model");
        assert!(check("ergo-abliterated").is_err(), "not one it lists");
        assert!(check("default").is_err());

        // A provider that lists none: any model Antigravity may run.
        let open = gateway("open", serde_json::json!({}));
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("open".into()) });
        let accounts = vec![open];
        let check = |model: &str| validate_antigravity_model("antigravity", Some(model), &wire::TurnAuth::Api, &routing, &accounts, None, &[], None);
        assert_eq!(check("gemini-4-neon"), Ok(()));
        assert!(check("claude-opus-5-5").is_err(), "another maker's model");
    }

    /// A harness on pill-router through the gateway is told the models it
    /// routes that the member left on, in a wire it speaks, that it may
    /// run: none while pill-router is off or gone, or on a leased account.
    #[test]
    fn a_harness_on_pill_router_is_told_the_models_it_routes_for_it() {
        use pill_proto::api::{AuthMode, HarnessAuth, PillRouterWire::*};
        let model = |id: &str, wires: &[pill_proto::PillRouterWire], harnesses: &[&str], enabled: bool| pill_proto::PillRouterModel {
            id: id.into(),
            aliases: Vec::new(),
            wires: wires.to_vec(),
            harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(),
            available: false,
            http_tools_supported: true,
            enabled,
            efforts: Vec::new(),
            speeds: Vec::new(),
            default_speed: None,
            input: None,
            tier_kinds: Vec::new(),
        };
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:8317".into(), enabled: true, has_key: false, status: None, models: Default::default() };
        for m in [
            model("claude-opus-5-5", &[Anthropic, OpenaiChat], &[], true),
            model("gpt-6-sol", &[OpenaiResponses, OpenaiChat], &[], true),
            model("glm-5", &[OpenaiChat], &["opencode"], true),
            model("gemini-4-neon", &[AntigravityGrant], &["antigravity"], true),
            model("claude-off", &[Anthropic], &[], false),
        ] {
            pr.models.insert(m.id.clone(), m);
        }
        let mut routing = pill_proto::Routing::default();
        for h in ["claude-code", "codex", "opencode", "antigravity"] {
            routing.harnesses.insert(h.into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        }
        let told = |h: &str, pr: Option<&pill_proto::PillRouter>| api_models_for(h, &wire::TurnAuth::Api, &routing, &[], &[], pr, None, |_| None);
        assert_eq!(told("claude-code", Some(&pr)), ["claude-opus-5-5"]);
        assert_eq!(told("codex", Some(&pr)), ["gpt-6-sol"]);
        assert_eq!(told("opencode", Some(&pr)), ["claude-opus-5-5", "glm-5", "gpt-6-sol"]);
        assert!(told("antigravity", Some(&pr)).is_empty(), "served on a leased account, not over HTTP");
        assert!(api_models_for("antigravity", &wire::TurnAuth::Account { grant: None }, &routing, &[], &[], Some(&pr), None, |_| None).is_empty());
        // Told with its turn's model: only those in the same format, so a
        // harness registering them under one wire never sends one in another.
        let with = |h: &str, run: &str| api_models_for(h, &wire::TurnAuth::Api, &routing, &[], &[], Some(&pr), Some(run), |_| None);
        assert_eq!(with("opencode", "glm-5"), ["glm-5"]);
        assert_eq!(with("opencode", "claude-opus-5-5"), ["claude-opus-5-5"]);
        assert_eq!(with("opencode", "gpt-6-sol"), ["gpt-6-sol"]);
        assert_eq!(with("opencode", "not-routed"), ["claude-opus-5-5", "glm-5", "gpt-6-sol"], "a model it does not route narrows nothing");
        // Codex sends every model in the Responses API: one served in
        // Anthropic's Messages API first, and the Responses API too, is
        // Codex's in its own wire.
        pr.models.insert("gpt-6-both".into(), model("gpt-6-both", &[Anthropic, OpenaiResponses], &[], true));
        let with = |h: &str, run: &str| api_models_for(h, &wire::TurnAuth::Api, &routing, &[], &[], Some(&pr), Some(run), |_| None);
        assert_eq!(with("codex", "gpt-6-sol"), ["gpt-6-both", "gpt-6-sol"]);
        assert_eq!(with("codex", "gpt-6-both"), ["gpt-6-both", "gpt-6-sol"]);
        assert!(told("claude-code", None).is_empty());
        pr.enabled = false;
        assert!(told("claude-code", Some(&pr)).is_empty());
    }

    fn efforts(list: &[&str]) -> Vec<String> {
        list.iter().map(|e| (*e).to_owned()).collect()
    }

    #[test]
    fn a_members_effort_antigravity_has_no_slug_of_is_said_never_clamped() {
        let offered = efforts(&["low", "medium", "high"]);
        assert_eq!(antigravity_slug_checked("gemini-4-neon", Some("low"), &offered), Ok("gemini-4-neon-low".into()));
        let why = antigravity_slug_checked("gemini-4-neon", Some("max"), &offered).unwrap_err();
        assert_eq!(why, "Antigravity has no max variant for gemini-4-neon (offers: low, medium, high)");
        assert!(antigravity_slug_checked("gemini-4-neon", Some("ultrathink"), &offered).is_err());
        // No effort chosen: the offered default, as for a thread.
        assert_eq!(antigravity_slug_checked("gemini-4-neon", None, &offered), Ok("gemini-4-neon-high".into()));
        // A slug already, or a model of no efforts: kept.
        assert_eq!(antigravity_slug_checked("gemini-4-neon-xhigh", Some("max"), &offered), Ok("gemini-4-neon-xhigh".into()));
        assert_eq!(antigravity_slug_checked("gemini-4-neon", Some("max"), &[]), Ok("gemini-4-neon".into()));
        // The unchecked one a thread uses still falls back.
        assert_eq!(antigravity_slug("gemini-4-neon", Some("max"), &offered), "gemini-4-neon-high");
    }

    /// A model pill-router's grant broker leases at one effort alone
    /// (`gemini-4-argon-high`, synced as `gemini-4-argon` at `high`) is named
    /// by that slug whatever effort a turn asks, or none.
    #[test]
    fn a_single_effort_base_model_is_named_by_its_one_slug() {
        let offered = efforts(&["high"]);
        for effort in [None, Some("high"), Some("HIGH")] {
            assert_eq!(antigravity_slug("gemini-4-argon", effort, &offered), "gemini-4-argon-high", "{effort:?}");
            assert_eq!(antigravity_slug_checked("gemini-4-argon", effort, &offered), Ok("gemini-4-argon-high".into()), "{effort:?}");
        }
        assert_eq!(antigravity_slug("gemini-4-argon", Some("low"), &offered), "gemini-4-argon-high", "a thread's effort it lacks falls back");
        assert!(antigravity_slug_checked("gemini-4-argon", Some("low"), &offered).is_err(), "a member's is said, never clamped");
    }

    /// Antigravity on pill-router (`AuthMode::PillRouter`): no account row is
    /// its sign-in, so the lease is asked for, and the turn's `agy` is given,
    /// the slug for the turn's effort from the base name pill-router synced,
    /// on a lease of pill-router's (`LeaseSource::PillRouter`).
    #[test]
    fn antigravity_on_pill_router_leases_and_runs_the_slug_of_a_synced_base_model() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        let accounts: Vec<pill_proto::Account> = Vec::new();
        let auth = pill_proto::api::harness_auth("antigravity", &routing, &accounts);
        assert_eq!(auth, pill_proto::api::EffectiveAuth::PillRouter);
        assert_eq!(auth.account(), None, "no account row is its sign-in");
        let row = |name: &str, offered: &[&str]| -> pill_proto::Model {
            serde_json::from_value(serde_json::json!({ "name": name, "efforts": offered, "from_pill_router": true, "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let neon = row("gemini-4-neon", &["low", "medium", "high"]);
        let argon = row("gemini-4-argon", &["high"]);
        // The lease, as `runner::lease_context` asks it.
        let leasing = wire::TurnAuth::Account { grant: None };
        assert_eq!(model_named_for(Some("gemini-4-neon"), Some("medium"), "antigravity", &leasing, Some(&neon), None).as_deref(), Some("gemini-4-neon-medium"));
        assert_eq!(model_named_for(Some("gemini-4-argon"), None, "antigravity", &leasing, Some(&argon), None).as_deref(), Some("gemini-4-argon-high"));
        let request = crate::grant_broker::LeaseRequest {
            model: model_named_for(Some("gemini-4-argon"), Some("high"), "antigravity", &leasing, Some(&argon), None),
            session: crate::grant_broker::node_session("nod_1"),
            exclude_accounts: Vec::new(),
            source: crate::grant_broker::LeaseSource::PillRouter { generation: 1 },
            shared_exclusions: Vec::new(),
            confirm_only: false,
        };
        assert_eq!(request.model.as_deref(), Some("gemini-4-argon-high"));
        // The turn, on the grant that lease made.
        let lease = crate::grant_broker::tests::lease("ag-1", "ya29.token", 1_800_000_000_000 + 3_600_000);
        let grant = crate::grant_broker::grant_of(&lease, 1, 1_800_000_000_000).expect("a grant of the lease");
        let granted = wire::TurnAuth::Account { grant: Some(grant) };
        assert_eq!(model_named_checked(Some("gemini-4-argon"), Some("high"), true, "antigravity", &granted, Some(&argon), None), Ok(Some("gemini-4-argon-high".into())));
        assert_eq!(model_named_for(Some("gemini-4-neon"), None, "antigravity", &granted, Some(&neon), None).as_deref(), Some("gemini-4-neon-high"));
        // A base model synced with no efforts is asked for as it is.
        let flash = row("gemini-4-flash", &[]);
        assert_eq!(model_named_for(Some("gemini-4-flash"), Some("high"), "antigravity", &granted, Some(&flash), None).as_deref(), Some("gemini-4-flash"));
    }

    /// A direct sign-in's base model, as the record keeps it (its own name
    /// there), and the effort a member chose name the slug `agy` runs.
    #[test]
    fn a_direct_sign_ins_base_model_and_effort_name_its_slug() {
        let own = wire::TurnAuth::Account { grant: None };
        let account = account_row(serde_json::json!({
            "name": "Antigravity", "provider": "google-antigravity", "kind": "sign_in", "format": "gemini", "address": pill_proto::ANTIGRAVITY_ADDRESS,
            "credential": "", "state": "ok", "rev": 1, "created_rev": 1, "models": { "gemini-3.7-flash": "gemini-3.7-flash", "gemini-2.5-flash": "gemini-2.5-flash" },
        }));
        let row = |name: &str, efforts: &[&str]| -> pill_proto::Model { serde_json::from_value(serde_json::json!({ "name": name, "names": { "harnesses": [] }, "efforts": efforts, "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap() };
        let flash = row("gemini-3.7-flash", &["low", "medium", "high"]);
        let named = |effort: Option<&str>| model_named_checked(Some("gemini-3.7-flash"), effort, effort.is_some(), "antigravity", &own, Some(&flash), Some(&account));
        assert_eq!(named(Some("low")), Ok(Some("gemini-3.7-flash-low".into())), "never Cloud Code's `-tiered` wire id");
        assert_eq!(named(None), Ok(Some("gemini-3.7-flash-high".into())));
        assert!(named(Some("xhigh")).is_err());
        let older = row("gemini-2.5-flash", &[]);
        assert_eq!(model_named_checked(Some("gemini-2.5-flash"), None, false, "antigravity", &own, Some(&older), Some(&account)), Ok(Some("gemini-2.5-flash".into())));
    }

    #[test]
    fn the_checked_name_is_strict_only_for_antigravity_on_its_own_account() {
        let own = wire::TurnAuth::Account { grant: None };
        let row: pill_proto::Model = serde_json::from_value(serde_json::json!({ "name": "gemini-4-neon", "names": { "harnesses": [] }, "efforts": ["low", "high"], "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).unwrap();
        let why = model_named_checked(Some("gemini-4-neon"), Some("max"), true, "antigravity", &own, Some(&row), None).unwrap_err();
        assert!(why.contains("no max variant"), "{why}");
        assert_eq!(model_named_checked(Some("gemini-4-neon"), Some("max"), false, "antigravity", &own, Some(&row), None), Ok(Some("gemini-4-neon-high".into())), "the job's own effort is placed");
        assert_eq!(model_named_checked(Some("gemini-4-neon"), Some("max"), true, "antigravity", &wire::TurnAuth::Api, Some(&row), None), Ok(Some("gemini-4-neon".into())), "through the gateway the effort goes apart");
        assert_eq!(model_named_checked(Some("gpt-6-sol"), Some("max"), true, "codex", &own, None, None), Ok(Some("gpt-6-sol".into())));
    }
}
