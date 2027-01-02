//! Golden queries for `integration_suggest` (`itm_01M9WKKNX7P0R0GN04P6ZBS7FC`):
//! realistic tasks a member asks of an agent, ranked against the bundled
//! catalog (`pill/plugins/integrations`) exactly as the tool ranks them
//! ([`rank`]: whole words and their forms, stop words dropped, a name
//! weighing more than a tag, a tag more than a line and a line more than a
//! category; a task that says an integration's id or name offers it first,
//! its program or a short name only beside other words that fit; only
//! `agent_hints.exclude_terms` vetoes). A built-in an agent should
//! reach for is first; one it must never be offered for (Baku for video,
//! owner ruling 2026-12-15) is not offered at all; a word inside another
//! (`art` in `start`, `pay` in `display`) never counts, nor a common word
//! of an alias ("Compose", "STEP", "charts", "on-call", "Word").
//!
//! Run with `cargo test -p pill-hub --test integrations integrations_suggest::`.

use std::path::{Path, PathBuf};

use pill_hub::integrations::{
    agent_managed_node, agent_managed_node_marker, catalog_entry, catalog_note, fit, fit_words, fits_when, guidance, is_hidden_built_in, matches_query, not_for, rank, rank_offered, stem, task_words, Asked, Catalog, Entry, Words, CATEGORY_WEIGHT, FIT_LEAST, IDENTITY_BOOST, NAME_WEIGHT, SUGGEST_MOST, TAG_WEIGHT, TEXT_WEIGHT,
};
use pill_plugin::integration::{IntegrationManifest, EXCLUDE_TERMS_MOST, RECOMMEND_WHEN_MOST};
use serde_json::{json, Value};

fn plugins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

fn bundled() -> Catalog {
    let catalog = Catalog::load(&plugins());
    assert!(catalog.skipped().is_empty(), "every bundled integration reads: {:?}", catalog.skipped());
    assert!(catalog.len() >= 84, "the bundled catalog: {} entries", catalog.len());
    catalog
}

fn ids(catalog: &Catalog, task: &str) -> Vec<String> {
    rank(catalog, task).into_iter().map(|(_, e)| e.id.clone()).collect()
}

/// What agents are suggested ([`rank_offered`]) is [`rank`] without the
/// built-ins held back, which take no place in the cut: every golden task
/// is ranked as it was, and one a held-back integration was first for is
/// never given it.
#[test]
fn a_built_in_held_back_is_never_suggested_and_takes_no_place() {
    let catalog = bundled();
    let mut left_out = 0;
    for (task, _) in GOLDEN {
        let offered: Vec<String> = rank_offered(&catalog, task).into_iter().map(|(_, e)| e.id.clone()).collect();
        assert!(offered.len() <= SUGGEST_MOST && !offered.iter().any(|id| is_hidden_built_in(id)), "{task:?}: {offered:?}");
        let all = ids(&catalog, task);
        let kept: Vec<&String> = all.iter().filter(|id| !is_hidden_built_in(id)).collect();
        left_out += all.len() - kept.len();
        assert_eq!(offered.iter().take(kept.len()).collect::<Vec<_>>(), kept, "{task:?}: the rest keep their order, and more fill the places left");
    }
    assert!(left_out > 0, "some golden task names one held back");
}

/// A task, and the integrations any one of which should be first for it.
const GOLDEN: &[(&str, &[&str])] = &[
    ("render a 3D product scene", &["blender"]),
    ("trim video and extract audio track", &["ffmpeg"]),
    ("turn a mermaid architecture diagram into an editable sketch", &["excalidraw"]),
    ("check SEC 10-K financial filings", &["edgartools"]),
    ("manage Cloudflare DNS records and tunnels", &["cloudflare"]),
    ("query a local parquet file with SQL", &["duckdb"]),
    ("convert markdown report into a typeset PDF", &["typst", "pandoc"]),
    ("resize and batch convert PNG images to WebP", &["imagemagick"]),
    ("manage GitHub pull requests and CI checks", &["github"]),
    ("search Linear issues", &["linear"]),
    ("open a github pull request", &["github"]),
    ("list docker containers", &["docker"]),
    ("find recent papers on CRISPR gene therapy clinical trials", &["biomcp"]),
    ("download the reference genome assembly for E. coli", &["ncbi-datasets"]),
    ("get the AlphaFold structure of a protein", &["rcsb-pdb"]),
    ("sort and index a BAM file and compute coverage", &["samtools"]),
    ("make a scanned PDF searchable", &["ocrmypdf"]),
    ("merge three PDFs and rotate a page", &["qpdf"]),
    ("what changed between two versions of the contract PDF", &["diff-pdf"]),
    ("convert this markdown to a Word docx", &["pandoc"]),
    ("find a good sushi restaurant nearby that is open now", &["google-places"]),
    ("book me an uber to the airport", &["uber"]),
    ("how did I sleep last night, recovery and HRV", &["whoop"]),
    ("send a WhatsApp message to the family group", &["wacli"]),
    ("read my recent iMessage texts", &["imessage"]),
    ("search Slack for the launch decision", &["slack"]),
    ("add a task to my todo list due tomorrow", &["todoist"]),
    ("refund a customer payment and check subscription invoices", &["stripe"]),
    ("check the Shopify store orders and inventory", &["shopify"]),
    ("scan a container image for CVEs and vulnerabilities", &["trivy"]),
    ("audit open source licenses in the codebase", &["scancode-toolkit"]),
    ("deploy the Next.js app to Vercel and check logs", &["vercel"]),
    ("spin up a cheap VPS on Hetzner", &["hetzner-cloud"]),
    ("list S3 buckets and EC2 instances", &["aws"]),
    ("create a Neon database branch for a preview", &["neon"]),
    ("run Postgres migrations on Supabase", &["supabase"]),
    ("check uptime monitors and on-call incidents", &["better-stack"]),
    ("triage the top crash errors and stack traces", &["sentry"]),
    ("feature flag rollout and funnel analytics", &["posthog"]),
    ("get a password and TOTP code from my vault", &["bitwarden"]),
    ("read a KV secret from our HashiCorp Vault server", &["openbao"]),
    ("evaluate a Rego policy against a Kubernetes manifest", &["opa"]),
    ("plan and apply terraform infrastructure changes", &["opentofu"]),
    ("install a helm chart on the kubernetes cluster", &["helm"]),
    ("prove this theorem formally", &["lean4"]),
    ("fact check this claim with web sources and news", &["perplexity"]),
    ("case law search for court opinions on fair use", &["courtlistener"]),
    ("design a 3D printable bracket with clearance checks", &["openscad"]),
    ("parametric CAD part with FEM stress analysis, export STEP", &["freecad"]),
    ("scrape a public website and take a screenshot", &["agent-browser"]),
    ("log in to my bank dashboard in my own Chrome", &["your-browser"]),
    ("run end-to-end browser tests on the website", &["playwright"]),
    ("test my iOS app on a simulator", &["run-cloud"]),
    ("send a newsletter broadcast email from our domain", &["resend"]),
    ("sync my calendar events and contacts", &["vdirsyncer"]),
    ("create an invoice and record a bill in accounting", &["zoho-books"]),
    ("update the sales pipeline deals and leads", &["zoho-crm"]),
    ("reply to a customer support ticket", &["zoho-desk"]),
    ("write a confluence page", &["confluence"]),
    ("search my Obsidian vault notes", &["notesmd"]),
    ("add a Jira issue to the sprint", &["jira"]),
    ("download an open model from Hugging Face", &["huggingface"]),
    ("export a marimo notebook to HTML", &["marimo"]),
    ("render slides from a qmd notebook", &["quarto"]),
    ("update WordPress plugins and publish posts", &["wp-cli"]),
    ("run a GROQ query on our CMS content", &["sanity"]),
    ("link Figma components to their code", &["figma-code-connect"]),
    ("run API collection tests against REST endpoints", &["bruno"]),
    ("look at APM traces and monitors", &["datadog"]),
    ("which tailnet devices are online", &["tailscale"]),
    ("start an ECS instance on Aliyun", &["alibaba-cloud"]),
    ("scale the AKS cluster", &["azure"]),
    ("deploy machines on fly.io", &["flyctl"]),
    ("railway deploy logs", &["railway"]),
    ("netlify site deploy", &["netlify"]),
    ("firestore data and crashlytics crashes", &["firebase"]),
    ("planetscale deploy request", &["planetscale"]),
    ("gitlab merge request pipeline", &["gitlab"]),
    ("resize a droplet", &["digitalocean"]),
    ("upload a file to nextcloud", &["nextcloud-files"]),
    ("share a folder in WorkDrive", &["zoho-workdrive"]),
    ("find the signed lease PDF in my Dropbox", &["dropbox"]),
    ("make a Dropbox shared link for the photos folder", &["dropbox"]),
    ("summarize the launch plan in Dropbox Paper", &["dropbox"]),
    ("post in a Cliq channel", &["zoho-cliq"]),
    ("send an NDA for e-signature with HelloSign", &["dropbox-sign"]),
    ("remind the signer on a Dropbox Sign request", &["dropbox-sign"]),
    ("check my Zoho inbox email", &["zoho-mail"]),
    ("log timesheet hours on a milestone", &["zoho-projects"]),
    ("edit a notion database page", &["notion"]),
    ("convert an mp4 to a gif", &["ffmpeg"]),
    ("compress a large video file", &["ffmpeg"]),
    ("generate an SBOM for licenses and copyrights", &["scancode-toolkit"]),
    ("whiteboard flowchart", &["excalidraw"]),
    ("insider trades and 13F holdings", &["edgartools"]),
    ("s3 bucket", &["aws"]),
    ("ci pipeline failing on the pr", &["github", "gitlab"]),
    ("generate an AI marketing video from a prompt", &["replicate", "comfyui"]),
    ("generate an image from a text prompt", &["replicate", "comfyui"]),
    ("run a txt2img workflow on my ComfyUI server", &["comfyui"]),
    ("read my Gmail inbox and download an attachment", &["emails"]),
    ("reply to an email from my iCloud mail", &["emails"]),
    ("scale heroku dynos and check logs", &["heroku"]),
    ("make a short AI video of our product", &["replicate", "comfyui"]),
    ("upscale a photo with an AI model", &["replicate", "comfyui"]),
    ("is the new-checkout flag on in production in LaunchDarkly", &["launchdarkly"]),
    ("Statsig experiment pulse results for the onboarding test", &["statsig"]),
    ("GrowthBook experiment results and feature flags", &["growthbook"]),
    ("Mixpanel funnel conversion by country", &["mixpanel"]),
    ("Amplitude chart of weekly active users", &["amplitude"]),
    ("Pendo feature adoption and NPS this quarter", &["pendo"]),
    ("top customer feature requests on Canny", &["canny"]),
    ("Productboard roadmap features planned for next quarter", &["productboard"]),
    ("hunt for failed sign-ins in Microsoft Sentinel", &["microsoft-sentinel"]),
    ("run a KQL query over last week's security incidents", &["microsoft-sentinel"]),
    ("search our Splunk logs for failed logins in the last hour", &["splunk"]),
    ("run an SPL query over the firewall index", &["splunk"]),
    ("which SOC 2 tests are failing in Vanta", &["vanta"]),
    ("which SOC 2 controls still need evidence", &["vanta", "drata"]),
    ("which controls in Drata are not ready", &["drata"]),
    ("list the critical DefectDojo findings for our web product", &["defectdojo"]),
    ("which projects are exposed to CVE-2021-44228 in Dependency-Track", &["dependency-track"]),
    ("which of our SBOM components have known vulnerabilities", &["dependency-track"]),
    // Design, creative and 3D/CAD built-ins.
    ("run DRC on the KiCad board and export Gerbers for the fab", &["kicad"]),
    ("check the schematic for ERC errors and export a BOM", &["kicad"]),
    ("validate a GLB file and check its texture memory and draw calls", &["gltf-tools"]),
    ("compress a glTF model with meshopt for the web", &["gltf-tools"]),
    ("generate a STEP file from a CadQuery script", &["cadquery"]),
    ("preflight a print PDF: page boxes, bleed and embedded fonts", &["pdfcpu"]),
    ("read the layout and styles of this Figma frame so we can build it", &["figma"]),
    ("show the balance sheet and income statement from my plain text journal", &["hledger"]),
    ("check our Mercury bank balance and last month's transactions", &["mercury"]),
    ("which Ramp card expenses are missing receipts", &["ramp"]),
    ("read the total and per-word confidence from a receipt photo", &["tesseract-ocr"]),
    // INT-7A: software engineering, DevOps and SRE.
    ("why is the checkout pod crashlooping, show its logs and events", &["kubectl"]),
    ("who is on call in PagerDuty right now", &["pagerduty"]),
    ("list the open incidents in incident.io", &["incident-io"]),
    ("query Prometheus and Loki in Grafana for the error spike", &["grafana"]),
    ("lint this Postgres migration for table locks", &["squawk"]),
    ("lint workflow YAML for bad expressions and unknown action inputs", &["actionlint"]),
    ("test our Dockerfile and Terraform plan config files against policy", &["conftest"]),
    // Betterleaks: secrets in code, history, images and text.
    ("scan the repo for leaked API keys", &["betterleaks"]),
    ("find secrets in the git history", &["betterleaks"]),
    ("look for leaked credentials in a container image", &["betterleaks"]),
    ("verify whether a found token is live", &["betterleaks"]),
    ("check the codebase for hardcoded passwords", &["betterleaks"]),
    // INT-10: research, warehouse, marketplace, spend and e-invoicing.
    ("search our Dovetail interviews for what customers said about onboarding", &["dovetail"]),
    ("find user research interview highlights about pricing", &["dovetail"]),
    ("how many units of SKU ABC-123 are left in the ShipHero warehouse", &["shiphero"]),
    ("which warehouse orders are on hold", &["shiphero"]),
    ("which ASINs are suppressed in Amazon Seller Central", &["amazon-sp"]),
    ("FBA stockout risk for my Amazon listings", &["amazon-sp"]),
    ("Brex card expenses missing a receipt this month", &["brex"]),
    ("approve the pending reimbursements in Brex", &["brex"]),
    ("validate a ZUGFeRD invoice PDF", &["mustang"]),
    ("check an XRechnung e-invoice against EN 16931", &["mustang"]),
    // INT-6A: video and audio production (Review 2 #29119 Minor 4).
    ("remove the silences from this podcast", &["auto-editor"]),
    ("transcribe this interview offline", &["whisper-cpp"]),
    ("check the frame rate and color tags of master.mov", &["mediainfo"]),
    ("validate our OCIO config", &["opencolorio"]),
    ("list the clips in this .otio timeline", &["opentimelineio"]),
    ("render a terminal demo GIF from a tape", &["vhs"]),
    // CRM, asked for by name.
    ("which Pipedrive deals are stuck in negotiation", &["pipedrive"]),
    // Team work and company files on hosted servers.
    ("find my overdue tasks in Asana", &["asana"]),
    ("post a project status update in Asana", &["asana"]),
    ("search Box for the signed contract", &["box"]),
    ("summarise the documents in our Box folder", &["box"]),
    ("check Box for the latest contract documents", &["box"]),
    ("list Box folders shared with the legal team", &["box"]),
    ("post a status update on the outage", &["incident-io", "rootly", "pagerduty"]),
    ("update the Asana task about the outage", &["asana"]),
    ("update the ClickUp task about the outage", &["clickup"]),
    ("update the monday.com item about the outage", &["monday-com"]),
    // Customer support, asked for by name.
    ("summarize the urgent Zendesk tickets from this week", &["zendesk"]),
];

#[test]
fn each_golden_task_ranks_the_integration_it_needs_first() {
    let catalog = bundled();
    assert!(GOLDEN.len() >= 25);
    let mut missed = Vec::new();
    for (task, want) in GOLDEN {
        let ranked = rank(&catalog, task);
        assert!(ranked.len() <= SUGGEST_MOST, "{task}: {} suggested", ranked.len());
        let first = ranked.first().map(|(_, e)| e.id.as_str());
        if !first.is_some_and(|id| want.contains(&id)) {
            missed.push(format!("{task:?}: want {want:?}, ranked {:?}", ranked.iter().map(|(score, e)| (e.id.as_str(), *score)).collect::<Vec<_>>()));
        }
    }
    assert!(missed.is_empty(), "{} of {} golden tasks missed:\n{}", missed.len(), GOLDEN.len(), missed.join("\n"));
}

/// "Box" is a common word: a box of another kind never offers it, though
/// each task here says a word it is found by. Asana is found by "tasks", but
/// a member's own to-do stays Todoist's. The PDF checker once tagged a bare
/// `boxes`, which took Box's own name from it, so "search Box for the signed
/// contract" gave Box no credit for its name: it says `page-boxes` whole now.
/// Case is not read, so an exclusion that is also a request to Box ("search
/// box", "check box", "list box") is only ever excluded with its article.
/// Asana's `status-updates` tag never offers it for an incident, nor do the
/// updates of ClickUp and monday.com: those are the incident tools'.
#[test]
fn box_is_not_every_box_and_asana_is_not_every_task() {
    let catalog = bundled();
    for task in [
        "draw a bounding box around each document in the photo",
        "read the text box on this page and copy it",
        "preflight a print PDF: page boxes, bleed and embedded fonts",
        "make a box plot of the document counts",
        "read the trim box and bleed box of this PDF document",
        "add a search box to the documents page",
        "fix the comment box so it saves drafts",
        "put a check box next to each file name in the folder list",
        "add check boxes to the documents table",
        "add a box shadow to the folder card",
        "ship the documents in a cardboard box",
    ] {
        assert!(!ids(&catalog, task).iter().any(|id| id == "box"), "{task:?} offers Box: {:?}", ids(&catalog, task));
    }
    assert!(catalog.words("box").unwrap().identity.iter().any(|known| known.words == ["box"]), "Box names it");
    assert_eq!(ids(&catalog, "read the trim box and bleed box of this PDF document").first().map(String::as_str), Some("pdfcpu"));
    for task in ["post a status update on the outage", "post a project update on the incident", "add a project to the status page"] {
        for never in ["asana", "clickup", "monday-com"] {
            assert!(!ids(&catalog, task).iter().any(|id| id == never), "{task:?} offers {never}: {:?}", ids(&catalog, task));
        }
    }
    for task in ["create a task: renew passport", "add a task to my todo list due tomorrow"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("todoist"), "{task:?}: {:?}", ids(&catalog, task));
    }
}

/// Dropbox Paper is an alias, never the word "paper" alone, and searching is
/// no tag of Dropbox's: a research paper to search for or a sheet of paper
/// does not offer Dropbox.
#[test]
fn dropbox_is_never_offered_for_the_word_paper_alone() {
    let catalog = bundled();
    for task in ["search for papers on transformer attention", "print this on A4 paper", "summarize this research paper"] {
        assert!(!ids(&catalog, task).iter().any(|id| id == "dropbox"), "{task}: {:?}", ids(&catalog, task));
    }
}

/// whisper.cpp transcribes. Its `exclude_terms` are phrases (Review 2
/// #29119 Minor 3), so it is not offered for a request worded as one of
/// them, though each such request fits it otherwise; a voiceover or dubbing
/// track to transcribe still offers it (beside ElevenLabs, which is tagged
/// with both words).
#[test]
fn whisper_cpp_is_never_offered_to_make_a_voiceover_or_dub() {
    let catalog = bundled();
    for task in ["transcribe the voiceover track offline", "transcribe the dubbing session offline"] {
        assert!(ids(&catalog, task).iter().any(|id| id == "whisper-cpp"), "{task}: {:?}", ids(&catalog, task));
    }
    let words = catalog.words("whisper-cpp").expect("whisper-cpp is bundled");
    for phrase in [&["generate", "a", "voiceover"][..], &["create", "a", "voiceover"], &["make", "a", "voiceover"], &["dub", "into"], &["text", "to", "speech"]] {
        assert!(words.veto_whole.iter().any(|whole| whole == phrase), "whisper-cpp's exclude_terms veto {phrase:?} as written: {:?}", words.veto_whole);
    }
    let unvetoed = Words { veto: Default::default(), veto_whole: Vec::new(), ..words.clone() };
    for task in [
        "generate a voiceover for the podcast audio",
        "create a voiceover for the podcast audio",
        "make a voiceover for the podcast audio",
        "dub into Spanish with subtitles",
        "text to speech for the podcast intro",
    ] {
        let without = fit_words(&unvetoed, &Asked::new(task)).map_or(0, |fit| fit.score);
        assert!(without >= FIT_LEAST, "{task}: fits whisper-cpp without its veto ({without})");
        assert!(fit_words(words, &Asked::new(task)).is_none(), "{task}: vetoed");
        assert!(!ids(&catalog, task).iter().any(|id| id == "whisper-cpp"), "{task}: {:?}", ids(&catalog, task));
    }
}

/// Bruno's guidance once said where `bru run` works in a clause of its own
/// ("needs a collection's root folder ... in the member's terminal for now"),
/// whose everyday words offered it for any task with two of them (Review 2,
/// #44680 R-2). Such a caveat belongs in its safety notes, or in a clause
/// starting "Not" or "Never".
#[test]
fn bruno_is_never_offered_for_the_words_of_a_caveat() {
    let catalog = bundled();
    for task in ["zip this folder now", "what can Pill do now", "open the root folder in a terminal", "run this in my terminal now"] {
        assert!(!ids(&catalog, task).iter().any(|id| id == "bruno"), "{task}: {:?}", ids(&catalog, task));
    }
    let task = "run API collection tests against REST endpoints";
    assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("bruno"), "{task}");
}

/// Owner ruling (2026-12-15): Baku (Blender) is 3D modelling, scenes,
/// lighting and 3D renders only, never video. No video task offers it,
/// however it says "3D" or "render" (#15382) or "BA" (its program, #15643);
/// its own words never say video, and its `exclude_terms` veto it; it still
/// leads for 3D.
#[test]
fn baku_is_never_offered_for_video() {
    let catalog = bundled();
    let blender = catalog.get("blender").expect("blender is bundled");
    for task in [
        "generate an AI marketing video from a prompt",
        "create a promo video with AI",
        "edit a video clip and add music",
        "make an animation video",
        "transcode a video for the web",
        "trim the intro off this movie",
        "turn these clips into a short reel",
        "3d video",
        "create a 3D animated video",
        "make a 3D product video for Instagram",
        "make a 3d explainer video",
        "render the scene as an mp4",
        "render a short film",
        "render an animation of the logo",
        "render a turntable video of the model",
        "render a video of the product spinning",
        "animate a 3D logo",
        // #15643: video nouns, and its program "ba" said for something else.
        "make a 3D movie",
        "render a movie",
        "render a clip",
        "create a 3D clip for TikTok",
        "make a 3D trailer for the game",
        "make a 3D commercial",
        "render 3D footage of the product",
        "render a 3D reel",
        "render the scene as a clip",
        "edit the video for my BA thesis",
        "make a promo video for the BA programme",
        "make a 3D cartoon",
        "render a teaser for the launch",
        "export the 3D scene as a gif",
        "render the scene as a .mov",
        "render these 3D animations",
        // #15765 P1-1: how 3D-video tasks are usually worded.
        "render the 3D scene to mkv",
        "render a 3D scene as webm",
        "render 240 frames of the 3D scene at 24 fps",
        "render a keyframed camera move around the model",
        "render a 3D flythrough of the building",
        "render a 3D walkthrough of the apartment for the client",
        "render a 3D timelapse of the construction",
        "render a 3D cutscene for the game",
        "render a 3D title sequence",
        "render a 3D logo reveal for our brand",
        "render a 3D motion graphics sequence",
        "render a 360 turntable of the product",
        "render a 3D YouTube short",
        "render the 3D scene with motion blur at 60fps",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "blender"), "{task:?} offers Baku: {ranked:?}");
    }
    let words = blender.words();
    for word in ["video", "videos", "animation", "animated", "clip", "movie", "footage", "transcode", "film", "mp4"] {
        assert_eq!(words.weight(&stem(word)), 0, "Baku's words say {word:?}");
    }
    for word in ["video", "videos", "animation", "animate", "animated", "film", "movie", "clip", "footage", "reel", "commercial", "cartoon", "keyframe", "keyframed", "turntable", "timelapse", "cutscene"] {
        assert!(words.veto.contains(&stem(word)), "Baku's exclude_terms veto {word:?}: {:?}", words.veto);
    }
    for term in ["mp4", "mov", "gif", "mkv", "webm", "fps", "trailer", "teaser"] {
        assert!(words.veto_whole.iter().any(|whole| whole == &[term]), "Baku's exclude_terms veto {term:?} as written");
    }
    let hints = &blender.manifest.agent_hints;
    assert!(hints.exclude_terms.len() <= EXCLUDE_TERMS_MOST && hints.exclude_terms.iter().any(|t| t == "video"), "{:?}", hints.exclude_terms);
    // `animate` already keeps "animated" out: never one stem twice.
    let stems: std::collections::BTreeSet<String> = hints.exclude_terms.iter().filter(|t| !t.contains([' ', '-'])).map(|t| stem(t)).collect();
    assert_eq!(stems.len(), hints.exclude_terms.iter().filter(|t| !t.contains([' ', '-'])).count(), "{:?}", hints.exclude_terms);
    // A word that describes stills as often as video never vetoes.
    for term in ["intro", "short", "looping", "walk"] {
        assert!(!hints.exclude_terms.iter().any(|t| t == term), "{term:?} also describes a still");
    }
    assert!(!blender.manifest.aliases.iter().any(|a| a.eq_ignore_ascii_case("3d")), "no bare `3D` alias: {:?}", blender.manifest.aliases);
    let note = blender.recommend_when().expect("Baku says when to use it");
    assert!(note.contains("3D") && note.contains("Not for video, movie, clip, animation, film or MP4 (FFmpeg)") && !note.contains("parts"), "{note}");
    // A short exclude term is matched as written: "mov" never vetoes "move".
    assert_eq!(ids(&catalog, "move the camera closer in the 3D scene").first().map(String::as_str), Some("blender"));
    // Its program says "BA" but never names it past a veto; its id or name
    // does.
    let ba = catalog.words("blender").unwrap();
    assert!(ba.identity.iter().any(|known| known.words == ["ba"] && !known.strong), "{:?}", ba.identity);
    assert!(ba.identity.iter().any(|known| known.words == ["blender"] && known.strong) && ba.identity.iter().any(|known| known.words == ["baku"] && known.strong));
    let video = ids(&catalog, "generate an AI marketing video from a prompt");
    assert!(video.first().is_some_and(|id| id == "replicate" || id == "comfyui"), "AI video goes to Replicate or ComfyUI: {video:?}");
    for task in [
        "render a 3D product scene",
        "model a 3D scene with lighting and materials",
        "render a still of the 3D model with studio lighting",
        "3d rendering",
        "move the camera closer in the 3D scene",
    ] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("blender"), "{task}");
    }
}

/// #15765 P2-3: an exclude term ending in `er` is matched as written or
/// with an `s`, never by its stem: `trailer` never vetoes "trail", nor
/// `teaser` "teas". ImageMagick's own tasks say "clip" and "film" (clip
/// art, film scans): neither vetoes it.
#[test]
fn an_er_exclude_term_vetoes_only_as_written_and_imagemagick_keeps_clip_and_film() {
    let catalog = bundled();
    for task in ["render a 3D map of the hiking trail", "render 3D scenes of teas on a shelf"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("blender"), "{task:?}: {:?}", ids(&catalog, task));
    }
    for task in ["render a 3D trailer", "render 3D trailers for the game", "render a 3D teaser", "render 3D teasers for the launch"] {
        assert!(!ids(&catalog, task).iter().any(|id| id == "blender"), "{task:?} offers Baku: {:?}", ids(&catalog, task));
    }
    let blender = catalog.words("blender").unwrap();
    for word in ["trailer", "teaser"] {
        assert!(!blender.veto.contains(&stem(word)), "{word:?} is matched by its stem");
    }
    let imagemagick = &catalog.get("imagemagick").unwrap().manifest.agent_hints.exclude_terms;
    assert!(!imagemagick.iter().any(|t| t == "clip" || t == "film"), "{imagemagick:?}");
    for task in ["crop the clip art images to squares", "resize these scanned film photos to 1200px", "convert the film scans to JPEG", "add a film grain effect to these photos"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("imagemagick"), "{task:?}: {:?}", ids(&catalog, task));
    }
    for task in ["resize the clip to 720p", "crop the clip to 9:16"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("ffmpeg"), "{task:?}: {:?}", ids(&catalog, task));
    }
}

/// A bundled manifest (Todoist's) saying nothing but what this test says,
/// for word checks.
fn entry_of(id: &str, tags: &[&str], line: &str) -> Entry {
    let text = std::fs::read_to_string(plugins().join("integrations/todoist/pill-plugin.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(&text).unwrap();
    let object = manifest.as_object_mut().unwrap();
    for field in ["display_name", "aliases", "about", "subcategory", "binary_name"] {
        object.remove(field);
    }
    manifest["id"] = json!(format!("dev.pill.{id}"));
    manifest["name"] = json!(id);
    manifest["summary"] = json!(line);
    manifest["tags"] = json!(tags);
    manifest["category"] = json!("web_media_design");
    manifest["agent_hints"] = json!({ "summary_line": line, "capability_tags": tags, "recommend_when": line });
    let manifest = IntegrationManifest::from_value(manifest).unwrap_or_else(|why| panic!("{why}"));
    Entry { id: id.to_owned(), manifest, raw: Value::Null.into(), package_dir: None }
}

/// Whole words only: a short word inside a longer one never counts, so
/// "start a server" never finds an art tool, nor "display" a pay one.
#[test]
fn a_word_inside_another_never_counts() {
    let art = entry_of("gallery", &["art", "pay"], "Art prints and pay links.");
    assert_eq!(fit(&art, "start a server"), 0);
    assert_eq!(fit(&art, "display the dashboard"), 0);
    assert_eq!(fit(&art, "restart the payroll party"), 0, "`art` in `restart`, `pay` in `payroll`");
    assert!(fit(&art, "buy some art") > 0 && fit(&art, "pay the invoice") > 0);
    assert_eq!(stem("start"), "start");
    assert_ne!(stem("start"), stem("art"));
    // Nothing in the real catalog is offered for "start a server" by a
    // piece of a word: every hit is a whole word or its form.
    let catalog = bundled();
    for (_, entry) in rank(&catalog, "start a server") {
        let words = entry.words();
        assert!(words.weight(&stem("start")) > 0 || words.weight(&stem("server")) > 0, "{} offered for start a server", entry.id);
    }
}

/// Stop words never count; two-letter domain words do; plurals and forms
/// meet at one stem; a word that only looks plural ("news") and a
/// hyphenated one ("to-do", "e-mail") stay whole.
#[test]
fn task_words_drop_stop_words_and_keep_short_domain_terms() {
    let words: Vec<String> = task_words("Please help me make the 3D model for a PR with AI, S3 and the CI, using an app").collect();
    assert_eq!(words, ["3d", "model", "pr", "ai", "s3", "ci"]);
    assert!(task_words("the and for with from that this into your need want make use").next().is_none());
    for (a, b) in [
        ("diagrams", "diagram"),
        ("transcoding", "transcode"),
        ("invoices", "invoice"),
        ("trimming", "trim"),
        ("policies", "policy"),
        ("rendering", "render"),
        ("images", "image"),
        ("typesetting", "typeset"),
        ("cookies", "cookie"),
        ("movies", "movie"),
        ("calories", "calorie"),
        ("queries", "query"),
        ("modelling", "model"),
        ("modelling", "modeling"),
        ("installing", "install"),
        ("animated", "animate"),
        ("animating", "animate"),
    ] {
        assert_eq!(stem(a), stem(b), "{a} and {b}");
    }
    // No `-ion` rule: these are other words (#15643).
    for (a, b) in [("production", "product"), ("station", "stat"), ("connection", "connect"), ("edition", "edit"), ("reaction", "react")] {
        assert_ne!(stem(a), stem(b), "{a} and {b}");
    }
    assert_eq!(stem("billing"), "bill", "`ll` is never undoubled in a short word");
    assert_eq!(stem("news"), "news", "news is no plural of new");
    assert_eq!((stem("canvas").as_str(), stem("canvases").as_str(), stem("canva").as_str()), ("canvas", "canvas", "canva"), "a canvas is no plural of Canva");
    assert_eq!(task_words("the latest news").collect::<Vec<_>>(), ["latest", "news"]);
    assert_eq!(task_words("add milk to my to-do list").collect::<Vec<_>>(), ["milk", "todo", "list"]);
    assert_eq!(task_words("my to-dos and e-mail").collect::<Vec<_>>(), ["todos", "email"]);
    assert_eq!(task_words("create a task").collect::<Vec<_>>(), ["create", "task"], "`task` is a word Todoist is for");
    assert_eq!(task_words("who is on-call").collect::<Vec<_>>(), ["oncall"]);
    assert_eq!(task_words("who is on call this week").collect::<Vec<_>>(), ["oncall", "week"]);
    let catalog = bundled();
    for entry in catalog.iter() {
        assert_eq!(fit(entry, "the and for with from that this into your need want make use please"), 0, "{} fits stop words", entry.id);
    }
    assert_eq!(ids(&catalog, "s3").first().map(String::as_str), Some("aws"));
    assert_eq!(ids(&catalog, "3d rendering").first().map(String::as_str), Some("blender"), "`3d` is a word, and \"3D rendering\" a phrase");
}

/// A name weighs more than a tag, a tag more than what it says, what it
/// says more than its category, and each task word counts once, at its
/// best; a task that names it outright adds [`IDENTITY_BOOST`].
#[test]
fn names_outweigh_tags_and_tags_outweigh_lines_each_word_once() {
    let catalog = bundled();
    let blender = catalog.get("blender").unwrap();
    assert_eq!(fit(blender, "baku"), NAME_WEIGHT + IDENTITY_BOOST, "its name, said outright");
    assert_eq!(fit(blender, "blender"), NAME_WEIGHT + IDENTITY_BOOST, "its id, said outright");
    assert_eq!(fit(blender, "psychoscript"), TAG_WEIGHT, "a one-word alias weighs as a tag");
    assert_eq!(fit(blender, "lighting"), TAG_WEIGHT, "a tag");
    assert_eq!(fit(blender, "cameras"), TEXT_WEIGHT, "its recommend-when note");
    assert_eq!(fit(blender, "design"), CATEGORY_WEIGHT, "its category");
    // A tag is enough alone; a line or a category is not.
    const _: () = assert!(CATEGORY_WEIGHT < FIT_LEAST && TEXT_WEIGHT < FIT_LEAST && TAG_WEIGHT >= FIT_LEAST);
    assert_eq!(fit(blender, "cameras cameras camera"), TEXT_WEIGHT, "one word counts once");
    assert_eq!(fit(blender, "Blender lighting cameras"), NAME_WEIGHT + IDENTITY_BOOST + TAG_WEIGHT + TEXT_WEIGHT);
    let github = catalog.get("github").unwrap();
    assert_eq!(fit(github, "gh"), 0, "its program alone weighs nothing");
    assert_eq!(fit(github, "use gh to open a pr"), TAG_WEIGHT + IDENTITY_BOOST, "its program names it beside a tag");
    assert_eq!(fit(github, "zz"), 0);
    let words = |id: &str| catalog.words(id).unwrap_or_else(|| panic!("{id} is read"));
    assert!(matches_query(words("github"), "gh"), "a catalog query finds a program by its name");
    assert!(matches_query(words("github"), "pull requests") && matches_query(words("github"), "GitHub"));
    assert!(!catalog.iter().any(|e| matches_query(words(&e.id), "zzzqqq")));
    assert!(!catalog.iter().any(|e| matches_query(words(&e.id), "the")), "a query of stop words alone matches nothing");
    assert!(!catalog.iter().any(|e| matches_query(words(&e.id), "the and for")), "a query of stop words alone matches nothing");
}

/// A recommend-when clause that starts "Not" or "Never" is never matched
/// and never vetoes: only `agent_hints.exclude_terms` does, unless the task
/// says the integration's id or name.
#[test]
fn what_a_tool_is_not_for_is_never_matched_and_only_exclude_terms_veto() {
    let clauses: Vec<&str> = fits_when("Use for 3D scenes. Not for video (FFmpeg). Renders stills; never for CAD").collect();
    assert_eq!(clauses, ["Use for 3D scenes", "Renders stills"]);
    let nots: Vec<&str> = not_for("Use for 3D scenes. Not for video (FFmpeg). Renders stills; never for CAD").collect();
    assert_eq!(nots, ["Not for video (FFmpeg)", "never for CAD"]);
    let catalog = bundled();
    // Only an entry that sets exclude_terms vetoes anything.
    for entry in catalog.iter() {
        let words = catalog.words(&entry.id).unwrap();
        if entry.manifest.agent_hints.exclude_terms.is_empty() {
            assert!(words.veto.is_empty() && words.veto_whole.is_empty(), "{} vetoes with no exclude_terms: {:?}", entry.id, words.veto);
        }
        // Never a word its own tool claims (its category aside), but for one
        // common word of a many-word name ("Monday" of monday.com): never a
        // tag or a name alone, and the name in full still offers it.
        for word in &words.veto {
            let of_its_name = words.weight(word) == TEXT_WEIGHT && words.identity.iter().any(|known| known.strong && known.words.len() > 1 && known.words.iter().any(|w| stem(w) == *word));
            if of_its_name {
                let named = ids(&catalog, &entry.manifest.name);
                assert_eq!(named.first(), Some(&entry.id), "{}'s veto {word:?} hides it from its own name: {named:?}", entry.id);
            } else {
                assert!(words.weight(word) <= CATEGORY_WEIGHT, "{}'s veto {word:?} is its own word", entry.id);
            }
        }
    }
    // ImageMagick's shelf is `video_audio_images`, but its exclude_terms
    // say "video": no video task offers it.
    let imagemagick = catalog.words("imagemagick").unwrap();
    assert!(imagemagick.veto.contains(&stem("video")) && imagemagick.category.contains(&stem("video")), "{:?}", imagemagick.veto);
    for task in ["edit this video", "resize the frames of this video", "make a thumbnail from the movie", "crop the footage"] {
        assert!(!ids(&catalog, task).iter().any(|id| id == "imagemagick"), "{task:?}: {:?}", ids(&catalog, task));
    }
    // Named by its name, it is offered whatever its exclude_terms.
    assert!(ids(&catalog, "convert this video with ImageMagick").iter().any(|id| id == "imagemagick"));
    // FFmpeg's Not clause names Replicate and Blender, and vetoes nothing.
    let ffmpeg = catalog.words("ffmpeg").unwrap();
    assert!(ffmpeg.veto.is_empty());
    assert_eq!(ffmpeg.weight(&stem("blender")), 0, "FFmpeg's \"(Blender)\" is not its word");
    assert_ne!(ids(&catalog, "render a 3D scene in Blender").first().map(String::as_str), Some("ffmpeg"));
}

/// Every built-in says when to reach for it, in one line within the cap,
/// with at least two capability tags; a suggestion carries the whole of
/// it, and the catalog the note.
#[test]
fn every_built_in_carries_its_guidance_to_the_agent() {
    let catalog = bundled();
    for entry in catalog.iter() {
        let note = entry.recommend_when().unwrap_or_else(|| panic!("{} says nothing of when to use it", entry.id));
        assert!(note.chars().count() <= RECOMMEND_WHEN_MOST && !note.contains('\n'), "{}: {note}", entry.id);
        assert!(entry.manifest.agent_hints.capability_tags.len() >= 2, "{}", entry.id);
        let said = Value::Object(guidance(entry));
        assert_eq!(said["recommend_when"], json!(note), "{}", entry.id);
        assert_eq!(said["summary_line"], json!(entry.manifest.agent_hints.summary_line), "{}", entry.id);
        assert!(said["capability_tags"].as_array().is_some_and(|t| t.len() >= 2), "{}", entry.id);
        let listed = Value::Object(catalog_note(entry));
        assert_eq!(listed["recommend_when"], json!(note), "{}", entry.id);
        assert!(listed.get("quick_examples").is_none() && listed.get("safety_notes").is_none(), "the catalog stays compact");
    }
    let blender = Value::Object(guidance(catalog.get("blender").unwrap()));
    for field in ["display_name", "recommend_when", "summary_line", "capability_tags", "quick_examples", "safety_notes"] {
        assert!(blender.get(field).is_some(), "a suggestion of Baku says {field}: {blender}");
    }
    assert_eq!(blender["display_name"], "Blender");
}

/// Common words of aliases and display names never decide (#15382): a
/// many-word alias ("Docker Compose") counts only whole, and a one-word
/// mention in a note is no fit alone ([`FIT_LEAST`]).
#[test]
fn a_common_word_of_an_alias_never_offers_an_integration() {
    let catalog = bundled();
    for (task, never) in [
        ("compose an email to the team", "docker"),
        ("explain step by step how to fix my CI", "freecad"),
        ("how many steps did I walk today", "freecad"),
        ("make a chart of revenue by month", "helm"),
        ("schedule a call with the client tomorrow", "better-stack"),
        ("remind me to call mom tomorrow", "better-stack"),
        ("count the words in this essay", "pandoc"),
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == never), "{task:?} offers {never}: {ranked:?}");
    }
    for (task, not_first) in [("write my resume as a PDF", "diff-pdf"), ("compress a PDF", "diff-pdf"), ("deploy my website", "sanity")] {
        let ranked = ids(&catalog, task);
        assert_ne!(ranked.first().map(String::as_str), Some(not_first), "{task:?}: {ranked:?}");
    }
    // Whole, the alias still finds it.
    assert_eq!(ids(&catalog, "bring up the docker compose stack").first().map(String::as_str), Some("docker"));
    assert_eq!(ids(&catalog, "write my resume as a PDF").first().map(String::as_str), Some("typst"));
    assert_eq!(ids(&catalog, "who is on-call right now").first().map(String::as_str), Some("better-stack"));
}

/// A task that names an integration outright (its id, name or program)
/// offers it first, before any mix of common tags; one naming two offers
/// both; a one-word name another integration also claims names nothing.
#[test]
fn a_task_naming_an_integration_offers_it_first() {
    let catalog = bundled();
    for (task, first) in [
        ("export my data from Notion", "notion"),
        ("edit this video", "ffmpeg"),
        ("open a planetscale branch with pscale", "planetscale"),
        ("deploy with flyctl", "flyctl"),
        ("check the Better Stack heartbeats", "better-stack"),
        ("move this page from Confluence to Notion", "confluence"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    let both = ids(&catalog, "move this page from Confluence to Notion");
    assert!(both.iter().take(2).any(|id| id == "notion"), "{both:?}");
    // "emails" is Email's id, but Resend and Zoho Mail are tagged `email`
    // too: it names nothing outright.
    assert!(catalog.words("emails").unwrap().identity.iter().all(|known| known.words != ["emails"]), "{:?}", catalog.words("emails").unwrap().identity);
    assert!(catalog.words("notion").unwrap().identity.iter().any(|known| known.words == ["notion"] && known.strong));
    // Ties go to more of the task's words before the id.
    let ranked = rank(&catalog, "export my data from Notion");
    assert!(ranked[0].0 >= NAME_WEIGHT + IDENTITY_BOOST, "{ranked:?}");
}

/// Domain words a stop list once dropped ("news", "task", "to-do") count;
/// a catalog query of stop words alone finds nothing; a one-letter piece is
/// no query word.
#[test]
fn domain_words_count_and_stop_words_alone_find_nothing() {
    let catalog = bundled();
    for (task, first) in [
        ("what's the latest news on the Fed rate decision", "perplexity"),
        ("add buy milk to my to-do list", "todoist"),
        ("create a task: renew passport", "todoist"),
        ("use the session cookie from my browser", "your-browser"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    let words = |id: &str| catalog.words(id).unwrap();
    let found = |query: &str| catalog.iter().filter(|e| matches_query(words(&e.id), query)).map(|e| e.id.clone()).collect::<Vec<_>>();
    assert!(found("news").contains(&"perplexity".to_owned()) && found("news").len() < 10, "{:?}", found("news"));
    // "tasks" is a word of the projects_tasks shelf, so every built-in on it
    // (Jira, Linear, Canny, Productboard...) is found by its category and a
    // new one there never trips this: only the off-shelf hits, entries that
    // say or are tagged "task" themselves, are bounded.
    let tasks = found("tasks");
    let off_shelf: Vec<&String> = tasks.iter().filter(|id| catalog.get(id).unwrap().manifest.category.as_str() != "projects_tasks").collect();
    assert!(tasks.contains(&"todoist".to_owned()) && off_shelf.len() < 8, "{off_shelf:?} of {tasks:?}");
    assert!(found("to-do").contains(&"todoist".to_owned()) && found("to-do").len() < 10, "{:?}", found("to-do"));
    assert!(found("3D modelling").contains(&"blender".to_owned()), "{:?}", found("3D modelling"));
    assert_eq!(found("pscale"), ["planetscale"], "a program found by its own name, stemmed or not");
    assert!(found("owner's email").contains(&"emails".to_owned()), "{:?}", found("owner's email"));
    assert!(found("e-mail").contains(&"emails".to_owned()), "{:?}", found("e-mail"));
    assert!(found("the").is_empty() && found("what is it").is_empty());
    // Every entry's words, read once with the catalog, are its own.
    for entry in catalog.iter() {
        assert_eq!(words(&entry.id).tagged, entry.words().tagged, "{}", entry.id);
    }
}

/// `itm_01MA5PGHSATTR9TJZW93CQ7QBC`: a generic to-do is Todoist's, which
/// runs on any machine. Apple Reminders, Mac-only, is first where the task
/// names it, or says reminders or the Mac without a to-do word; never by
/// "to-do", "task" or "list" alone. A to-do in Reminders keeps it in the top
/// two (Todoist keeps its `reminders` tag), and no to-do word vetoes it.
#[test]
fn a_generic_todo_is_todoist_and_mac_reminders_are_apple_reminders() {
    let catalog = bundled();
    for (task, first) in [
        ("add a task to my todo list due tomorrow", "todoist"),
        ("add buy milk to my to-do list", "todoist"),
        ("add a to-do: fix the issue with the printer", "todoist"),
        ("what's overdue in my Reminders on this Mac", "apple-reminders"),
        ("add milk to my Apple Reminders", "apple-reminders"),
        ("show my overdue reminders", "apple-reminders"),
        ("check my Apple Reminders to-do list", "apple-reminders"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    for task in ["add a to-do in Reminders", "add a to-do to Reminders on my Mac"] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().take(2).any(|id| id == "apple-reminders"), "{task:?}: {ranked:?}");
    }
    let words = catalog.words("apple-reminders").unwrap();
    assert!(["todo", "todos", "task", "tasks"].iter().all(|w| !words.tagged.contains(&stem(w))), "{:?}", words.tagged);
    // No to-do word vetoes it, by stem or as a whole term.
    let todo = ["todo", "to-do", "todos", "to-dos", "task", "tasks"];
    assert!(todo.iter().all(|w| !words.veto.contains(&stem(w))), "{:?}", words.veto);
    assert!(!words.veto_whole.iter().any(|term| todo.contains(&term.join("-").as_str()) || todo.contains(&term.concat().as_str())), "{:?}", words.veto_whole);
    let reminders = catalog.get("apple-reminders").unwrap();
    for task in ["add a to-do to my reminders", "add a task to my reminders", "my todo reminders", "tasks in my reminders"] {
        assert!(fit(reminders, task) > 0, "{task:?} vetoes Apple Reminders");
    }
}

/// `itm_01MA6MN38D3CD173R57S2QTQQ1`: a generic mailbox task is Email's
/// (any IMAP account); Fastmail is first where the task names it. Fastmail's
/// note once said "check calendars", so "check my inbox" weighed it 5 to
/// Email's 3: its note never says "check". Email once tagged `fastmail`,
/// which took Fastmail's own name from it, so Calendar & Contacts led
/// "check my Fastmail calendar": only Fastmail claims "fastmail". Resend,
/// send-only, once said "check delivery status" and led "check my email":
/// it says "read" now. "check my inbox for the invoice from Acme" ties Email
/// and Fastmail at 3 (`inbox`) and goes to Email by the id tie-break, not by
/// a weight of its own.
#[test]
fn a_generic_inbox_is_emails_and_fastmail_is_fastmail() {
    let catalog = bundled();
    for (task, first) in [
        ("check my inbox for the invoice from Acme", "emails"),
        ("check my email", "emails"),
        ("search my Fastmail inbox for the invoice from Acme", "fastmail"),
        ("check my Fastmail calendar for tomorrow", "fastmail"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    assert_eq!(catalog.words("fastmail").unwrap().weight(&stem("check")), 0, "Fastmail weighs \"check\"");
    assert!(catalog.words("fastmail").unwrap().identity.iter().any(|known| known.words == ["fastmail"] && known.strong), "Fastmail names it");
}

/// `itm_01MA99HTR04P1KB24S3N6P4EHA`: mail is Email's, a calendar or contacts
/// Calendar & Contacts', and sending stats Resend's. Calendar & Contacts'
/// note says "to check schedules" (2) and its `mail_calendar` shelf says
/// "mail" (1): a shelf word adds to a fit, never makes one, so "check my
/// mail" never offers it; and it is tagged no bare `icloud`, so "check my
/// iCloud mail" is Email's ("iCloud Mail", whole) by weight, not by a
/// tie-break. Resend says "delivery status", "broadcast stats" and
/// "sending reputation" whole, so a bare "check" of them is Resend's, and
/// "check my inbox" or "check my email" never is.
#[test]
fn mail_is_emails_calendars_are_vdirsyncers_and_sending_stats_are_resends() {
    let catalog = bundled();
    for (task, first) in [
        ("check my mail", "emails"),
        ("check my iCloud mail", "emails"),
        ("check my inbox", "emails"),
        ("check my email", "emails"),
        ("check my calendar for tomorrow", "vdirsyncer"),
        ("check my contacts for Sam's number", "vdirsyncer"),
        ("check my iCloud calendar for tomorrow", "vdirsyncer"),
        ("check delivery status", "resend"),
        ("check my broadcast stats", "resend"),
        ("check my sending reputation", "resend"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    let vdirsyncer = catalog.get("vdirsyncer").unwrap();
    assert_eq!(fit(vdirsyncer, "check my mail"), TEXT_WEIGHT + CATEGORY_WEIGHT, "\"check\" of its note and \"mail\" of its shelf");
    assert!(!ids(&catalog, "check my mail").iter().any(|id| id == "vdirsyncer"), "a shelf word never makes a fit: {:?}", ids(&catalog, "check my mail"));
    assert!(fit(vdirsyncer, "check my iCloud mail") < fit(catalog.get("emails").unwrap(), "check my iCloud mail"));
    for task in ["check my inbox", "check my email"] {
        assert_ne!(ids(&catalog, task).first().map(String::as_str), Some("resend"), "{task:?}");
    }
}

/// Microsoft 365 is offered first by its apps' names, and never by the
/// everyday words those names hold ("to-do", "teams", "note", "planner"):
/// a to-do is Todoist's, a team's wiki Confluence's, and plain mail and
/// calendars stay where they were.
#[test]
fn microsoft_365_is_offered_by_its_apps_names_never_by_everyday_words() {
    let catalog = bundled();
    let mut missed = Vec::new();
    for task in [
        "find the budget workbook in my OneDrive",
        "look up the onboarding policy in SharePoint",
        "post an update in the Microsoft Teams channel",
        "look it up in my OneNote",
        "check my Microsoft 365 calendar for tomorrow",
        "add it to my Microsoft To Do",
        "open my Microsoft Planner board",
    ] {
        let ranked = ids(&catalog, task);
        if ranked.first().map(String::as_str) != Some("microsoft-365") {
            missed.push(format!("{task:?}: want it first, ranked {ranked:?}"));
        }
    }
    // Beside another tool's own words, still offered.
    let travel = ids(&catalog, "search our SharePoint site for the travel policy");
    if !travel.iter().any(|id| id == "microsoft-365") {
        missed.push(format!("a SharePoint search about travel: want it offered, ranked {travel:?}"));
    }
    for task in ["add a to-do: fix the issue with the printer", "write up meeting notes on the team wiki", "take a note of this", "plan the team meeting", "check my inbox", "check my calendar for tomorrow", "chat with the team"] {
        let ranked = ids(&catalog, task);
        if ranked.first().map(String::as_str) == Some("microsoft-365") {
            missed.push(format!("{task:?}: never it first, ranked {ranked:?}"));
        }
    }
    assert!(missed.is_empty(), "{} missed:\n{}", missed.len(), missed.join("\n"));
}

/// A demonym or language in `-ese` is its own stem, never its country's
/// ("Japanese" is no "Japan") nor a piece of another word ("Chinese" is no
/// "chin"); its plural in `-eses` meets it.
#[test]
fn an_ese_word_is_its_own_stem() {
    for (word, own) in [("japanese", "japanese"), ("taiwanese", "taiwanese"), ("chinese", "chinese"), ("portuguese", "portuguese"), ("cheeses", "cheese")] {
        assert_eq!(stem(word), own, "{word}");
    }
    assert_ne!(stem("japanese"), stem("japan"));
    assert_ne!(stem("taiwanese"), stem("taiwan"));
    assert_eq!(stem("cheese"), stem("cheeses"));
}

/// #15643 P1-2: what a note says it is not for never vetoes, so a tool's
/// core tasks still offer it, whatever shared verbs, everyday nouns or
/// neighbour names its Not clause holds. Each is first, or offered where
/// another tool is as fit (the task names AWS or Azure; an AI tool beside a
/// plain media one).
#[test]
fn core_tasks_offer_their_tool_whatever_its_not_clause_says() {
    let catalog = bundled();
    const FIRST: &[(&str, &[&str])] = &[
        ("trim the footage to 10 seconds", &["ffmpeg"]),
        ("concatenate the drone footage clips", &["ffmpeg"]),
        ("cut the opening scene out of this video", &["ffmpeg"]),
        ("resize the AI-generated images to 512px", &["imagemagick"]),
        ("find recent research papers on LLM agents", &["perplexity"]),
        ("run end-to-end browser tests on the agent dashboard", &["playwright"]),
        ("test that the user stays logged in after signup", &["playwright"]),
        ("merge these three markdown files into one Word document", &["pandoc"]),
        ("write up meeting notes on the team wiki", &["confluence"]),
        ("add a to-do: fix the issue with the printer", &["todoist"]),
        ("upgrade the kubernetes release to a new image tag", &["helm"]),
        ("process pending orders in my online store", &["shopify"]),
        ("query the parquet files hosted on S3 with SQL", &["duckdb"]),
        ("compute coverage across the genome from a BAM file", &["samtools"]),
        ("AlphaFold structure of the protein encoded by gene BRCA1", &["rcsb-pdb"]),
        ("query the top crash errors", &["sentry"]),
        ("help me understand crashes better", &["sentry"]),
        ("use AI to edit this photo and remove the background", &["replicate"]),
        ("pull the CI pipeline status for our merge request", &["gitlab"]),
        ("let customers buy a subscription on my site", &["stripe"]),
        ("typeset my 5000-word essay as a PDF", &["typst", "pandoc"]),
    ];
    let mut missed = Vec::new();
    for (task, want) in FIRST {
        let ranked = ids(&catalog, task);
        if !ranked.first().is_some_and(|id| want.contains(&id.as_str())) {
            missed.push(format!("{task:?}: want {want:?} first, ranked {ranked:?}"));
        }
    }
    // Named outright, the cloud goes first; OpenTofu is still offered.
    // ElevenLabs Scribe (Batch 76w) also matches "subtitles" + "video" + "AI";
    // FFmpeg must still rank in the top 2 (never vetoed by its Not clause).
    {
        let task = "add subtitles to the AI-generated video";
        let ranked = ids(&catalog, task);
        if !ranked.iter().take(2).any(|id| id == "ffmpeg") {
            missed.push(format!("{task:?}: want \"ffmpeg\" in the top 2, ranked {ranked:?}"));
        }
    }
    for (task, want) in [("plan and apply terraform for our AWS VPC", "opentofu"), ("write terraform for an Azure resource group", "opentofu")] {
        let ranked = ids(&catalog, task);
        if !ranked.iter().take(3).any(|id| id == want) {
            missed.push(format!("{task:?}: want {want:?} in the top 3, ranked {ranked:?}"));
        }
    }
    assert!(missed.is_empty(), "{} core tasks missed:\n{}", missed.len(), missed.join("\n"));
}

/// #15643 P2-1: a program name or a name of three letters or fewer is an
/// everyday word as often as not ("tofu", "pup", "bao", "AZ", "bw", "TD",
/// "CF"): alone it offers nothing, and it names its integration only beside
/// [`FIT_LEAST`] of other words. A catalog query still finds a program.
#[test]
fn a_program_or_short_name_alone_never_offers_an_integration() {
    let catalog = bundled();
    for (task, never) in [
        ("how many calories in 100g of tofu", "opentofu"),
        ("find a vet for my pup", "datadog"),
        ("find a good bao place nearby", "openbao"),
        ("find a restaurant in Phoenix, AZ", "azure"),
        ("convert this photo to bw", "bitwarden"),
        ("check my TD bank balance", "todoist"),
        ("find clinical trials for CF patients", "cloudflare"),
        ("send the file to Sam", "samtools"),
        // #15765 P2-2: its own short word never counts toward the rest.
        ("call Opa for his birthday", "opa"),
        ("visit Opa in Hamburg next weekend", "opa"),
        ("test my pup for allergies", "datadog"),
        ("find cloud storage for photos of my pup", "datadog"),
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == never), "{task:?} offers {never}: {ranked:?}");
    }
    // Said alone, a short name weighs only its own tag, with no boost; it
    // still leads where the task is about it.
    let score = |task: &str, id: &str| rank(&catalog, task).into_iter().find(|(_, e)| e.id == id).map(|(score, _)| score);
    assert_eq!(score("aws", "aws"), Some(TAG_WEIGHT), "\"aws\" alone: {:?}", ids(&catalog, "aws"));
    assert!(score("how much does AWS cost", "aws").is_some_and(|s| s < IDENTITY_BOOST), "{:?}", rank(&catalog, "how much does AWS cost").iter().map(|(s, e)| (*s, &e.id)).collect::<Vec<_>>());
    assert_eq!(ids(&catalog, "how much does AWS cost").first().map(String::as_str), Some("aws"));
    let opa = catalog.get("opa").unwrap();
    assert!(!opa.manifest.aliases.iter().any(|a| a.eq_ignore_ascii_case("opa")), "the identity already finds \"opa\": {:?}", opa.manifest.aliases);
    assert_eq!(catalog.words("opa").unwrap().weight(&stem("opa")), 0, "OPA's own words say \"opa\"");
    for (task, first) in [("find a good bao place nearby", "google-places"), ("find a restaurant in Phoenix, AZ", "google-places"), ("convert this photo to bw", "imagemagick"), ("find clinical trials for CF patients", "biomcp")] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some(first), "{task:?}");
    }
    // Beside words that fit, the program still names it.
    for (task, first) in [("use gh to open a pr", "github"), ("run tofu plan on the terraform", "opentofu"), ("open a planetscale branch with pscale", "planetscale")] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some(first), "{task:?}");
    }
    let words = |id: &str| catalog.words(id).unwrap();
    for (id, program) in [("opentofu", "tofu"), ("openbao", "bao"), ("azure", "az"), ("bitwarden", "bw"), ("cloudflare", "cf"), ("github", "gh")] {
        let own = words(id);
        assert!(own.weight(&stem(program)) < FIT_LEAST, "{id}'s program {program:?} is no fit alone");
        assert!(own.identity.iter().all(|known| known.words != [program] || !known.strong), "{id}: {:?}", own.identity);
        assert!(matches_query(own, program), "a catalog query finds {id} by {program:?}");
    }
    assert!(words("aws").identity.iter().any(|known| known.words == ["aws"] && !known.strong), "a three-letter name is no name alone");
}

/// #15765 P2-1: a spaced "log in" is joined only before "to", "as",
/// "with", "using" or "and" (#15870 N3), and "logged in" never: "the nginx
/// log in the pod" is a log, no sign-in.
#[test]
fn a_log_in_a_place_is_no_sign_in() {
    let catalog = bundled();
    for task in [
        "grep the nginx log in the pod",
        "tail the app log in the server",
        "look for timeouts in the log in staging",
        "where are failed requests logged in production",
        "check the error log in the container",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "bitwarden" || id == "your-browser"), "{task:?} reads as a sign-in: {ranked:?}");
    }
    // A log in a container is read where the container runs: Docker or
    // Kubernetes, either one, never a sign-in.
    assert!(ids(&catalog, "check the error log in the container").iter().any(|id| id == "docker" || id == "kubectl"), "{:?}", ids(&catalog, "check the error log in the container"));
    assert_eq!(ids(&catalog, "where are failed requests logged in production").first().map(String::as_str), Some("better-stack"));
    for (task, first) in [("test that the user stays logged in after signup", "playwright"), ("log in to my bank dashboard in my own Chrome", "your-browser")] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some(first), "{task:?}: {:?}", ids(&catalog, task));
    }
}

/// #15643 P2-2: a many-word id, name or tag counts as a tag only whole
/// ("Run Cloud", "Better Stack", "Open Policy Agent", "fact-check"); its
/// words alone are only text, so "cloud", "better" and "check" decide
/// nothing.
#[test]
fn a_many_word_name_or_tag_counts_only_whole() {
    let catalog = bundled();
    for (task, not_first) in [
        ("which cloud provider is cheapest", "run-cloud"),
        ("back up my photos to the cloud", "run-cloud"),
        ("which laptop is better", "better-stack"),
        ("check my inbox for the invoice from Acme", "courtlistener"),
        ("send the file to Sam", "samtools"),
    ] {
        let ranked = ids(&catalog, task);
        assert_ne!(ranked.first().map(String::as_str), Some(not_first), "{task:?}: {ranked:?}");
    }
    assert!(!ids(&catalog, "which laptop is better").iter().any(|id| id == "better-stack"));
    assert_eq!(ids(&catalog, "check my inbox for the invoice from Acme").first().map(String::as_str), Some("emails"));
    let words = |id: &str| catalog.words(id).unwrap();
    // How it runs ("(read-only)", "(hosted)") is no word of what it does:
    // EUR-Lex says "read" only there, Fathom also says "read transcripts".
    // A catalog query still finds each by it.
    assert_eq!(words("eur-lex").weight(&stem("read")), 0);
    assert_eq!(words("fathom").weight(&stem("read")), TEXT_WEIGHT);
    assert_eq!(words("courtlistener").weight(&stem("hosted")), 0);
    for (id, query) in [("courtlistener", "hosted"), ("govinfo", "mcp"), ("eur-lex", "read-only")] {
        assert!(matches_query(words(id), query), "{query:?} finds no {id}");
    }
    for (id, word) in [("run-cloud", "cloud"), ("better-stack", "better"), ("opa", "open"), ("opa", "agent"), ("figma-code-connect", "code"), ("figma-code-connect", "connect"), ("perplexity", "check"), ("courtlistener", "check")] {
        assert!(words(id).weight(&stem(word)) <= TEXT_WEIGHT, "{id} weighs {word:?} as a name or tag");
    }
    // Whole, each still finds it.
    for (task, first) in [("test my iOS app on Run Cloud", "run-cloud"), ("check the Better Stack heartbeats", "better-stack"), ("fact-check this claim", "perplexity")] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some(first), "{task:?}");
    }
}

/// #15643 P2-3: no `-ion` stem, so "production" is no "product" and
/// "station" no "stat" (OpenTofu's `terraform-state`).
#[test]
fn no_ion_stem_joins_unrelated_words() {
    let catalog = bundled();
    for (task, never) in [("check the production logs", "shopify"), ("find the nearest train station", "opentofu")] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == never), "{task:?} offers {never}: {ranked:?}");
    }
}

/// Phrases are matched on a task's words as written, short ones included,
/// so "10-K", "Form 4", "R Markdown", "Lean 4", "Entra ID" and "HF Hub"
/// score; "on call" reads as "on-call".
#[test]
fn short_phrases_score_whole() {
    let catalog = bundled();
    for (task, first) in [
        ("pull the latest 10-K for Apple", "edgartools"),
        ("show the Form 4 filings", "edgartools"),
        ("knit this R Markdown", "quarto"),
        ("check this proof in Lean 4", "lean4"),
        ("list the Entra ID groups", "azure"),
        ("push the weights to the HF Hub", "huggingface"),
        ("who is on call this week", "better-stack"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
}

/// #15870 N1: a many-word exclude term vetoes word by word as written, its
/// last word also in its plural or singular ("YouTube Shorts", "frame
/// rates", "title sequences", "logo reveals", "motion graphic"), never by
/// another form of a word: "walking through" a doorway is no
/// "walk-through", nor a character who "walks through" one (#17826 P2-2).
#[test]
fn a_many_word_exclude_term_vetoes_in_its_plural_or_singular() {
    let catalog = bundled();
    for task in [
        "render a 3D scene for youtube shorts",
        "render a 3D intro for YouTube Shorts",
        "set the frame rates for the 3D render",
        "render the 3D title sequences",
        "render 3D logo reveals",
        "render a 3D motion graphic for the launch",
        "render 3D time-lapses of the build",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "blender"), "{task:?} offers Baku: {ranked:?}");
    }
    for task in [
        "render a still of a 3D character walking through a doorway",
        "model a 3D bird flying through clouds and render a still",
        "render a still of a 3D character who walks through a doorway",
        "render a still of a 3D scene where a robot walks through a forest",
        "model a 3D knight that walks through a castle gate and render a still",
    ] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("blender"), "{task:?}: {:?}", ids(&catalog, task));
    }
}

/// #15870 N2: `fps` vetoes only right after a number, glued or spaced
/// ("24fps", "29.97fps", "60 fps"), so an FPS game's 3D models and stills
/// still go to Baku; `framerate` vetoes as one word, and no frame rate is
/// listed number by number.
#[test]
fn fps_vetoes_only_after_a_number() {
    let catalog = bundled();
    for task in [
        "render the 3D scene at 25fps",
        "render the 3D scene at 50fps",
        "render 3D frames at 48fps",
        "render the 3D scene at 29.97fps",
        "render the 3D scene at 24 fps",
        "render the 3D scene at 60 fps",
        "render the 3D scene at 30fps",
        "render the 3D scene at 120fps",
        "render the 3D scene at a higher framerate",
        "render 3D scenes at different framerates",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "blender"), "{task:?} offers Baku: {ranked:?}");
    }
    for task in ["model a 3D rifle for my FPS game and render a still", "create 3D assets for an FPS game"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("blender"), "{task:?}: {:?}", ids(&catalog, task));
    }
    let hints = &catalog.get("blender").unwrap().manifest.agent_hints;
    assert!(hints.exclude_terms.iter().any(|t| t == "fps") && hints.exclude_terms.iter().any(|t| t == "framerate"), "{:?}", hints.exclude_terms);
    let numbered = |t: &String| t.strip_suffix("fps").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    assert!(!hints.exclude_terms.iter().any(numbered), "no frame rate listed number by number: {:?}", hints.exclude_terms);
}

/// #15870 N3: "log in as", "log in with", "log in using" and "log in and"
/// are a sign-in, as "log in to" is.
#[test]
fn log_in_as_with_using_and_is_a_sign_in() {
    let catalog = bundled();
    for task in [
        "log in as admin on the staging site",
        "log in with my Google account on the vendor portal",
        "log in using my work account and download the invoice",
        "log in and download last month's statement from the website",
    ] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().take(3).any(|id| id == "your-browser" || id == "agent-browser" || id == "playwright"), "{task:?} offers no browser: {ranked:?}");
    }
    assert_eq!(ids(&catalog, "log in as admin on the staging site").first().map(String::as_str), Some("your-browser"), "{:?}", ids(&catalog, "log in as admin on the staging site"));
}

/// #15870 N4: cropping a video goes to FFmpeg, cropping images to
/// ImageMagick, and "crop the clip art images" never FFmpeg first. "Crop
/// the film to 16:9" is left unpinned: it is a video task still ranked to
/// ImageMagick (a residual, like "crop the video to a square"), since
/// tagging FFmpeg `crop` or `film` would flip ImageMagick's goldens.
#[test]
fn cropping_a_video_goes_to_ffmpeg_and_cropping_images_to_imagemagick() {
    let catalog = bundled();
    for task in ["crop the movie to 16:9", "crop the clip to 9:16"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("ffmpeg"), "{task:?}: {:?}", ids(&catalog, task));
    }
    for task in ["crop these photos to 16:9", "crop the clip art images to squares"] {
        assert_eq!(ids(&catalog, task).first().map(String::as_str), Some("imagemagick"), "{task:?}: {:?}", ids(&catalog, task));
    }
}

/// #17826 P2-1: Baku is found for 3D assets by its whole alias "3D
/// assets", never by "game" or "assets" alone: a one-word mention is no
/// fit (#15382), so builds, folders, uploads and game sessions never offer
/// it.
#[test]
fn game_or_assets_alone_never_offer_baku() {
    let catalog = bundled();
    for task in [
        "build the frontend assets with vite",
        "open the assets folder",
        "upload the game assets to S3",
        "sync the game assets to the CDN",
        "debug the multiplayer game session timeout",
        "fix the game camera jitter in Unity",
        "back up my game assets to Dropbox",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "blender"), "{task:?} offers Baku: {ranked:?}");
    }
    assert_eq!(ids(&catalog, "create 3D assets for an FPS game").first().map(String::as_str), Some("blender"));
}

/// #17826 P2-2, M1: only a phrase's last word is matched in its plural or
/// singular, by an `s`, or by an `es` after s, x, z, ch or sh; a one-word
/// term matched by stem is matched whole only as written, so `notes` never
/// vetoes "not".
#[test]
fn only_a_phrase_s_last_word_vetoes_in_its_plural_or_singular() {
    let mut entry = entry_of("photos", &["resize", "images"], "Resize images and photos.");
    entry.manifest.agent_hints.exclude_terms = ["notes", "contact sheet", "lunch box", "image mod"].map(String::from).to_vec();
    let catalog = Catalog::of([entry]);
    let offered = |task: &str| ids(&catalog, task).iter().any(|id| id == "photos");
    for task in ["resize the images, not the thumbnails", "resize images for contacts sheet", "resize images for the image modes"] {
        assert!(offered(task), "{task:?} vetoes");
    }
    for task in ["resize images for my notes", "resize images into contact sheets", "resize images for the lunch boxes", "resize images for the image mod"] {
        assert!(!offered(task), "{task:?} does not veto");
    }
}

/// The cloud built-ins on `main` that tell agents how to make an
/// Agent-Managed node (Waves AMN-1 and AMN-4), each with its program.
const CLOUD: [(&str, &str); 9] = [
    ("hetzner-cloud", "hcloud"),
    ("digitalocean", "doctl"),
    ("vultr", "vultr-cli"),
    ("linode", "linode-cli"),
    ("hostinger", "hostinger"),
    ("proxmox", "pc"),
    ("aws", "aws"),
    ("azure", "az"),
    ("alibaba-cloud", "aliyun"),
];

/// Wave AMN-4: a cloud built-in's `agent_hints.agent_managed_node` reaches
/// agents whole in a suggestion ([`guidance`]) and the Settings read
/// ([`catalog_entry`], `integration_catalog` with `setup`); the catalog's
/// note ([`catalog_note`]) stays compact with a marker of its transports
/// alone (Review 1 P2-1, #26186). Every built-in carrying one is held to
/// it, so a cloud added later is too; one carrying none says nothing of it
/// (`null` in the Settings read).
#[test]
fn a_cloud_built_ins_agent_managed_node_reaches_suggest_catalog_and_settings() {
    let catalog = bundled();
    for (id, program) in CLOUD {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is a built-in"));
        let node = entry.manifest.agent_hints.agent_managed_node.as_ref().unwrap_or_else(|| panic!("{id} carries agent_managed_node"));
        let whole = serde_json::to_value(node).unwrap();
        assert!(whole["provisioning_steps"].to_string().contains(&format!("{program} ")), "{id}: its steps run {program}");
        assert_eq!(agent_managed_node(entry), Some(whole), "{id}");
    }
    let mut carrying = 0;
    for entry in catalog.iter() {
        let (guided, noted, read) = (Value::Object(guidance(entry)), Value::Object(catalog_note(entry)), catalog_entry(entry));
        match &entry.manifest.agent_hints.agent_managed_node {
            Some(node) => {
                carrying += 1;
                let whole = serde_json::to_value(node).unwrap();
                assert_eq!(guided["agent_managed_node"], whole, "{}: a suggestion carries it whole", entry.id);
                let marker = json!({ "transports": whole["transports"] });
                assert_eq!(noted["agent_managed_node"], marker, "{}: the catalog's note, its transports alone", entry.id);
                assert_eq!(agent_managed_node_marker(entry), Some(marker), "{}", entry.id);
                assert!(noted["agent_managed_node"].get("provisioning_steps").is_none(), "{}: the catalog stays compact", entry.id);
                assert_eq!(read["agent_managed_node"], entry.raw.read()["agent_hints"]["agent_managed_node"], "{}: and the Settings read, as written", entry.id);
                for field in ["supported", "transports", "provisioning_steps", "ssh_key_setup", "firewall_guidance", "session_guidance", "teardown_command"] {
                    assert!(!guided["agent_managed_node"][field].is_null(), "{}: {field}", entry.id);
                }
            }
            None => {
                assert!(guided.get("agent_managed_node").is_none() && noted.get("agent_managed_node").is_none(), "{}: nothing said", entry.id);
                assert_eq!(read["agent_managed_node"], Value::Null, "{}", entry.id);
            }
        }
    }
    assert!(carrying >= CLOUD.len(), "{carrying} built-ins carry agent_managed_node");
    for id in ["github", "docker", "cloudflare", "vercel", "stripe"] {
        let entry = catalog.get(id).unwrap();
        assert!(agent_managed_node(entry).is_none() && agent_managed_node_marker(entry).is_none() && guidance(entry).get("agent_managed_node").is_none() && catalog_note(entry).get("agent_managed_node").is_none() && catalog_entry(entry)["agent_managed_node"].is_null(), "{id}");
    }
}

/// A task that asks for a server on a cloud offers that cloud first, and
/// its suggestion says how to make and attach the node.
#[test]
fn a_server_task_offers_its_cloud_with_how_to_attach_the_node() {
    let catalog = bundled();
    for (task, id) in [
        ("spin up a cheap VPS on Hetzner", "hetzner-cloud"),
        ("create a DigitalOcean droplet for the staging site", "digitalocean"),
        ("launch an EC2 instance on AWS for a game server", "aws"),
        ("create an Azure VM to host the web app", "azure"),
        ("start an Alibaba Cloud ECS instance in Hangzhou", "alibaba-cloud"),
        ("clone a VM template on my Proxmox server", "proxmox"),
    ] {
        let ranked = rank(&catalog, task);
        let (_, first) = ranked.first().unwrap_or_else(|| panic!("{task:?}: nothing offered"));
        assert_eq!(first.id, id, "{task:?}: {:?}", ids(&catalog, task));
        let said = Value::Object(guidance(first));
        let steps = said["agent_managed_node"]["provisioning_steps"].to_string();
        assert!(steps.contains("agent_node_attach") && steps.contains("node:<managed_node_id>"), "{task:?}: {said}");
    }
}

/// A tie goes to an integration the task names as written: "hosted" is no
/// Hostinger, though both have the stem "host".
#[test]
fn a_form_of_a_names_stem_never_wins_a_tie() {
    let catalog = bundled();
    let ranked = ids(&catalog, "query the parquet files hosted on S3 with SQL");
    let at = |want: &str| ranked.iter().position(|id| id == want);
    assert!(at("better-stack").is_some(), "{ranked:?}");
    assert!(at("hostinger").is_none() || at("better-stack") < at("hostinger"), "{ranked:?}");
}

/// The Legal & Compliance core (Word Redlining, GovInfo): their own tasks
/// offer them first, and everyday tasks that only share one common word
/// ("word", "review", "billing") never offer them. Their tags are whole
/// phrases ("word-document", "track-changes", "congressional-bills"), so a
/// lone word counts only as text, below [`FIT_LEAST`].
#[test]
fn legal_core_offers_its_own_tasks_and_never_everyday_ones() {
    let catalog = bundled();
    for (task, first) in [
        ("redline this contract with track changes", "adeu"),
        ("remove document metadata from a word document before sending it", "adeu"),
        ("find the federal register rule on unmanned aircraft", "govinfo"),
        ("look up federal legislation and congressional bills on data privacy", "govinfo"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    for task in ["another word for happy", "AWS billing alerts", "review my PR"] {
        let ranked = ids(&catalog, task);
        for never in ["adeu", "govinfo"] {
            assert!(!ranked.iter().any(|id| id == never), "{task:?} offers {never}: {ranked:?}");
        }
    }
    // Federal law about everyday things is still federal law, so GovInfo is
    // still offered: invoice rules (Prompt Payment Act, FAR 52.232-25), a
    // public law, a CFR title and part, the Congressional Record, and federal
    // rules on medical and phone bills.
    for task in [
        "find the federal register rule on proper invoice requirements under the prompt payment act",
        "CFR rules on paying vendor invoices for federal contracts",
        "find the text of public law 117-58",
        "read the CFR title 14 part 107 text",
        "search the Congressional Record for the floor debate on the CHIPS Act",
        "find the Federal Register rule on surprise medical bills",
        "FCC truth-in-billing rules for phone bills in the CFR",
    ] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == "govinfo"), "{task:?}: {ranked:?}");
    }
    let govinfo = catalog.words("govinfo").unwrap();
    // Reading a household bill, invoice, receipt, parcel notice or code is no
    // federal law. For GovInfo, "PDF", "text", "read", "search", "package",
    // "public" and "office" weigh nothing; only "bills", "notice" and "code"
    // are said-words, weight 2 each, and one alone never reaches FIT_LEAST (3).
    for task in [
        "read the invoice PDF and record the total",
        "extract the text from this invoice PDF",
        "read this receipt PDF and record the amount",
        "summarize the three bills due this month",
        "scan my utility bills into the office drive",
        "read the package tracking notice",
        "read the public notice about the road closure",
        "read the electricity bill PDF",
        "search the code for the invoice function",
        "search the vendor invoices for the discount code",
        "describe the package on the vendor invoice",
        "pay my phone bill",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "govinfo"), "{task:?} offers govinfo: {ranked:?}");
    }
    // Federal law on the member's own bills is still federal law.
    let mine = ids(&catalog, "find federal regulations on my medical bills");
    assert_eq!(mine.first().map(String::as_str), Some("govinfo"), "{mine:?}");
    // A member's own legal matter ("my court case", "her claim", "our
    // grant") is still the US law tools' to look up: CourtListener first
    // for a court, docket, opinion or case-law ask, GovInfo offered for
    // federal rules and bills.
    for task in ["look up the statute cited in my court case", "find court opinions similar to my court case", "find the docket for my case", "find opinions citing my case", "find case law on her wrongful termination claim"] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some("courtlistener"), "{task:?}: {ranked:?}");
    }
    for (task, want) in [("find court rulings like my case", "courtlistener"), ("research our federal grant compliance obligations", "govinfo"), ("send her federal bill summaries on crypto", "govinfo")] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == want), "{task:?} offers no {want}: {ranked:?}");
    }
    // A household bill's notice, code, court fee or rule is no law's to look
    // up, whatever the member asks of it.
    for task in [
        "research why my gas bill went up",
        "the late notice on my hospital bill",
        "the late notice on the hospital bill",
        "cable bill",
        "overdue water bill",
        "the notice about the overdue water bill",
        "research the court fee on my parking bill",
        "look up the code on my hospital bill",
        "find the rule for splitting the water bill with roommates",
        "the final notice on my credit card bill",
        "research the bill from my dentist",
        "research our last energy bill",
        "the late notice on my American Express bill",
        "in case my phone bill is late",
    ] {
        let ranked = ids(&catalog, task);
        let laws: Vec<&String> = ranked.iter().filter(|id| catalog.words(id).is_some_and(|words| !words.places.is_empty())).collect();
        assert!(laws.is_empty(), "{task:?} offers {laws:?}: {ranked:?}");
    }
    // Law about such a bill, a legal matter over one, and a legislature's
    // bill are still the US law tools'.
    for (task, want) in [
        ("find court opinions on hospital bill collection", "courtlistener"),
        ("find case law on medical bill disputes", "courtlistener"),
        ("my court case over an unpaid water bill", "courtlistener"),
        ("federal rules on my gas bill", "govinfo"),
        ("research the infrastructure bill", "govinfo"),
        ("research the right to repair bill", "govinfo"),
        ("research my senator's bill on crypto", "govinfo"),
        ("track the bill in Congress on student loans", "govinfo"),
    ] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == want), "{task:?} offers no {want}: {ranked:?}");
    }
    // A court, a case, a filing or a citation over a debt is a legal matter,
    // whoever's bill it is, and a lawyer called Bill is no bill.
    for (task, first) in [
        ("look up court records about my unpaid medical bill", "courtlistener"),
        ("research court records on medical bill debt", "courtlistener"),
        ("search court records for unpaid hospital bill suits", "courtlistener"),
        ("court filings over unpaid water bills", "courtlistener"),
        ("search PACER for suits over unpaid medical bills", "courtlistener"),
        ("verify the citations in my brief about unpaid medical bills", "courtlistener"),
        ("ask my lawyer Bill to research court records on Acme", "courtlistener"),
        ("look up the US Code section on medical bills", "govinfo"),
        // A legislature's bill, and a government's rules on bills.
        ("how did my senator vote on the childcare bill, research it", "govinfo"),
        ("research H.R. 1234, the broadband bill", "govinfo"),
        ("research the bipartisan childcare bill", "govinfo"),
        ("research the nuclear power bill", "govinfo"),
        ("research the US childcare bill", "govinfo"),
        ("research the Canadian dental bill", "canada-laws"),
        ("research government rules on medical bills", "govinfo"),
        ("research the CFPB rule on medical bills in credit reports", "govinfo"),
        ("FCC rules on phone bills", "govinfo"),
        // Compliance over a bill, and a citation of the US Code.
        ("regulatory compliance for hospital bills", "govinfo"),
        ("research regulatory compliance for our medical bills", "govinfo"),
        ("research compliance rules for our medical bills", "govinfo"),
        ("research 42 USC 1395 on my hospital bill", "govinfo"),
        ("research 42 U.S.C. 1395 on my hospital bill", "govinfo"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    for task in ["my landlord is taking me to court over an unpaid water bill", "research cases on unpaid medical bills"] {
        let ranked = ids(&catalog, task);
        for want in ["courtlistener", "govinfo"] {
            assert!(ranked.iter().any(|id| id == want), "{task:?} offers no {want}: {ranked:?}");
        }
    }
    // Writing to a representative is email's before a bill's.
    let representative = ids(&catalog, "email my congressional representative about a bill");
    assert_eq!(representative.first().map(String::as_str), Some("emails"), "{representative:?}");
    // "Congressional" is the United States: the Congressional Record is
    // GovInfo's first, never EU law's nor a call recorder's ("record").
    let record = ids(&catalog, "search the Congressional Record for the floor debate on the CHIPS Act");
    assert_eq!(record.first().map(String::as_str), Some("govinfo"), "{record:?}");
    assert!(!record.iter().any(|id| id == "eur-lex"), "{record:?}");
    // GovInfo never vetoes "bill" or "bills", so congressional bills still fit.
    assert!(!govinfo.veto.contains(&stem("bill")) && !govinfo.veto_whole.iter().any(|w| w == &["bill"] || w == &["bills"]), "{:?} {:?}", govinfo.veto, govinfo.veto_whole);
    // The Congressional Record and public laws are told to agents in its
    // examples, which weigh nothing.
    let said = Value::Object(guidance(catalog.get("govinfo").unwrap()));
    let examples = said["quick_examples"].to_string();
    assert!(examples.contains("Congressional Record") && examples.contains("Public Law"), "{examples}");
    // GovInfo vetoes "send the invoice" as written, never "invoice" alone.
    assert!(govinfo.veto_whole.iter().any(|whole| whole == &["send", "the", "invoice"]), "{:?}", govinfo.veto_whole);
    assert!(!govinfo.veto.contains(&stem("invoice")) && !govinfo.veto_whole.iter().any(|whole| whole == &["invoice"]), "{:?} {:?}", govinfo.veto, govinfo.veto_whole);
    // Their exclude terms veto outright.
    for (task, never) in [("find a synonym for contract", "adeu"), ("review this pull request", "adeu"), ("send the invoice to the client", "govinfo"), ("write a solidity smart contract", "adeu"), ("audit these smart contracts for reentrancy", "adeu")] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == never), "{task:?} offers {never}: {ranked:?}");
    }
    assert!(catalog.words("safe-docx").is_none(), "Word Comparison is held back");
}

/// PandaDoc: drafting from a sales template offers it first; sending for
/// signature and asking who has signed offer it beside Dropbox Sign, either
/// one first. Its tags are whole phrases
/// ("sales-quotes", "document-templates"), so everyday "quotes", "templates"
/// or "proposals" alone never offer it, and "smart contract" vetoes it.
#[test]
fn pandadoc_is_offered_for_signing_and_sales_documents_and_never_for_code() {
    let catalog = bundled();
    let ranked = ids(&catalog, "draft a sales proposal from our template");
    assert_eq!(ranked.first().map(String::as_str), Some("pandadoc"), "{ranked:?}");
    // A task that names neither service is either's: both are offered.
    for task in ["send this NDA for signature", "who has signed the contract"] {
        let ranked = ids(&catalog, task);
        for id in ["pandadoc", "dropbox-sign"] {
            assert!(ranked.iter().any(|offered| offered == id), "{task:?} offers no {id}: {ranked:?}");
        }
        assert!(["pandadoc", "dropbox-sign"].contains(&ranked[0].as_str()), "{task:?}: {ranked:?}");
    }
    for task in [
        "write a solidity smart contract",
        "audit these smart contracts for reentrancy",
        "add a Helm template for the worker",
        "fix the quotes in this shell script",
        "review the two design proposals",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "pandadoc"), "{task:?} offers pandadoc: {ranked:?}");
    }
}

/// Dropbox Sign is offered for sending, tracking and fetching what is signed,
/// and not for these code tasks that say "contract", "template" or
/// "signature": its tags are whole phrases, it has no bare "contracts" or
/// "agreements" alias, and its exclude terms veto the commonest code senses.
/// Two everyday words of its own text can still pair into a fit.
#[test]
fn dropbox_sign_is_offered_for_signing_and_never_for_code() {
    let catalog = bundled();
    for task in ["send this NDA for signature", "send an NDA for e-signature with HelloSign", "who has signed the contract", "download the signed PDF from Dropbox Sign", "get this agreement signed by the client"] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == "dropbox-sign"), "{task:?} offers no dropbox-sign: {ranked:?}");
    }
    for task in [
        "write a solidity smart contract",
        "audit these smart contracts for reentrancy",
        "add a Helm template for the worker",
        "add contract tests for the billing service",
        "review the API contracts between these services",
        "update the wire contract in the proto crate",
        "change the function signatures in this module",
        "verify the release signatures",
        "remind me to call the dentist",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "dropbox-sign"), "{task:?} offers dropbox-sign: {ranked:?}");
    }
}

/// The Legal Citation Extractor (`citeurl`): pulling or hyperlinking the
/// citations of a brief offers it first, ahead of CourtListener, which
/// checks them online; a legal task worded with words academic references
/// share ("citations", "cited", "paper") still offers it, and so does one
/// naming the Department of the Interior (DOI). Its tags are whole legal
/// phrases ("legal-brief", "link-citations", "case-citations"), so an
/// everyday "brief", "hyperlink", "authorities" or "offline" alone never
/// offers it (Review 1 P2-4). A legal memo, opinion or filing still offers
/// it by its whole-phrase aliases (Review 2 P2), while a "brief memo" alone
/// never does. Its summary line, about and recommend-when note say no
/// everyday prose word ("document", "text", "list", "free", "offline",
/// "hyperlink") and it has no "cited authorities" alias, so two everyday
/// words never pair into a fit ("add a hyperlink to this document", "list
/// the open support cases") nor does a news report that "cited
/// authorities" (Review 2 M-a). Its prose words are held to an exact
/// allowlist of legal ones: no everyday "extract", "before", "goes",
/// "locally" or "find"-and-"link" pair in its recommend-when note, so
/// "brief me before the meeting", "extract the test cases from this spec"
/// or "find broken links on my site" never offer it (Step 3 P2-1). The
/// accepted precision tradeoff (Step 3 P2-2, M-a): a lone domain word with
/// everyday prose ("hyperlink the statutes in this contract",
/// "hyperlink/list/pull/check the citations in this document/PDF/contract")
/// is no longer offered, and no lone "statutes" tag brings it back, since
/// statute-lookup databases (GovInfo, EUR-Lex) are tagged so; two legal
/// words still are ("list the statutes this contract cites"). Academic
/// references (BibTeX, DOI lookups, Zotero, Google Scholar, a bibliography,
/// a reference list, one's own paper or a citation style) never offer it:
/// its `exclude_terms` veto them, while Zotero and OpenAlex stay offered
/// for their own tasks.
#[test]
fn citeurl_extracts_legal_citations_offline_and_never_academic_ones() {
    let catalog = bundled();
    for task in [
        "extract every legal citation from this brief offline",
        "hyperlink the case citations in this legal brief",
        "list the cited authorities in this brief",
        "list the authorities cited in this brief",
        "build a table of authorities for this brief",
        "pull the case and statute citations out of the motion without uploading it",
        "extract the U.S.C. and C.F.R. citations from this legal memo",
        "extract the citations from this legal memo",
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some("citeurl"), "{task:?}: {ranked:?}");
    }
    // Legal tasks never vetoed by an academic word: still offered.
    for task in [
        "check the Bluebook citations in my brief",
        "extract the U.S.C. and C.F.R. citations from this legal brief",
        "extract the Department of the Interior (DOI) rule citations from this legal brief",
        "list the cases cited in this court paper",
        "link every citation in the appellate brief to a free source",
        "use citeurl on this brief",
        "identify the citations in this legal opinion",
        "collect every citation in this legal filing",
        "check the citations in this legal memo before I send it",
        "list the statutes this contract cites",
    ] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == "citeurl"), "{task:?}: {ranked:?}");
    }
    // Academic references are never legal citations.
    for task in [
        "format this paper's citation as BibTeX",
        "export my citations to bibtex",
        "find the DOI for every citation in my reference list",
        "add these citations to my Zotero library",
        "how many Google Scholar citations does my paper have",
        "generate the bibliography for my thesis",
        "cite this research paper in APA style",
        "format the citations in MLA style",
        "find citations for my academic papers",
        "how many citations does my paper have",
        "look up the DOI number for this article",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "citeurl"), "{task:?} offers citeurl: {ranked:?}");
    }
    // Everyday words its legal phrases share never offer it alone.
    for task in [
        "write a brief reply to Sam",
        "brief summary of this meeting",
        "add a hyperlink to my slide",
        "report it to the authorities",
        "make this folder available offline",
        "write a brief memo to the team",
        "add a hyperlink to this document",
        "make this document available offline",
        "write a brief summary of this document",
        "list the open support cases",
        "convert this text to a list",
        "list free offline maps",
        "the report cited authorities in three states",
        "officials cited authorities in the region",
        "covid cases rose in three states",
        "brief me before the meeting",
        "extract the test cases from this spec",
        "find out where the money goes",
        "extract motion data from the accelerometer",
        "send a brief update before Friday",
        "run the test cases before the release",
        "check the links before publishing",
        "find and extract the zip archive",
        "remind me before the case review",
        "find this file locally",
        "extract all links from this web page",
        "find broken links on my site",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "citeurl"), "{task:?} offers citeurl: {ranked:?}");
    }
    for (task, want) in [("add these citations to my Zotero library", "zotero"), ("find the DOI for every citation in my reference list", "openalex")] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == want), "{task:?} offers {want}: {ranked:?}");
    }
    let citeurl = catalog.words("citeurl").unwrap();
    // Its prose says only legal words, held to an exact allowlist (no
    // "extract", "before", "goes", "locally", "document", "text", "list",
    // "free", "offline" or "hyperlink"); its recommend-when note, which
    // counts toward a fit as a tag does, says no "find" nor "link"; and
    // "cited authorities" is no phrase of its own: a legal task still finds
    // it by "cites" and "brief".
    let allowed = |words: &[&str]| words.iter().map(|w| stem(w)).collect::<std::collections::BTreeSet<String>>();
    let said = allowed(&["brief", "cases", "cites", "citation", "citeurl", "extraction", "find", "legal", "link", "motion", "regulation", "statute"]);
    assert_eq!(citeurl.said, said);
    let recommended = allowed(&["brief", "cases", "cites", "legal", "motion", "regulation", "statute"]);
    assert_eq!(citeurl.recommended, recommended);
    assert!(!citeurl.phrases.iter().any(|phrase| phrase == &[stem("cited"), stem("authorities")]), "{:?}", citeurl.phrases);
    // A lone "citation", "cited", "paper" or "brief" never vetoes it.
    for word in ["citation", "citations", "cited", "paper", "brief", "legal", "law", "doi"] {
        assert!(!citeurl.veto.contains(&stem(word)) && !citeurl.veto_whole.iter().any(|whole| whole == &[word]), "{word}: {:?} {:?}", citeurl.veto, citeurl.veto_whole);
    }
    // What it says to agents: list the authorities offline, then send only
    // bare citations online; and the input quirk of its -i.
    let said = Value::Object(guidance(catalog.get("citeurl").unwrap()));
    let examples = said["quick_examples"].to_string();
    assert!(examples.contains("process -a -i") && examples.contains("lookup"), "{examples}");
    let notes = said["safety_notes"].to_string();
    assert!(notes.contains("CourtListener") && notes.contains("newline"), "{notes}");
}

/// Recruiting and HR built-ins: a hiring or HR task offers its own vendor
/// first, and the everyday words around them never do. "Remote.com" is a
/// many-word name, so "remote" alone names nothing, and its exclude terms
/// keep it off git remotes, remote servers, desktops and SSH; Cal.com is
/// tagged "meeting scheduling" whole and kept off cron jobs. monday.com is
/// offered where the task says "monday.com", never for the weekday.
#[test]
fn recruiting_and_hr_built_ins_are_offered_for_their_own_tasks_only() {
    let catalog = bundled();
    for (task, first) in [
        ("show the candidates in the Ashby pipeline for the backend role", "ashby"),
        ("read the scorecards for this candidate in Greenhouse", "greenhouse"),
        ("check Workable candidates for the designer job", "workable"),
        ("who is out of office this week in HiBob", "hibob"),
        ("list active contractor contracts in Deel", "deel"),
        ("which payroll deadlines are due this month on Remote.com", "remote-com"),
        ("find open booking slots on my Cal.com page", "cal-com"),
        ("update the item on our monday.com board", "monday-com"),
        ("move the launch item to done in monday.com by Monday", "monday-com"),
        ("what is my remaining absence balance in Personio", "personio"),
        ("when is our next payroll deadline in Gusto", "gusto"),
        ("who has not submitted their timesheet hours in Gusto this week", "gusto"),
        ("who reports to the head of design in Rippling", "rippling"),
        ("draft a new hire in Rippling", "rippling"),
        ("look up an employee in BambooHR", "bamboohr"),
        ("who is out next week according to BambooHR", "bamboohr"),
        ("approve the pending time off request in Bamboo", "bamboohr"),
        ("check my time off balance in HiBob", "hibob"),
        ("how much time off is left in Personio", "personio"),
    ] {
        let ranked = ids(&catalog, task);
        assert_eq!(ranked.first().map(String::as_str), Some(first), "{task:?}: {ranked:?}");
    }
    for (task, never) in [
        ("add a git remote for the fork", "remote-com"),
        ("push the branch to the remote repository", "remote-com"),
        ("ssh into the remote server and restart nginx", "remote-com"),
        ("connect to the remote desktop of the build machine", "remote-com"),
        ("set up a cron job to run the backup nightly", "cal-com"),
        ("Update the team docs on Monday", "monday-com"),
        ("Prepare the agenda for the Monday team meeting", "monday-com"),
        ("Remind me on Monday to review the dashboards", "monday-com"),
        ("Monday dev sync notes", "monday-com"),
        ("Find open items for the Monday dev meeting", "monday-com"),
        ("send the report by Monday", "monday-com"),
        ("which boards are free on Mondays", "monday-com"),
        ("what are the benefits of a B-tree index", "gusto"),
        ("list the devices on my home network", "rippling"),
        ("fix it so the build passes", "rippling"),
        ("read the scorecards for this candidate in Greenhouse", "bamboohr"),
        ("list the files in this directory", "bamboohr"),
        ("write a report on last week's crashes", "bamboohr"),
        ("split this work into goals and start on the first", "bamboohr"),
        ("the test run timed out, take the time to find why", "bamboohr"),
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == never), "{task:?} offers {never}: {ranked:?}");
    }
    assert!(catalog.words("remote-com").unwrap().identity.iter().all(|known| known.words != ["remote"]), "{:?}", catalog.words("remote-com").unwrap().identity);
    assert!(catalog.words("monday-com").unwrap().identity.iter().all(|known| known.words != ["monday"]), "{:?}", catalog.words("monday-com").unwrap().identity);
    // A payroll task that names no vendor still finds the one kept for it.
    let ranked = ids(&catalog, "check the payroll and employee compensation before Friday");
    assert!(ranked.iter().any(|id| id == "gusto"), "{ranked:?}");
    assert!(catalog.words("cal-com").unwrap().identity.iter().all(|known| known.words != ["cal"]), "{:?}", catalog.words("cal-com").unwrap().identity);
}

/// Canva, Miro, Calendly and Zoom are first for a task that names them or
/// is theirs alone, and stay off the everyday words around them: a canvas
/// is not Canva, a cron job is not Calendly's, and a diagram kept as a file
/// or a meeting recorded elsewhere is its own tool's. Their tags never say
/// "posters", "flyers" or "invitees", which stem to "post", "fly" and
/// "invit".
#[test]
fn canva_miro_calendly_and_zoom_are_offered_for_their_own_tasks_only() {
    let catalog = bundled();
    let mut missed = Vec::new();
    for (task, first) in [
        ("export our launch poster from Canva as a PDF", "canva"),
        ("make a flyer from our brand templates", "canva"),
        ("summarise the Q3 planning Miro board", "miro"),
        ("turn these notes into sticky notes for the retrospectives", "miro"),
        ("cancel my 2 PM Calendly meeting", "calendly"),
        ("create a one-time Calendly scheduling link", "calendly"),
        ("get the transcript of yesterday's Zoom call", "zoom"),
        ("list my Zoom cloud recordings from last week", "zoom"),
        ("whiteboard flowchart", "excalidraw"),
        ("find open booking slots on my Cal.com page", "cal-com"),
        ("find last week's Fathom call summary", "fathom"),
    ] {
        let ranked = ids(&catalog, task);
        if ranked.first().map(String::as_str) != Some(first) {
            missed.push(format!("{task:?}: want {first} first, ranked {ranked:?}"));
        }
    }
    for (task, never) in [
        ("draw a circle on an HTML canvas element", "canva"),
        ("post the grades to our Canvas course", "canva"),
        ("write a blog post about the launch", "canva"),
        ("deploy machines on fly.io", "canva"),
        ("invite a teammate to the GitHub organization", "calendly"),
        ("set up a cron job to run the backup nightly", "calendly"),
        ("schedule the report to run every night", "calendly"),
        ("schedule the report to run every night", "zoom"),
        ("design a 3D printable bracket with clearance checks", "canva"),
    ] {
        let ranked = ids(&catalog, task);
        if ranked.iter().any(|id| id == never) {
            missed.push(format!("{task:?} offers {never}: {ranked:?}"));
        }
    }
    assert!(missed.is_empty(), "{} missed:\n{}", missed.len(), missed.join("\n"));
}

/// AppDrop is offered to a person sharing their own app, never to a
/// developer's TestFlight, App Store, Play Store, signing, CI or build
/// tooling (owner addendum #1, #32221): its matched words never say
/// "technical", "TestFlight" or "Play Console", it has no one-word platform
/// tag (`ios`, `android`, `macos`, `ipa`, `apk`) to lift a task that only
/// names a platform, and its `exclude_terms` veto a developer's phrasings
/// directionally, so "without TestFlight", "without Play Console" and
/// "without App Store Connect" still offer it. Nor do its matched words say
/// build, version, update, distribution or devices: beside a platform word
/// ("speed up the Mac build", "update WhatsApp on my iPhone") one would
/// reach FIT_LEAST (Review 3, #34084).
#[test]
fn appdrop_is_offered_for_sharing_an_app_and_never_for_a_developers_release() {
    let catalog = bundled();
    for task in [
        "push the new iOS build to TestFlight",
        "upload my iOS app to TestFlight",
        "publish the Android release to Play Console internal testing",
        "distribute my iOS beta through TestFlight",
        "build the iOS app in CI",
        "export the iOS build with xcodebuild",
        "release build of the Android app with gradle",
        // Rewordings that say no veto phrase (Review 2, #33799).
        "publish the iOS beta on TestFlight",
        "set up TestFlight for my iOS app",
        "TestFlight distribution for the iOS app",
        "publish my Android app on Google Play",
        "sign the Android APK with the release keystore",
        "notarize the macOS app for distribution",
        "put the iOS build on TestFlight",
        "submit my iOS app to the App Store",
        "upload the Android app bundle to the Play Store",
        "fix the failing iOS build in Xcode",
        "set up code signing and provisioning profiles for the iOS build",
        // One word swapped for a platform AppDrop still says, beside a
        // developer's build, version, update, distribution or devices
        // (Review 3, #34084).
        "TestFlight distribution for the iPhone app",
        "notarize the Mac build for distribution",
        "bump the version of the Android app",
        "speed up the Mac build",
        "upload the Android build to the Play Store",
        "build the Android app",
        "publish the Android build on Google Play",
        "set up Firebase App Distribution for my Android app",
        "test the Android build on real devices",
        "fix the failing iPhone build in Xcode",
        "fix the failing Android build",
        "sign the Android build with the release keystore",
        "release build of the Android app",
        "export the iPhone build",
        "update WhatsApp on my iPhone",
    ] {
        let ranked = ids(&catalog, task);
        assert!(!ranked.iter().any(|id| id == "appdrop"), "{task:?} offers appdrop: {ranked:?}");
    }
    for task in [
        "share my iPhone app with friends without the App Store",
        "share my iPhone app with friends without TestFlight",
        "my grandma wants to install the iPhone app I made",
        "share my Android app with my family without Play Console",
        "let my friends install my iPhone app without App Store Connect",
        "share my iPhone app with friends",
        "let my family try the Mac app I made",
        "send my Android app to my mom so she can install it",
    ] {
        let ranked = ids(&catalog, task);
        assert!(ranked.iter().any(|id| id == "appdrop"), "{task:?} never offers appdrop: {ranked:?}");
    }
}
