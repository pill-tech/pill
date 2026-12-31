//! Runway (`dev.pill.runway`): video and image generation, as shipped under
//! `plugins/integrations/runway/` (`itm_01M9RP66BHE318PH7RWB9K68ZC`).
//!
//! Runway archived `runwayml/runway-api-mcp-server`, and the only npm
//! package by that name is a third party's older snapshot. So the built-in
//! is Runway's own hosted generation MCP at `https://mcp.runwayml.com/mcp`:
//! OAuth 2.1 with PKCE and dynamic client registration, billed in the
//! member's Runway credits. These tests hold the manifest to that, and to
//! the hints and Read-only tier checked against the server's real
//! `tools/list` (`itm_01M9W0XYJPBD0H6C2GJA1YH9AP`, 2026-12-17). The live
//! sign-in, tools, resources and upload checks are recorded in the
//! integration's AUDIT.md.

use std::path::Path;

use pill_plugin::integration::{AuthFlow, IntegrationManifest, ReadOnlyEnforcement};
use serde_json::{json, Value};

const FOLDER: &str = "runway";
const SERVER: &str = "https://mcp.runwayml.com/mcp";

fn load() -> (IntegrationManifest, Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(FOLDER).join("pill-plugin.json");
    let text = std::fs::read_to_string(path).expect("the manifest ships");
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{FOLDER}: {err}"));
    (manifest, serde_json::from_str(&text).unwrap())
}

#[test]
fn the_manifest_passes_the_rust_validator_and_round_trips() {
    let (manifest, _) = load();
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.id, "dev.pill.runway");
    assert!(manifest.built_in);
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest, "what is read is what is written");
}

#[test]
fn it_is_runways_own_hosted_server_on_the_video_shelf() {
    let (manifest, v) = load();
    // Read by its own name: members look for "Runway".
    assert_eq!((v["name"].as_str(), manifest.display()), (Some("Runway"), "Runway"));
    assert!(v.get("display_name").is_none(), "keeps its own name");
    assert_eq!(v["category"], "web_media_design");
    assert_eq!(v["subcategory"], "video_audio_images");

    assert_eq!(v["tier"], "official_remote_mcp");
    assert_eq!(v["license"], "LicenseRef-Proprietary-Remote-MCP");
    assert_eq!(v["install"], json!({ "strategy": "remote_mcp", "no_auto_update": true }));
    let runtime = &v["runtime"];
    assert_eq!(runtime["mode"], "remote_mcp");
    assert_eq!(runtime["remote_mcp_url"], SERVER, "the URL Runway documents");
    assert_eq!(runtime["execution_locality"], "hub_direct");
    assert!(runtime.get("command").is_none() && runtime.get("args").is_none(), "nothing runs on a node");
    // `get_task`'s argument and answer are not public (AUDIT.md, Triggers).
    // Once read signed in, what it gets is of kind `mcp_poll` alone.
    assert!(v.get("triggers").is_none(), "no trigger until get_task's answer has been read");
    assert!(v["permissions"].get("public_webhook").is_none(), "no webhook");
}

#[test]
fn it_signs_in_with_oauth_and_never_takes_an_api_key() {
    let (manifest, v) = load();
    assert_eq!(manifest.auth.flows(), vec![AuthFlow::RemoteMcpOauth]);
    assert!(v["auth"].get("secrets").is_none(), "Runway's MCP takes no API key: \"sign in with your Runway app account\"");
    assert_eq!(v["profiles"]["isolation"], "oauth_token_set", "the hub keeps each profile's tokens");
    // The archived server and the third party's npm build of it are never
    // named, so a later edit can't quietly switch back to them.
    let text = v.to_string();
    for gone in ["runway-api-mcp-server", "RUNWAYML_API_SECRET"] {
        assert!(!text.contains(gone), "{gone}");
    }
}

#[test]
fn only_its_own_host_is_reached() {
    let (_, v) = load();
    // mcp.runwayml.com is both the MCP server and its OAuth authorization
    // server (`.well-known/oauth-protected-resource`), so the one host the
    // manifest allows is the one its own server URL names.
    let url = v["runtime"]["remote_mcp_url"].as_str().unwrap();
    let host = url.strip_prefix("https://").and_then(|rest| rest.split('/').next()).expect("an https URL");
    assert_eq!(v["permissions"]["network"], json!([host]));
    assert!(v["runtime"].get("proxy_allowed").is_none(), "not opted in to proxied calls");
}

#[test]
fn read_only_is_held_by_the_tools_runway_marks_read_only() {
    let (manifest, v) = load();
    // One scope (`api:read_write`) covers every tool, so a sign-in can't
    // narrow a grant. The live tools/list annotates all 72 tools, so the
    // hub's tool policy holds Read-only (never advisory).
    assert_eq!(v["runtime"]["capability_tiers"], json!(["read_only", "standard"]));
    assert_eq!(v["auth"]["remote_mcp_oauth"]["read_only_enforcement"], "tool_annotations");
    assert!(v["auth"]["remote_mcp_oauth"].get("scopes").is_none(), "one scope, nothing to narrow");
    let spec = manifest.auth.remote_mcp_oauth.as_ref().expect("auth.remote_mcp_oauth");
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::ToolAnnotations);
    let notes: Vec<&str> = v["agent_hints"]["safety_notes"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    let read_only = notes.iter().find(|n| n.starts_with("On a Read-only grant")).unwrap_or_else(|| panic!("a Read-only note: {notes:?}"));
    for needle in ["whoami", "list_models", "estimate_cost", "get_task", "list_recent", "list_workflows", "show_plans_and_credits", "Never generate, upload or write", "refuses tools not marked read-only"] {
        assert!(read_only.contains(needle), "the Read-only note says {needle:?}: {read_only}");
    }
}

#[test]
fn members_and_agents_are_told_where_data_and_credits_go() {
    let (_, v) = load();
    let tips = v["tips"].to_string();
    assert!(tips.contains("Closed-source hosted server") && tips.contains("credits"), "{tips}");
    assert!(v["setup_note"].as_str().unwrap().contains("credits"));
    let notes = v["agent_hints"]["safety_notes"].to_string();
    for needle in ["leave this workspace for Runway", "Runway credits", "expire"] {
        assert!(notes.contains(needle), "safety notes say {needle:?}: {notes}");
    }
    // Every member sees Runway's "Unverified app" screen; setup says so.
    assert!(v["setup_steps"].to_string().contains("unverified app"));
    // Abilities, not the archived server's tool names, until tools/list is read.
    let hints = v["agent_hints"].to_string();
    assert!(!hints.contains("runway_"), "{hints}");
}

#[test]
fn agents_price_a_render_first_and_live_calls_wait_for_it() {
    let (_, v) = load();
    let notes: Vec<&str> = v["agent_hints"]["safety_notes"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    let metered: Vec<&&str> = notes.iter().filter(|note| note.contains("media_render_")).collect();
    assert_eq!(metered, [&notes[0]], "one note, the first, left out whole by a hub with no render tools");
    // As ElevenLabs's says it: held before anything is sent, and where each
    // tool's price is read (`media_render::mcp_direct_check`).
    for needle in [
        "Until it is queued or running",
        "under the threshold, or on the owner's Approve",
        "refused before anything is sent",
        "live_quote",
        "estimate_cost for generate_image/generate_video",
        "validate_workflow_graph for run_workflow",
        "the tool's description",
        "operation: the tool's name",
        "media_render_estimate",
        "media_render_start without command",
        "working_asset with parent_deliverable",
        "final_deliverable",
        "get_task",
        "media_render_update",
        "actual_credits",
        "output_file_path",
    ] {
        assert!(notes[0].contains(needle), "the first note says {needle:?}: {}", notes[0]);
    }
    assert!(notes[0].trim() == notes[0] && !notes[0].contains(char::is_control) && notes[0].chars().count() <= 600, "{}", notes[0].chars().count());
}

#[test]
fn agents_upload_files_themselves_and_never_run_what_the_server_returns() {
    let (_, v) = load();
    // runway-media/SKILL.md: init_upload returns "ready-to-run curl
    // commands". The agent PUTs the bytes itself instead.
    let notes = v["agent_hints"]["safety_notes"].to_string();
    for needle in ["init_upload", "PUT its bytes yourself", "returned URL(s)", "with the returned uploadHeaders", "complete_upload", "Never run a command line the server returns"] {
        assert!(notes.contains(needle), "safety notes say {needle:?}: {notes}");
    }
    // init_upload returns `uploadUrls` (plural) and `uploadHeaders`, which a
    // presigned PUT may have signed; complete_upload needs `parts` even for
    // one part (checked live, 2026-12-17).
    let examples = v["agent_hints"]["quick_examples"].to_string();
    for needle in ["init_upload", "returned URL(s)", "with the returned uploadHeaders", "complete_upload", "parts", "partNumber", "etag"] {
        assert!(examples.contains(needle), "quick examples say {needle:?}: {examples}");
    }
    // M1: the member gets the file, not an output link that expires.
    let last = v["agent_hints"]["quick_examples"].as_array().unwrap().last().unwrap().as_str().unwrap();
    assert!(last.contains("get_task") && last.contains("download") && last.contains("hand back the file"), "{last}");
}

#[test]
fn failed_tasks_and_workflows_follow_runways_own_agent_guidance() {
    let (_, v) = load();
    let notes = v["agent_hints"]["safety_notes"].to_string();
    for needle in ["show_plans_and_credits", "estimate_cost", "confirm first", "task_failed", "instead of retrying blindly", "create_workflow", "run_workflow"] {
        assert!(notes.contains(needle), "safety notes say {needle:?}: {notes}");
    }
}

#[test]
fn agents_are_sent_to_the_live_tools_and_docs() {
    let (_, v) = load();
    // Tools and resources read from the live server (2026-12-17).
    let examples = v["agent_hints"]["quick_examples"].to_string();
    for needle in ["whoami", "show_plans_and_credits", "estimate_cost", "list_models", "get_model", "get_workflow_docs", "runway://docs/workflows/", "get_skill"] {
        assert!(examples.contains(needle), "quick examples say {needle:?}: {examples}");
    }
    // Not in the live tools/list: replaced by create_ad and *_agent_run.
    assert!(!v["agent_hints"].to_string().contains("generate_product_marketing_video"));
}

#[test]
fn the_catalog_line_stays_clear_of_generate_and_plumbing_tags() {
    let (_, v) = load();
    // ElevenLabs and integrations_suggest route on these fields (#22226 m1):
    // "generate" stays out of them.
    let hints = &v["agent_hints"];
    for (field, text) in [("summary", v["summary"].to_string()), ("summary_line", hints["summary_line"].to_string()), ("recommend_when", hints["recommend_when"].to_string()), ("tags", v["tags"].to_string()), ("capability_tags", hints["capability_tags"].to_string())] {
        assert!(!text.to_lowercase().contains("generate"), "{field}: {text}");
    }
    // Plumbing, not what a member asks for (#22226 m2).
    let tags = hints["capability_tags"].as_array().unwrap();
    for noisy in ["uploads", "credits"] {
        assert!(!tags.iter().any(|t| t == noisy), "{noisy} in {tags:?}");
    }
}

#[test]
fn setup_covers_workspaces_and_the_free_plan_screen() {
    let (_, v) = load();
    // In Runway's order: unverified app, sign-in and Allow access, then the
    // workspace picker, then the Free-plan screen. Disconnect drops every
    // profile, so another workspace gets its own profile (multi_profile).
    assert_eq!(v["profiles"]["multi_profile"], true);
    let steps = v["setup_steps"].as_array().unwrap();
    assert!(steps.len() <= 3, "{steps:?}");
    let text = v["setup_steps"].to_string();
    for needle in ["unverified app", "Allow access", "workspace", "add a profile", "Continue to your app"] {
        assert!(text.contains(needle), "setup says {needle:?}: {text}");
    }
}

#[test]
fn audio_and_finishing_prompts_find_it() {
    let (_, v) = load();
    let tags = |field: &Value| -> Vec<String> { field.as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_owned()).collect() };
    for field in [&v["tags"], &v["agent_hints"]["capability_tags"]] {
        let tags = tags(field);
        for want in ["audio", "music", "speech", "sound-effects", "upscale", "background-removal", "hdr", "workflows"] {
            assert!(tags.iter().any(|t| t == want), "{want} in {tags:?}");
        }
    }
    let summary = v["summary"].as_str().unwrap();
    assert!(summary.contains("audio"), "{summary}");
}

#[test]
fn every_alias_is_one_runway_documents() {
    let (_, v) = load();
    let aliases: Vec<&str> = v["aliases"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert!(aliases.contains(&"Gen-4.5"), "named in Runway's MCP help article: {aliases:?}");
    // runway-mcp-plugin's .cursor-plugin/plugin.json and
    // .grok-plugin/plugin.json name Aleph, and the live whoami lists aleph-2.
    assert!(aliases.contains(&"Aleph"), "named by Runway's own plugin: {aliases:?}");
}
