//! ElevenLabs (`dev.pill.elevenlabs`), as shipped under
//! `plugins/integrations/elevenlabs/` (`itm_01MAR3NPSAWJGMN39883T2HE58`,
//! Step 0 spec `waves/active` #74902).
//!
//! It was the `elevenlabs/cli` binary, whose macOS builds check TLS through
//! the system Keychain and so fail inside Pill's sandbox. The built-in is
//! now ElevenLabs's own hosted server, one address per data-residency
//! region: OAuth 2.1 with PKCE and Pill's Client ID Metadata Document (the
//! server registers no clients), billed in the member's credits. These
//! tests hold the manifest to that: the four addresses and the hosts each
//! signs in on, the scopes of each level, nothing of the CLI or its API key
//! left, metered renders kept to the render tools, and a task that wants a
//! voice, a sound or a transcript still finding it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{check_env_override, AuthFlow, CapabilityTier, IntegrationManifest, ReadOnlyEnforcement, RemoteMcpClientRegistration};
use serde_json::{json, Value};

const CIMD: &str = "https://pill.dev/oauth/client.json";
const REDIRECT: &str = "http://127.0.0.1:51180/";

/// Each region, its server's host and the host its sign-in page is on
/// (RFC 9728 and RFC 8414 metadata, read 2026-12-26).
const REGIONS: [(&str, &str, &str); 4] = [
    ("global", "api.elevenlabs.io", "elevenlabs.io"),
    ("eu", "api.eu.residency.elevenlabs.io", "eu.residency.elevenlabs.io"),
    ("in", "api.in.residency.elevenlabs.io", "in.residency.elevenlabs.io"),
    ("sg", "api.sg.residency.elevenlabs.io", "sg.residency.elevenlabs.io"),
];

const READS: [&str; 5] = ["user_read", "speech_history_read", "convai_read", "pronunciation_dictionaries_read", "ads_read"];
const WRITES: [&str; 7] = ["text_to_speech", "voice_generation", "image_video_generation", "flows", "convai_write", "pronunciation_dictionaries_write", "ads_write"];
/// Offered by the server, asked for at no level.
const NEVER_ASKED: [&str; 5] = ["webhooks_write", "workspace_members_read", "workspace_members_invite", "workspace_members_update", "group_members_manage"];

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/elevenlabs")
}

fn load() -> (IntegrationManifest, Value) {
    let text = std::fs::read_to_string(folder().join("pill-plugin.json")).expect("the manifest ships");
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("elevenlabs: {err}"));
    (manifest, serde_json::from_str(&text).unwrap())
}

fn audit() -> String {
    std::fs::read_to_string(folder().join("AUDIT.md")).expect("the audit ships")
}

fn region(name: &str) -> BTreeMap<String, String> {
    BTreeMap::from([("region".to_owned(), name.to_owned())])
}

fn joined(list: &Value) -> String {
    list.as_array().unwrap().iter().map(|item| item.as_str().unwrap()).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_manifest_validates_with_its_icon_and_round_trips() {
    let (m, _) = load();
    assert_eq!(m.check(Some(&folder()), true), Ok(()));
    assert_eq!((m.id.as_str(), m.name.as_str(), m.version.as_str()), ("dev.pill.elevenlabs", "ElevenLabs", "0.3.1"));
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&m).unwrap()).unwrap();
    assert_eq!(again, m, "what is read is what is written");
}

#[test]
fn it_is_elevenlabs_own_hosted_server() {
    let (_, v) = load();
    assert_eq!((v["category"].as_str(), v["subcategory"].as_str()), (Some("web_media_design"), Some("video_audio_images")));
    assert_eq!(v["tier"], "official_remote_mcp");
    assert_eq!(v["license"], "LicenseRef-Proprietary-Remote-MCP");
    assert_eq!(v["install"], json!({ "strategy": "remote_mcp", "no_auto_update": true }));
    assert_eq!(
        v["runtime"],
        json!({
            "mode": "remote_mcp",
            "remote_mcp_url": "https://{region.mcp}/v1/mcp",
            "os_support": ["macos", "linux", "windows"],
            "execution_locality": "hub_direct",
            "capability_tiers": ["read_only", "standard"]
        }),
        "nothing runs on a machine"
    );
    assert_eq!(v["profiles"], json!({ "multi_profile": true, "isolation": "oauth_token_set", "default_profile": "default" }));
}

#[test]
fn nothing_of_the_cli_or_its_key_is_left() {
    let (_, v) = load();
    for key in ["upstream_repo", "binary_name", "triggers", "triggers_policy", "triggers_none_reason"] {
        assert!(v.get(key).is_none(), "{key}");
    }
    for key in ["secrets", "test_args", "oauth"] {
        assert!(v["auth"].get(key).is_none(), "auth.{key}");
    }
    let text = v.to_string();
    for gone in ["ELEVENLABS_", "FERN_CLI", "xi-api-key", "sk_", "github.com/elevenlabs/cli", "@elevenlabs/cli", "settings/api-keys", "elevenlabs say", "--output"] {
        assert!(!text.contains(gone), "{gone}");
    }
}

#[test]
fn each_region_is_its_own_server_and_global_is_the_default() {
    let (m, v) = load();
    let fields = v["auth"]["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 1, "the region alone is asked");
    assert_eq!((fields[0]["name"].as_str(), fields[0]["type"].as_str(), fields[0]["default"].as_str()), (Some("region"), Some("select"), Some("global")));
    let options: Vec<(&str, &str)> = fields[0]["options"].as_array().unwrap().iter().map(|o| (o["value"].as_str().unwrap(), o["vars"]["mcp"].as_str().unwrap())).collect();
    assert_eq!(options, REGIONS.map(|(name, server, _)| (name, server)));
    assert_eq!(m.remote_mcp_url(None, &BTreeMap::new()).unwrap(), "https://api.elevenlabs.io/v1/mcp", "global by default");
    for (name, server, _) in REGIONS {
        assert_eq!(m.remote_mcp_url(None, &region(name)).unwrap(), format!("https://{server}/v1/mcp"), "{name}");
    }
    for bad in ["us", "evil.example.com"] {
        assert!(m.remote_mcp_url(None, &region(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn only_each_regions_own_hosts_are_reached() {
    let (m, _) = load();
    let mut want: Vec<&str> = REGIONS.iter().flat_map(|(_, server, sign_in)| [*server, *sign_in]).collect();
    // The global server's authorization server is a host of its own.
    want.push("api.us.elevenlabs.io");
    let mut have: Vec<&str> = m.permissions.network.iter().map(String::as_str).collect();
    want.sort_unstable();
    have.sort_unstable();
    assert_eq!(have, want);
}

#[test]
fn it_signs_in_as_pills_own_client_document() {
    let (m, v) = load();
    assert_eq!(m.auth.flows(), vec![AuthFlow::RemoteMcpOauth]);
    let oauth = &v["auth"]["remote_mcp_oauth"];
    assert_eq!((oauth["registration"].as_str(), oauth["cimd_url"].as_str(), oauth["redirect_uri"].as_str()), (Some("cimd"), Some(CIMD), Some(REDIRECT)));
    let client = m.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert_eq!((client.registration, client.redirect_uri.as_str(), client.cimd_url.as_deref()), (RemoteMcpClientRegistration::Cimd, REDIRECT, Some(CIMD)));
    assert!(client.client_secret.is_none(), "a public client: PKCE alone");
    // Its tokens are minted for a name, not an address: a built-in's alone.
    assert_eq!((client.token_audiences.as_slice(), client.allow_named_audiences), (&["elevenlabs-api".to_owned()][..], true));
    assert!(client.require_granted_scope);
    let mut own = v.clone();
    own["built_in"] = json!(false);
    let own = IntegrationManifest::from_value(own).unwrap();
    assert!(!own.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap().allow_named_audiences, "never a plugin of the owner's");
    let wrong = own.check(None, true).expect_err("refused");
    assert!(wrong.iter().any(|why| why.contains("elevenlabs-api") && why.contains("is not an https:// address")), "{wrong:#?}");
    // Of the two addresses the document lists, the manifest pins the
    // loopback one, so the member pastes it back.
    let steps = v["setup_steps"].to_string();
    for needle in ["Pick your region", "Authorize", "local address that does not load", "paste it back into Pill"] {
        assert!(steps.contains(needle), "setup says {needle:?}: {steps}");
    }
}

#[test]
fn read_only_asks_to_read_alone_and_no_level_administers() {
    let (m, v) = load();
    assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard]);
    let scopes = |tier| m.remote_mcp_oauth_scopes(None, tier);
    assert_eq!(scopes(CapabilityTier::ReadOnly).unwrap(), READS);
    assert_eq!(scopes(CapabilityTier::Standard).unwrap(), [&READS[..], &WRITES[..]].concat(), "Read-only's, and what makes and changes things");
    assert!(scopes(CapabilityTier::Admin).is_err(), "no admin level");
    assert!(READS.iter().all(|scope| scope.ends_with("_read")));
    let asked = v["auth"]["remote_mcp_oauth"]["scopes"].to_string();
    for never in NEVER_ASKED.iter().chain(&["offline_access"]) {
        assert!(!asked.contains(never), "{never}");
    }
    let spec = m.auth.remote_mcp_oauth.as_ref().expect("auth.remote_mcp_oauth");
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::OauthScopes);
    assert!(spec.require_granted_scope, "the token answer names what was granted");
}

#[test]
fn members_are_told_of_credits_data_and_the_move() {
    let (_, v) = load();
    assert!(v["setup_note"].as_str().unwrap().contains("credits"));
    let tips = v["tips"].as_array().unwrap();
    let tip = |title: &str| tips.iter().find(|t| t["title"] == title).unwrap_or_else(|| panic!("a tip {title:?}: {tips:?}"))["text"].as_str().unwrap();
    assert!(tip("Closed-source hosted server").contains("go to ElevenLabs"));
    assert!(tip("Uses your ElevenLabs credits").contains("spends credits"));
    assert!(tip("Read-only asks for read permissions alone").contains("refuses it any generation"));
    let moved = tip("Connected before this version");
    for needle in ["API key", "sign in again on the same profile", "delete that key in ElevenLabs", "new agent conversation"] {
        assert!(moved.contains(needle), "{needle}: {moved}");
    }
}

#[test]
fn agents_price_a_render_first_and_hand_back_the_file() {
    let (_, v) = load();
    let hints = &v["agent_hints"];
    let notes = joined(&hints["safety_notes"]);
    let metered: Vec<&str> = notes.lines().filter(|note| note.contains("media_render_")).collect();
    assert_eq!(metered.len(), 1, "one note, left out whole by a hub with no render tools");
    // A harness may cut an opening's instructions: a longer note pushes out
    // the server's own (Claude Code keeps 4,096 characters).
    assert!(metered[0].chars().count() <= 571, "{}", metered[0].chars().count());
    for needle in ["media_render_estimate", "media_render_start without command", "working_asset with parent_deliverable", "final_deliverable", "owner's Approve", "media_render_update", "actual_credits", "output_file_path", "duration_s", "batch_count per dub language", "media_type", "estimate_only", "live_quote", "never waiting"] {
        assert!(metered[0].contains(needle), "{needle}: {}", metered[0]);
    }
    // What does not say its kind is opened by a render of its own name alone.
    let (_, named) = metered[0].split_once("operation: exact tool name for ").expect("the note says what `operation` is");
    let named = named.split(';').next().unwrap();
    for needle in ["creative_run_flow_nodes", "creative_run_app", "unknown node_type in creative_generate_in_flow"] {
        assert!(named.contains(needle), "{needle}: {named}");
    }
    assert!(metered[0].trim() == metered[0] && !metered[0].contains('\n'), "one line: {}", metered[0]);
    for needle in [
        "leave this workspace for ElevenLabs",
        "Every generation spends credits",
        "Never retry a generation that is still running",
        "On a Read-only grant, only read",
        "elevenlabsusercontent.com expire about two hours",
        "eleven_v4 and eleven_v3",
        "eleven_flash_v2_5",
        "without that person's consent",
        "publishes at once",
        "cannot be taken back",
        "host the member didn't name",
        "Never run a command line the server returns",
        "Pill never asks for those permissions",
    ] {
        assert!(notes.contains(needle), "the safety notes say {needle:?}: {notes}");
    }
    let examples = joined(&hints["quick_examples"]);
    assert!(!examples.contains("media_render_"), "shown by a hub with no render tools too");
    for needle in ["[excited]", "[laughs]", "eleven_v3", "creative_generate_speech", "creative_generate_in_flow", "creative_transcribe_audio", "creative_design_voice", "creative_upload_flow_reference", "creative_get_flow_run_status"] {
        assert!(examples.contains(needle), "an example shows {needle}: {examples}");
    }
    let last = examples.lines().last().unwrap();
    assert!(last.contains("download") && last.contains("hand back the file"), "{last}");
}

#[test]
fn the_catalog_line_names_the_expressive_models_and_never_generate() {
    let (_, v) = load();
    let hints = &v["agent_hints"];
    let line = hints["summary_line"].as_str().unwrap();
    assert!(line.chars().count() <= 120 && line.contains("(hosted)") && line.contains("v4/v3") && line.contains("[audio tags]"), "{line}");
    let about = v["about"].as_str().unwrap();
    assert!(about.contains("v4") && about.contains("v3") && about.contains("Flows"), "{about}");
    assert!(v["aliases"].as_array().unwrap().iter().any(|a| a == "Eleven v4"));
    // No tool of the hosted server clones a voice, so none is promised.
    for field in [&v["aliases"], &v["about"], &hints["summary_line"], &hints["recommend_when"], &hints["capability_tags"]] {
        assert!(!field.to_string().to_lowercase().contains("clon"), "{field}");
    }
    // `integration_suggest` routes on these (#22226 m1).
    for field in ["summary_line", "recommend_when", "capability_tags"] {
        assert!(!hints[field].to_string().to_lowercase().contains("generate"), "{field}");
    }
}

#[test]
fn the_audit_records_what_was_checked() {
    let audit = audit();
    for (name, server, _) in REGIONS {
        assert!(audit.contains(&format!("https://{server}/v1/mcp")), "{name}");
    }
    for scope in READS.iter().chain(&WRITES).chain(&NEVER_ASKED) {
        assert!(audit.contains(&format!("`{scope}`")), "{scope}");
    }
    for needle in ["`iss` `https://api.us.elevenlabs.io`", "`aud` `elevenlabs-api`", "`require_granted_scope` is `true`", "`expires_in: 3600`", "stateless Streamable HTTP", "/v1/oauth/revoke"] {
        assert!(audit.contains(needle), "signed in: {needle}");
    }
    let open = audit.split("## Still to check").nth(1).unwrap();
    assert!(open.contains("`tools/list`") && open.contains("Read-only profile is refused a generation"), "{open}");
    for needle in [CIMD, REDIRECT, "client_id_metadata_document_supported", "native-tls", "elevenlabsusercontent.com", "media_render_estimate", "LicenseRef-Proprietary-Remote-MCP"] {
        assert!(audit.contains(needle), "{needle}");
    }
}

/// The CLI is gone, but the switch that keeps a Fern-built CLI off the
/// Keychain is still allowed, and only as written.
#[test]
fn the_credential_store_switch_is_allowed_only_as_written() {
    assert_eq!(check_env_override("FERN_CLI_CREDENTIAL_STORE", "file"), Ok(()));
    for value in ["keyring", "FILE", "os", "/tmp/creds"] {
        assert!(check_env_override("FERN_CLI_CREDENTIAL_STORE", value).is_err(), "{value:?}");
    }
    // The exception is that pair only, not the word `file` for any name.
    assert!(check_env_override("SOME_TOOL_STORE", "file").is_err());
}

/// The words a hub's `integration_suggest` matches a task against, and its
/// score, as `pill_hub::integrations::{Entry::words, fit}` work them out:
/// id, name, summary (else the agent summary line), the agent summary line,
/// tags, capability tags and program, lower case; each task word of three
/// letters or more found in them counts once, twice in the id or name.
fn fit(manifest: &Value, task: &str) -> usize {
    let hints = &manifest["agent_hints"];
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let list = |v: &Value| v.as_array().map(|a| a.iter().map(text).collect::<Vec<_>>()).unwrap_or_default();
    let summary = Some(text(&manifest["summary"])).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| text(&hints["summary_line"]));
    let mut all = vec![text(&manifest["id"]), text(&manifest["name"]), summary, text(&hints["summary_line"])];
    all.extend(list(&manifest["tags"]));
    all.extend(list(&hints["capability_tags"]));
    all.extend(manifest["binary_name"].as_str().map(str::to_owned));
    let words = all.join(" ").to_lowercase();
    let named = format!("{} {}", text(&manifest["id"]), text(&manifest["name"])).to_lowercase();
    task.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3).map(|w| if named.contains(w) { 2 } else { usize::from(words.contains(w)) }).sum()
}

#[test]
fn a_task_for_a_voice_a_sound_or_a_transcript_finds_it_first() {
    let root = folder().join("..");
    let catalog: Vec<Value> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|entry| std::fs::read_to_string(entry.unwrap().path().join("pill-plugin.json")).ok())
        .map(|text| serde_json::from_str(&text).unwrap())
        .collect();
    assert!(catalog.len() > 50, "the shipped catalog");
    for task in [
        "Record a voiceover for the launch video",
        "Make it whisper and laugh with expressive audio tags",
        // Runway also ships generate_sound_effect; SFX routes to ElevenLabs.
        "Make a rain SFX sound effect",
        "Dub this video into Spanish",
        "Transcribe the meeting recording with speaker labels",
        "Clone my voice for narration",
        "Remove background noise and isolate the voice",
        "Text to speech in French",
        "Narrate an audiobook chapter",
        "Change my voice in this recording",
        "Use elevenlabs to read this aloud",
        // FFmpeg also carries "subtitles" for burning/muxing; Scribe wins transcription.
        "Transcribe subtitles for this video",
    ] {
        let mut ranked: Vec<(usize, &str)> = catalog.iter().map(|m| (fit(m, task), m["id"].as_str().unwrap())).collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        assert_eq!(ranked[0].1, "dev.pill.elevenlabs", "{task}: {:?}", &ranked[..3]);
        assert!(ranked[0].0 > ranked[1].0, "{task}: first on its own, {:?}", &ranked[..3]);
    }
}
