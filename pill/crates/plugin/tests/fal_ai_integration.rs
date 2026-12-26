//! fal.ai (`dev.pill.fal-ai`): image, video, audio and 3D generation, as
//! shipped under `plugins/integrations/fal-ai/` (`itm_01M9RP5ZZ1PWHG80T9V3VGMP19`).
//!
//! `genmedia-cli` v0.7.1 bundles `@fal-ai/client` 1.10.0, whose host check
//! can hand `FAL_KEY` to a look-alike host, and a local run of it is outside
//! Pill's egress allowlist. So the built-in is fal's own hosted
//! model-generation MCP at `https://mcp.fal.ai/mcp-relay`: OAuth 2.1 with
//! PKCE and dynamic client registration at WorkOS AuthKit
//! (`https://authkit.fal.ai`), billed in the member's fal credits. These
//! tests hold the manifest to that, and to the hints taken from fal's tool
//! reference. The live sign-in metadata, registration and resource checks
//! are recorded in the integration's AUDIT.md.

use std::path::Path;

use pill_plugin::integration::{AuthFlow, IntegrationManifest, ReadOnlyEnforcement};
use serde_json::{json, Value};

const FOLDER: &str = "fal-ai";
const SERVER: &str = "https://mcp.fal.ai/mcp-relay";

fn load() -> (IntegrationManifest, Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(FOLDER).join("pill-plugin.json");
    let text = std::fs::read_to_string(path).expect("the manifest ships");
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{FOLDER}: {err}"));
    (manifest, serde_json::from_str(&text).unwrap())
}

fn texts(value: &Value) -> Vec<&str> {
    value.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect()
}

#[test]
fn the_manifest_passes_the_rust_validator_and_round_trips() {
    let (manifest, _) = load();
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.id, "dev.pill.fal-ai");
    assert!(manifest.built_in);
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest, "what is read is what is written");
}

#[test]
fn it_is_fals_own_hosted_relay_on_the_video_shelf() {
    let (manifest, v) = load();
    assert_eq!((v["name"].as_str(), manifest.display()), (Some("fal.ai"), "fal.ai"));
    assert!(v.get("display_name").is_none(), "keeps its own name");
    assert_eq!(v["category"], "web_media_design");
    assert_eq!(v["subcategory"], "video_audio_images");

    assert_eq!(v["tier"], "official_remote_mcp");
    assert_eq!(v["license"], "LicenseRef-Proprietary-Remote-MCP");
    assert_eq!(v["install"], json!({ "strategy": "remote_mcp", "no_auto_update": true }));
    let runtime = &v["runtime"];
    assert_eq!(runtime["mode"], "remote_mcp");
    // The model-generation relay, never the API-key-only Platform MCP
    // (api.fal.ai/v1/mcp/platform) or the docs-only server (fal.ai/docs/mcp).
    assert_eq!(runtime["remote_mcp_url"], SERVER, "the URL fal documents for generation");
    assert_eq!(runtime["execution_locality"], "hub_direct");
    assert_eq!(runtime["os_support"], json!(["macos", "linux", "windows"]));
    assert!(runtime.get("command").is_none() && runtime.get("args").is_none(), "nothing runs on a node");
    // Its one trigger is the hub's own call of a tool that reads: never a
    // webhook, and never a run.
    let triggers = v["triggers"].as_array().unwrap();
    assert!(triggers.iter().all(|t| t["kind"] == "mcp_poll" && t["tool_name"] == "check_job"), "{triggers:?}");
    assert!(v["permissions"].get("public_webhook").is_none(), "no webhook");
    assert_eq!(v["profiles"], json!({ "multi_profile": true, "isolation": "oauth_token_set", "default_profile": "default" }));
}

#[test]
fn it_signs_in_with_oauth_and_never_takes_an_api_key() {
    let (manifest, v) = load();
    assert_eq!(manifest.auth.flows(), vec![AuthFlow::RemoteMcpOauth]);
    assert!(v["auth"].get("secrets").is_none(), "the relay signs in through the browser: no API key");
    // genmedia-cli v0.7.1 and its FAL_KEY are never named, so a later edit
    // can't quietly switch to the local client.
    let text = v.to_string();
    for gone in ["genmedia", "FAL_KEY", "api.fal.ai"] {
        assert!(!text.contains(gone), "{gone}");
    }
}

#[test]
fn only_the_relay_and_its_authorization_server_are_reached() {
    let (_, v) = load();
    // mcp.fal.ai serves the MCP and its RFC 9728 metadata; authkit.fal.ai
    // (its `authorization_servers`) serves RFC 8414 metadata, registration,
    // token and revocation. fal.ai's sign-in pages are the member's browser's.
    let url = v["runtime"]["remote_mcp_url"].as_str().unwrap();
    let host = url.strip_prefix("https://").and_then(|rest| rest.split('/').next()).expect("an https URL");
    assert_eq!(v["permissions"]["network"], json!([host, "authkit.fal.ai"]));
    assert!(v["runtime"].get("proxy_allowed").is_none(), "not opted in to proxied calls");
}

#[test]
fn read_only_is_held_by_the_tools_fal_marks_read_only() {
    let (manifest, v) = load();
    // AuthKit offers dynamically registered clients only openid, profile,
    // email and offline_access: no scope narrows a grant, so none is named
    // and the hub's tool policy holds Read-only (a tool not marked read-only
    // is refused, so an unannotated server fails closed).
    assert_eq!(v["runtime"]["capability_tiers"], json!(["read_only", "standard"]));
    assert_eq!(v["auth"]["remote_mcp_oauth"], json!({ "read_only_enforcement": "tool_annotations" }));
    let spec = manifest.auth.remote_mcp_oauth.as_ref().expect("auth.remote_mcp_oauth");
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::ToolAnnotations);
    let notes = texts(&v["agent_hints"]["safety_notes"]);
    let read_only = notes.iter().find(|n| n.starts_with("On a Read-only grant")).unwrap_or_else(|| panic!("a Read-only note: {notes:?}"));
    for needle in ["search_models", "recommend_model", "get_model_schema", "get_pricing", "search_docs", "check_job", "get_job_result", "where fal marks them read-only", "Never run, submit, cancel or upload", "refuses tools not marked read-only"] {
        assert!(read_only.contains(needle), "the Read-only note says {needle:?}: {read_only}");
    }
}

#[test]
fn members_and_agents_are_told_where_data_and_credits_go() {
    let (_, v) = load();
    let tips = v["tips"].to_string();
    assert!(tips.contains("Closed-source hosted server") && tips.contains("credits"), "{tips}");
    assert!(v["setup_note"].as_str().unwrap().contains("credits"));
    // fal bills the Active MCP account, chosen on fal's dashboard for every
    // connected app; the personal account until another is picked.
    let steps = v["setup_steps"].to_string();
    for needle in ["Active MCP account", "fal.ai/dashboard/ai-tools", "personal"] {
        assert!(steps.contains(needle), "setup says {needle:?}: {steps}");
    }
    let notes = v["agent_hints"]["safety_notes"].to_string();
    for needle in ["leave this workspace for fal", "fal credits", "get_pricing", "confirm first", "Active MCP account", "expire"] {
        assert!(notes.contains(needle), "safety notes say {needle:?}: {notes}");
    }
}

#[test]
fn agents_poll_jobs_and_never_pay_twice_to_see_progress() {
    let (_, v) = load();
    // fal's tool reference: "Do not resubmit to check progress: another
    // run_model or submit_job call creates a new billable job."
    let notes = v["agent_hints"]["safety_notes"].to_string();
    for needle in ["Never call run_model or submit_job again", "check_job", "status_url", "poll_after_seconds", "another paid run", "instead of retrying blindly"] {
        assert!(notes.contains(needle), "safety notes say {needle:?}: {notes}");
    }
    let examples = v["agent_hints"]["quick_examples"].to_string();
    for needle in ["recommend_model", "search_models", "get_model_schema", "get_pricing", "submit_job", "check_job", "get_job_result", "response_url", "store_payload: false"] {
        assert!(examples.contains(needle), "quick examples say {needle:?}: {examples}");
    }
    // check_job and get_job_result require endpoint_id and request_id;
    // status_url and response_url are optional (fal's tool reference).
    let polling = texts(&v["agent_hints"]["quick_examples"]).into_iter().find(|e| e.contains("check_job")).expect("a polling example");
    for needle in ["check_job with its endpoint_id and request_id", "get_job_result with the same endpoint_id and request_id"] {
        assert!(polling.contains(needle), "the polling example says {needle:?}: {polling}");
    }
    // A count of fal's models drifts: none in the catalog lines.
    for field in [&v["summary"], &v["agent_hints"]["summary_line"]] {
        let line = field.as_str().unwrap();
        assert!(!line.contains(",000") && !line.contains('+'), "{line}");
    }
}

#[test]
fn agents_upload_files_themselves_and_never_run_what_the_server_returns() {
    let (_, v) = load();
    // upload_file with prepare_upload returns a signed upload_url: the
    // client PUTs the bytes with the returned headers, no Authorization
    // header, no redirects, and keeps the URL private.
    let notes = v["agent_hints"]["safety_notes"].to_string();
    for needle in ["upload_url", "PUT the file's bytes yourself", "without an Authorization header", "never share it", "Never run a command line the server returns"] {
        assert!(notes.contains(needle), "safety notes say {needle:?}: {notes}");
    }
    let examples = v["agent_hints"]["quick_examples"].to_string();
    for needle in ["upload_file", "prepare_upload: true", "file_name", "file_size", "returned headers", "file_url"] {
        assert!(examples.contains(needle), "quick examples say {needle:?}: {examples}");
    }
    let last = texts(&v["agent_hints"]["quick_examples"]).last().copied().unwrap();
    assert!(last.contains("Download") && last.contains("hand back the file"), "{last}");
}

#[test]
fn it_is_told_apart_from_the_other_media_built_ins() {
    let (_, v) = load();
    let when = v["agent_hints"]["recommend_when"].as_str().unwrap();
    assert!(when.chars().count() <= 280 && !when.contains('\n'), "{when}");
    for other in ["Runway", "ElevenLabs", "Replicate", "ComfyUI", "FFmpeg"] {
        assert!(when.contains(other), "recommend_when sets it apart from {other}: {when}");
    }
}

#[test]
fn the_catalog_line_stays_clear_of_generate_and_plumbing_tags() {
    let (_, v) = load();
    // ElevenLabs and integrations_suggest route on these fields: "generate"
    // stays out of them, as it does from Runway's.
    let hints = &v["agent_hints"];
    for (field, text) in [("summary", v["summary"].to_string()), ("summary_line", hints["summary_line"].to_string()), ("recommend_when", hints["recommend_when"].to_string()), ("tags", v["tags"].to_string()), ("capability_tags", hints["capability_tags"].to_string())] {
        assert!(!text.to_lowercase().contains("generate"), "{field}: {text}");
    }
    let tags = hints["capability_tags"].as_array().unwrap();
    for noisy in ["uploads", "credits"] {
        assert!(!tags.iter().any(|t| t == noisy), "{noisy} in {tags:?}");
    }
}
