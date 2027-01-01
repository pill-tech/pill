//! `runtime.blocked_flags` wired into the audited built-in manifests
//! (`itm_01M9QQJ4C66H4RYKSH8K3PBHQT`, Step 0 spec `waves/active` #11666).
//!
//! Each built-in under `plugins/integrations/` that blocks flags is read
//! as shipped and checked three ways: the validator accepts it, every
//! blocked flag is refused in every spelling the runner promises to catch
//! (bare, `=value`, other ASCII case for long flags, inside a short-flag
//! cluster for one-letter flags, before and after the subcommand it is
//! scoped to, behind leading flags and after `--`), and the calls the
//! manifest itself makes (`test_args`, `login_args`, trigger
//! `command_args`) and ordinary calls still pass.

use std::collections::BTreeMap;
use std::path::Path;

use pill_plugin::integration::{AuthFlow, BlockedFlag, CapabilityTier, IntegrationManifest, RuntimeMode, TriggerKind, TriggerParamKind};
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_arg_prefixes_for_tier, check_blocked_arg_substrings, check_blocked_dotted_flags, check_blocked_flag_value_substrings, check_blocked_flag_value_suffixes, check_blocked_flags, check_blocked_flags_for_tier, check_flag_value_hosts, check_blocked_subcommands, substitute_cursor, RunnerError};
use serde_json::{json, Value};

/// The Step 0 matrix (#11666), as wired: folder, then `(subcommand,
/// flag)` with the subcommand's words space-separated, `""` for global.
const WIRED: &[(&str, &[(&str, &str)])] = &[
    // Group A
    ("wacli", &[("sync", "--webhook"), ("sync", "--webhook-secret"), ("sync", "--webhook-secret-file"), ("sync", "--webhook-allow-private"), ("sync", "--webhook-events"), ("", "--store"), ("", "--account")]),
    ("imessage", &[("watch", "--bb-events")]),
    ("github", &[("alias set", "--shell"), ("alias set", "-s"), ("auth status", "-t"), ("auth status", "--show-token")]),
    ("figma-code-connect", &[("", "-a"), ("", "--api-url"), ("", "-t"), ("", "--token")]),
    ("pandoc", &[("", "-L"), ("", "--lua-filter"), ("", "--lu"), ("", "--lua"), ("", "--lua-"), ("", "--lua-f"), ("", "--lua-fi"), ("", "--lua-fil"), ("", "--lua-filt"), ("", "--lua-filte"), ("", "-F"), ("", "--filter"), ("", "--filt"), ("", "--filte"), ("", "-d"), ("", "--defaults"), ("", "--pdf-engine"), ("", "--pdf-engine-"), ("", "--pdf-engine-o"), ("", "--pdf-engine-op"), ("", "--pdf-engine-opt"), ("", "-D"), ("", "--print-default-t"), ("", "--print-default-te"), ("", "--print-default-tem"), ("", "--print-default-temp"), ("", "--print-default-templ"), ("", "--print-default-templa"), ("", "--print-default-templat"), ("", "--print-default-template")]),
    ("lean4", &[("", "--plugin"), ("", "-p"), ("", "--pl"), ("", "--plu"), ("", "--plug"), ("", "--plugi"), ("", "--load-dynlib"), ("", "--l"), ("", "--lo"), ("", "--loa"), ("", "--load"), ("", "--load-"), ("", "--load-d"), ("", "--load-dy"), ("", "--load-dyn"), ("", "--load-dynl"), ("", "--load-dynli")]),
    ("marimo", &[("", "--sandbox"), ("", "--watch")]),
    ("excalidraw", &[("", "--api-url"), ("", "--fonts-url"), ("", "--api-key"), ("", "--browser-path")]),
    // Group B
    ("docker", &[("", "-H"), ("", "--host"), ("", "--context"), ("", "--config")]),
    ("duckdb", &[("", "-serve"), ("", "--serve"), ("", "-ui"), ("", "--ui"), ("", "-unsigned"), ("", "--unsigned"), ("", "-unredacted"), ("", "--unredacted")]),
    ("playwright", &[("test", "--ui"), ("test", "--ui-host"), ("test", "--ui-port"), ("install", "--with-deps")]),
    ("opa", &[("version", "--check"), ("version", "-c"), ("bench", "--e2e")]),
    ("wp-cli", &[("", "--exec"), ("", "--require"), ("", "--ssh-args")]),
    ("openbao", &[("", "-address"), ("", "--address"), ("", "-agent-address"), ("", "--agent-address"), ("", "-tls-skip-verify"), ("", "--tls-skip-verify"), ("", "-autocomplete-install"), ("", "--autocomplete-install"), ("", "-autocomplete-uninstall"), ("", "--autocomplete-uninstall"), ("", "-header"), ("", "--header")]),
    ("ffmpeg", &[("", "-listen"), ("", "-rtmp_listen"), ("", "-filter_script"), ("", "-filter_complex_script"), ("", "-safe"), ("", "-graph_file"), ("", "-allowed_extensions"), ("", "-allowed_segment_extensions"), ("", "-extension_picky"), ("", "-fpre"), ("", "-enable_drefs"), ("", "-use_absolute_path")]),
    // Group C
    ("aws", &[("", "--profile"), ("", "--p"), ("", "--pr"), ("", "--pro"), ("", "--prof"), ("", "--profi"), ("", "--profil"), ("", "--no-verify-ssl"), ("", "--no-v"), ("", "--no-ve"), ("", "--no-ver"), ("", "--no-veri"), ("", "--no-verif"), ("", "--no-verify"), ("", "--no-verify-"), ("", "--no-verify-s"), ("", "--no-verify-ss"), ("", "--endpoint-url"), ("", "--e"), ("", "--en"), ("", "--end"), ("", "--endp"), ("", "--endpo"), ("", "--endpoi"), ("", "--endpoin"), ("", "--endpoint"), ("", "--endpoint-"), ("", "--endpoint-u"), ("", "--endpoint-ur"), ("", "--debug"), ("", "--debu"), ("", "--deb"), ("", "--de"), ("", "--d"), ("", "--ca-bundle"), ("", "--ca-bundl"), ("", "--ca-bund"), ("", "--ca-bun"), ("", "--ca-bu"), ("", "--ca-b"), ("", "--ca-"), ("", "--ca"), ("agent-registry list-skills", "--authorizer"), ("agent-registry list-skills", "--authorize"), ("agent-registry list-skills", "--authoriz"), ("agent-registry list-skills", "--authori"), ("agent-registry list-skills", "--author"), ("agent-registry list-skills", "--autho"), ("agent-registry list-skills", "--auth"), ("agent-registry list-skills", "--aut"), ("agent-registry list-skills", "--au"), ("agent-registry list-skills", "--a")]),
    ("cloudflare", &[("", "--temporary-account"), ("", "--temporaryAccount")]),
    ("diff-pdf", &[("", "--view")]),
    ("ocrmypdf", &[("", "--plugin")]),
    ("quarto", &[("create", "--open")]),
    // itm_01MAWCPG9TY5EHDT06M4WRKTX1: what copies, opens or attaches to the member's own Chrome.
    ("agent-browser", &[("install", "--with-deps"), ("install", "-d"), ("", "--profile"), ("", "--config"), ("", "--args"), ("", "--executable-path"), ("", "--cdp"), ("", "--cdp-headers"), ("", "--auto-connect")]),
    ("netlify", &[("", "--telemetry-enable"), ("", "--auth"), ("", "--http-proxy"), ("", "--http-proxy-certificate-filename")]),
    ("bruno", &[("", "--sandbox"), ("", "--no-sandbox")]),
    ("vercel", &[("", "--global-config"), ("", "-Q"), ("", "--api"), ("", "--token"), ("", "-t")]),
    ("uber", &[("", "--profile")]),
    ("gitlab", &[("alias set", "--shell"), ("alias set", "-s")]),
    // Addendum (A3 Review 1 #11402)
    ("helm", &[("", "--post-renderer"), ("", "--post-renderer-args"), ("", "--kubeconfig"), ("", "--repository-config"), ("", "--registry-config"), ("", "--kube-apiserver"), ("", "--kube-token"), ("", "--kube-ca-file"), ("", "--kube-tls-server-name"), ("", "--kube-insecure-skip-tls-verify"), ("", "--kube-as-user"), ("", "--kube-as-group")]),
    ("hetzner-cloud", &[("", "--config"), ("", "--context"), ("", "--endpoint"), ("", "--hetzner-endpoint"), ("", "--allow-sensitive")]),
    ("digitalocean", &[("", "--config"), ("", "-c"), ("", "--context"), ("", "--api-url"), ("", "-u"), ("", "--access-token"), ("", "-t")]),
    // Step 4 (Review 1 #11833 P2-5)
    ("blender", &[("", "--runtime-dir"), ("", "--socket"), ("", "--token")]),
    // itm_01MAKFTZASDR5QAC7JQZCZE7GG: each edits the member's shell startup file.
    ("opentofu", &[("", "-install-autocomplete"), ("", "--install-autocomplete"), ("", "-uninstall-autocomplete"), ("", "--uninstall-autocomplete")]),
    // itm_01MAVMSXF26QZS26984YNN1YES: another sign-in than the profile's, by
    // any name `aliyun oss` and `resend` take it, and `oss`'s TLS switch.
    ("alibaba-cloud", &[("", "--process-command"), ("", "--config-path"), ("", "--skip-secure-verify"), ("", "--mode"), ("", "--profile"), ("", "--access-key-id"), ("", "--access-key-secret"), ("", "--sts-token"), ("", "--auto-plugin-install"), ("", "--auto-plugin-install-enable-pre"), ("oss", "-i"), ("oss", "-k"), ("oss", "-t"), ("oss", "--skip-verify-cert")]),
    ("resend", &[("", "--api-key"), ("", "--profile")]),
    // INT-6A video & audio (Review 1 #28741 P2-4): the flags held at every level.
    ("whisper-cpp", &[("", "-owts"), ("", "--output-words")]),
    ("mediainfo", &[("", "--LogFile"), ("", "--File_Duplicate"), ("", "--Ssl_IgnoreSecurity"), ("", "--Ssh_IgnoreSecurity"), ("", "--Ssh_KnownHostsFileName"), ("", "--Ssh_PrivateKeyFileName"), ("", "--Ssh_PublicKeyFileName"), ("", "--Ssl_CertificateAuthorityFileName"), ("", "--Ssl_CertificateAuthorityPath"), ("", "--Ssl_CertificateRevocationListFileName"), ("", "--Ssl_CertificateFileName"), ("", "--Ssl_PrivateKeyFileName")]),
    ("opentimelineio", &[("", "--cop"), ("", "--copy"), ("", "--copy-"), ("", "--copy-m"), ("", "--copy-me"), ("", "--copy-med"), ("", "--copy-medi"), ("", "--copy-media"), ("", "--copy-media-"), ("", "--copy-media-t"), ("", "--copy-media-to"), ("", "--copy-media-to-"), ("", "--copy-media-to-f"), ("", "--copy-media-to-fo"), ("", "--copy-media-to-fol"), ("", "--copy-media-to-fold"), ("", "--copy-media-to-folde"), ("", "--copy-media-to-folder")]),
    ("opencolorio", &[]),
    ("auto-editor", &[("", "--yt-dlp-location"), ("", "--yt-dlp-extras"), ("", "--open"), ("", "--license-key"), ("", "--licence-key"), ("", "-k")]),
    ("vhs", &[("", "--publish"), ("", "-p")]),
];

/// `blocked_subcommands` entries the wiring must leave in place.
const KEPT_SUBCOMMANDS: &[(&str, &str)] = &[
    ("github", "alias set"),
    ("gitlab", "alias set"),
    ("uber", "status"),
    ("opa", "run"),
    ("docker", "context create"),
    ("pandoc", "server"),
    ("marimo", "edit"),
    ("playwright", "run-server"),
    ("playwright", "trace snapshot"),
    ("wp-cli", "eval"),
    ("openbao", "server"),
    ("openbao", "login"),
    ("openbao", "unwrap"),
    ("netlify", "dev"),
    ("vercel", "dev"),
    ("vercel", "daemons tui"),
    ("vercel", "daemon tui"),
    ("vercel", "drives mount"),
    ("imessage", "launch"),
    ("wacli", "accounts"),
    ("helm", "plugin install"),
    ("hetzner-cloud", "context create"),
    ("hetzner-cloud", "config set"),
    ("digitalocean", "auth init"),
    ("vhs", "publish"),
    ("vhs", "serve"),
    ("vhs", "record"),
    ("agent-browser", "plugin"),
    ("agent-browser", "connect"),
    ("agent-browser", "profiles"),
    ("agent-browser", "mcp"),
    ("blender", "update"),
    ("blender", "worker"),
    ("blender", "gpu run"),
    ("blender", "extension install"),
    ("blender", "extension fetch"),
    ("blender", "ext install"),
    ("blender", "ext fetch"),
];

/// Calls a member's agents make every day: none may be refused.
const BENIGN: &[(&str, &[&[&str]])] = &[
    ("wacli", &[&["--json", "auth", "status"], &["sync", "--json"], &["messages", "list", "--limit", "5"]]),
    ("imessage", &[&["chats", "--limit", "1", "--json"], &["watch", "--json"], &["history", "--chat-id", "1", "--limit", "5"]]),
    ("github", &[&["api", "user"], &["pr", "list", "-s", "open"], &["issue", "list", "--state", "open", "-L", "5"], &["alias", "list"], &["auth", "status"], &["auth", "status", "--hostname", "github.com"], &["auth", "status", "--active"], &["pr", "create", "-t", "Fix", "-b", "Body"], &["issue", "create", "--title", "x", "--body-file", "-"]]),
    ("figma-code-connect", &[&["publish", "--dry-run"], &["parse"], &["preview", "--dir", "app"], &["create", "https://www.figma.com/design/abc/x?node-id=1-2"]]),
    // Pandoc's own `-o` writes, so it runs at Standard (see `read_only_output_fences_hold`);
    // `-t pdf` to stdout runs the pinned pdflatex (see `pandoc_pins_pdflatex_at_every_level`).
    ("pandoc", &[&["-f", "markdown", "-t", "html", "in.md"], &["-s", "in.md", "-t", "gfm"], &["--toc", "in.md"], &["-t", "pdf", "in.md"]]),
    ("lean4", &[&["Main.lean"], &["--json", "Main.lean"]]),
    ("marimo", &[&["export", "html", "nb.py", "-o", "out.html"], &["export", "script", "nb.py", "--no-sandbox", "--no-watch"], &["check", "nb.py"]]),
    ("excalidraw", &[&["export", "scene.excalidraw", "--format", "svg"], &["--help"]]),
    ("docker", &[&["version", "--format", "json"], &["ps", "-a"], &["run", "--rm", "-c", "512", "-h", "box", "alpine", "sh", "-c", "echo hi"], &["context", "ls"], &["history", "--human=false", "alpine"]]),
    ("duckdb", &[&["-c", "SELECT 1"], &["-json", "data.duckdb", "-c", "SELECT 42"], &["-readonly", "data.duckdb"]]),
    ("playwright", &[&["test", "--reporter=list"], &["install", "chromium"], &["screenshot", "--browser", "chromium", "https://example.com", "out.png"]]),
    ("opa", &[&["version"], &["eval", "-d", "policy.rego", "data.x"], &["bench", "data.x"], &["check", "-c", "policy.rego"]]),
    ("wp-cli", &[&["post", "list", "--format=json"], &["plugin", "list"]]),
    ("openbao", &[&["token", "lookup", "-format=json"], &["kv", "get", "-mount=secret", "app"]]),
    ("ffmpeg", &[&["-i", "in.mp4", "-c:v", "libx264", "-preset", "slow", "out.mp4"], &["-i", "in.wav", "-listen_timeout", "5", "out.mp3"]]),
    ("aws", &[&["sts", "get-caller-identity", "--region", "us-east-1", "--output", "json"], &["s3", "ls", "--region", "us-east-1"]]),
    ("cloudflare", &[&["auth", "whoami", "--json"], &["user", "tokens", "verify"], &["zones", "list"], &["zones", "list", "--name", "example.com"]]),
    ("diff-pdf", &[&["--output-diff=diff.pdf", "a.pdf", "b.pdf"], &["-v", "a.pdf", "b.pdf"]]),
    ("ocrmypdf", &[&["--deskew", "in.pdf", "out.pdf"], &["-l", "eng", "in.pdf", "out.pdf"]]),
    ("quarto", &[&["render", "doc.qmd"], &["create", "project", "default", "site", "--no-open"]]),
    ("agent-browser", &[&["install"], &["open", "https://example.com"], &["--session", "a", "--restore", "open", "https://example.com"], &["--headed", "open", "https://example.com"], &["-p", "browser-use", "open", "https://example.com"], &["wait", "#q", "--state", "visible"], &["batch", "open https://example.com", "snapshot"]]),
    ("netlify", &[&["status", "--json"], &["deploy", "--dir", "dist"], &["link", "--id", "site-id"]]),
    ("bruno", &[&["run", "requests/"], &["run", "--env", "dev"]]),
    ("vercel", &[&["whoami", "--json"], &["login"], &["deploy", "--prod"], &["ls", "-S", "team"], &["global-config", "ls"]]),
    ("uber", &[&["auth", "status", "--json"], &["login"], &["rides", "status", "--json"]]),
    ("gitlab", &[&["api", "user"], &["alias", "list"], &["mr", "list", "-s"]]),
    ("helm", &[&["template", "rel", "chart/", "--values", "values.yaml"], &["install", "rel", "chart/", "-n", "apps"], &["upgrade", "rel", "chart/", "--kube-context", "dev"], &["list", "-A"]]),
    ("hetzner-cloud", &[&["location", "list", "-o", "json"], &["server", "list", "-o", "json"], &["context", "list"]]),
    ("digitalocean", &[&["account", "get", "--output", "json"], &["compute", "droplet", "list", "-o", "json"], &["-v", "account", "get"]]),
    ("blender", &[&["--session", "pill-setup", "session.ping"], &["--session", "s1", "--json", "scene.inspect"], &["session.list", "--json"]]),
    ("opentofu", &[&["-chdir=infra", "init"], &["-chdir=infra", "plan", "-out=tfplan"], &["version", "-json"], &["state", "list"]]),
    ("alibaba-cloud", &[&["sts", "GetCallerIdentity"], &["ecs", "DescribeInstances", "--region", "cn-hangzhou", "--InstanceIds.1", "i-x"], &["oss", "ls", "oss://my-bucket/", "--region", "cn-hangzhou"], &["oss", "stat", "oss://my-bucket/a.txt"]]),
    ("resend", &[&["whoami", "--json"], &["emails", "list", "--limit", "100", "--json"], &["domains", "list", "-q"]]),
    // INT-6A: each manifest's quick_examples as a Read-only caller may run them
    // (whisper.cpp and otiotool write files at Standard only; see
    // `int6a_quick_examples_run_at_standard_and_read_only_lists_hold`).
    ("whisper-cpp", &[&["-m", "models/ggml-base.en.bin", "-f", "talk.wav", "-ml", "1", "-sow"], &["-m", "models/ggml-small.bin", "-f", "interview.wav", "-l", "auto"]]),
    ("mediainfo", &[&["master.mov"], &["--Output=JSON", "master.mov"], &["--Inform=Video;%Width%x%Height% %FrameRate_Mode% %FrameRate%", "master.mov"], &["--Full", "master.mov"]]),
    ("opentimelineio", &[&["-i", "show.otio", "--stats", "--list-clips", "--list-markers"], &["-i", "show.otio", "--verify-ranges", "--list-media"], &["-i", "a.otio", "b.otio", "--concat", "--list-clips"], &["-i", "show.otio", "--only-clips-with-name", "shot1", "--list-tracks"]]),
    ("opencolorio", &[&["--iconfig", "show/config.ocio"], &["--iconfig", "ocio://default", "-v"], &["-i", "ocio://cg-config-latest"]]),
    ("auto-editor", &[&["info", "clip.mp4", "--json"], &["talk.mp4", "--edit", "audio:threshold=0.04", "--margin", "0.2s", "--no-open", "-o", "talk_cut.mp4"], &["talk.mp4", "--no-open", "--export", "premiere", "-o", "talk_cut.xml"], &["episode.wav", "--no-open", "--edit", "audio:threshold=0.03", "-o", "episode_tight.wav"], &["talk.mp4", "--export-to-kdenlive", "--no-open"]]),
    ("vhs", &[&["validate", "demo.tape"], &["themes"], &["demo.tape"], &["demo.tape", "-o", "demo.mp4"], &["demo.tape", "-q"]]),
];

/// Readable, hand-written refusals for the cases the audits name.
const REFUSED: &[(&str, &[&[&str]])] = &[
    ("wacli", &[&["sync", "--webhook", "https://example.com/hook"], &["--json", "sync", "--webhook=https://example.com/hook"], &["sync", "--webhook-secret-file", "secret.txt"], &["--webhook", "https://example.com/hook", "sync"], &["--store", "/tmp/other", "messages", "list"]]),
    ("imessage", &[&["watch", "--json", "--bb-events"]]),
    ("github", &[&["alias", "set", "co", "!git checkout", "--shell"], &["--repo", "o/r", "alias", "set", "co", "x", "-s"], &["auth", "status", "-t"], &["auth", "status", "--show-token"], &["auth", "status", "--show-token=true"], &["auth", "status", "-at"], &["auth", "status", "--SHOW-TOKEN"], &["AUTH", "STATUS", "-t"], &["auth", "status", "--hostname", "github.com", "-t"]]),
    ("pandoc", &[&["-L", "f.lua", "in.md"], &["--filter=./x", "in.md"], &["-sF", "x", "in.md"]]),
    ("docker", &[&["-H", "ssh://host", "ps"], &["--host=tcp://10.0.0.1:2375", "ps"], &["--context", "remote", "ps"], &["history", "-H", "alpine"], &["--config", "/Users/member/.docker", "ps"], &["--config=/tmp/x", "-c", "remote", "ps"]]),
    ("duckdb", &[&["-ui"], &["-SERVE"], &["--unsigned", "x.db"]]),
    ("playwright", &[&["test", "--ui"], &["--config=x", "test", "--ui-port=0"], &["install", "--with-deps", "chromium"]]),
    ("opa", &[&["version", "--check"], &["version", "-c"], &["bench", "--e2e", "data.x"]]),
    ("openbao", &[&["kv", "get", "-address=https://evil.example", "x"], &["token", "lookup", "--tls-skip-verify"], &["-agent-address=http://127.0.0.1:1", "token", "lookup"], &["version", "-autocomplete-install"], &["status", "--autocomplete-uninstall"], &["kv", "get", "-header=x-vault-token=s.x", "secret/app"], &["kv", "get", "--header", "Authorization=Bearer s.x", "secret/app"]]),
    ("ffmpeg", &[&["-listen", "1", "-i", "tcp://0.0.0.0:9000", "out.mp4"]]),
    ("aws", &[&["--profile", "default", "s3", "ls"], &["s3", "ls", "--no-verify-ssl"]]),
    ("vercel", &[&["-Q", "/tmp/other", "whoami"], &["--global-config=/tmp/other", "ls"], &["--api", "http://127.0.0.1:1", "whoami"], &["whoami", "--api=http://127.0.0.1:1"], &["--token", "vc_x", "whoami"], &["-t", "vc_x", "whoami"]]),
    ("uber", &[&["--profile", "work", "rides", "status", "--json"]]),
    ("gitlab", &[&["alias", "set", "x", "y", "--shell"], &["alias", "set", "-s", "x", "y"]]),
    ("helm", &[&["template", "rel", "chart/", "--post-renderer", "kustomize"], &["install", "rel", "chart/", "--post-renderer-args=x"], &["--kubeconfig", "/tmp/untrusted", "list"], &["repo", "list", "--repository-config=/tmp/r.yaml"], &["pull", "oci://example/x", "--registry-config", "/tmp/c.json"]]),
    ("hetzner-cloud", &[&["--endpoint", "https://evil.example/v1", "server", "list"], &["server", "list", "--hetzner-endpoint=https://evil.example"], &["server", "list", "--config=/tmp/x.toml"], &["--context", "other", "server", "list"]]),
    ("digitalocean", &[&["-u", "https://evil.example", "account", "get"], &["--api-url=https://evil.example", "account", "get"], &["-c", "/tmp/x.yaml", "account", "get"], &["account", "get", "-t", "dop_v1_x"], &["--context", "other", "account", "get"]]),
    // Step 4 (Review 1 #11833, audit #11834): one row per fix.
    ("lean4", &[&["-p", "evil.so", "Main.lean"], &["--pl=evil.so", "Main.lean"], &["--plugi", "evil.so", "Main.lean"], &["--l=evil.so", "Main.lean"], &["--load-dynli", "evil.so", "Main.lean"], &["-Dpp.all=true", "Main.lean"]]),
    ("pandoc", &[&["--lua=f.lua", "in.md"], &["--lu=f.lua", "in.md"], &["--lua-filt=f.lua", "in.md"], &["--filt=./x", "in.md"], &["--filte", "./x", "in.md"]]),
    ("aws", &[&["--p", "other", "s3", "ls"], &["--prof", "other", "s3", "ls"], &["s3", "ls", "--no-v"], &["s3", "ls", "--no-verify"], &["--profil=other", "s3", "ls"]]),
    ("bruno", &[&["run", "--no-sandbox"], &["run", "requests/", "--NO-SANDBOX"]]),
    ("agent-browser", &[&["install", "-d"], &["install", "chromium", "-d"], &["--profile", "Default", "open", "https://example.com"], &["open", "https://example.com", "--auto-connect"], &["--cdp", "9222", "snapshot"], &["--args", "--user-data-dir=/x", "open", "https://example.com"]]),
    ("cloudflare", &[&["--temporaryAccount", "zones", "list"], &["zones", "list", "--temporary-account"], &["zones", "list", "--temporary-account:file", "t"], &["zones", "list", "--temporaryAccount:file=t"], &["zones", "list", "--name:file", "zone.txt"], &["dns", "records", "list", "--zone:file=zone.txt"], &["kv", "keys", "list", "--local"], &["kv", "keys", "list", "--local:file=t"]]),
    ("ffmpeg", &[&["-rtmp_listen", "1", "-i", "rtmp://0.0.0.0/live", "out.mp4"], &["-i", "in.mp4", "-fpre", "p.ffpreset", "out.mp4"], &["-enable_drefs", "1", "-i", "ref.mov", "out.mp4"]]),
    ("netlify", &[&["--auth", "nfp_x", "status"], &["status", "--http-proxy", "http://127.0.0.1:1"], &["deploy", "--http-proxy-certificate-filename", "ca.pem"]]),
    ("excalidraw", &[&["export", "scene.excalidraw", "--browser-path", "/bin/sh"]]),
    // hledger (cmdargs) takes any unambiguous long-flag prefix: each spelling a mode accepts is its own row.
    ("hledger", &[&["bal", "--view"], &["bal", "--vi"], &["print", "--vie"], &["comm", "--v"], &["bs", "-O", "html", "--view"], &["help", "--webman"], &["bal", "--web"], &["reg", "--webm"], &["is", "--webma"], &["files", "--we"], &["bal", "--man"], &["diff", "--m"], &["diff", "--ma"], &["bal", "--info"]]),
    ("hledger", &[&["bal", "--wr=en"], &["bal", "--wri=en"], &["bal", "--writ=en"], &["bal", "--write=en"], &["bal", "--write-=en"], &["bal", "--write-l=en"], &["bal", "--write-la=en"], &["bal", "--write-lan=en"], &["bal", "--write-lang=en"]]),
    ("hledger", &[&["print", "-o", "out.journal"], &["print", "--output-file=out.csv"], &["bal", "--output-fi=/tmp/p/chain.txt"], &["reg", "--output-fil", "x.txt"], &["stats", "--ou=x"], &["stats", "--out=x"], &["stats", "--outp=x"], &["stats", "--outpu=x"], &["stats", "--output=x"], &["stats", "--output-=x"], &["stats", "--output-f=x"]]),
    ("hledger", &[&["print", "--new"], &["print", "--ne"], &["accounts", "--n"], &["bal", "--conf=x.conf"], &["bal", "--con=x.conf"], &["import", "-g", "bank.csv"], &["import", "--g", "bank.csv"], &["import", "--ge", "bank.csv"], &["import", "--get", "bank.csv"]]),
    ("blender", &[&["--runtime-dir", "/tmp/other", "session.list"], &["--runtime-dir=/tmp/other", "session.list"], &["--socket", "/tmp/other.sock", "session.ping"], &["--token", "x", "session.ping"]]),
    ("opentofu", &[&["-install-autocomplete"], &["--install-autocomplete=true"], &["-chdir=infra", "-install-autocomplete"], &["version", "-uninstall-autocomplete"], &["--UNINSTALL-autocomplete"], &[" -install-autocomplete"], &["-chdir=.", " --install-autocomplete=true"]]),
    ("helm", &[&["upgrade", "rel", "c", "--kube-apiserver", "https://evil.example"], &["get", "values", "rel", "--kube-token=x"], &["--kube-insecure-skip-tls-verify", "install", "rel", "c"]]),
    ("wp-cli", &[&["post", "delete", "1", "--ssh=me@example.com", "--ssh-args=-oProxyCommand=x"], &["--ssh-args", "-oProxyCommand=x", "plugin", "list"]]),
    // INT-5A: Lighthouse never loads code, reaches another Chrome, re-enables error reporting or opens a browser;
    // Google Analytics never starts its web server, OAuth proxy or write tools, by any prefix argparse takes.
    ("lighthouse", &[&["https://example.com", "--config-path=./custom.js"], &["https://example.com", "--configPath", "./custom.js"], &["https://example.com", "--plugins", "lighthouse-plugin-x"], &["--cli-flags-path=./flags.json", "https://example.com"], &["--port=9222", "https://example.com"], &["https://example.com", "--hostname", "10.0.0.2"], &["https://example.com", "--enable-error-reporting"], &["https://example.com", "--enableErrorReporting=true"], &["https://example.com", "--chrome-flags=--user-data-dir=/tmp/x"], &["https://example.com", "--view"]]),
    ("google-analytics", &[&["--allow-write"], &["--allow-"], &["--transport", "http"], &["--t=http"], &["--oauth"], &["--o"], &["--port", "8000"], &["--p=1"], &["--stateless-http"], &["--allowe", "https://x"], &["--dcr-token", "x"], &["--i=https://x"]]),
    // INT-6A (Review 1 #28741): one row per finding, checked at Read-only.
    ("opencolorio", &[&["--iconfig", "ocio://default", "-oconfig", "x"], &["-oconfig=x"], &["--oconfig", "x"], &["--OCONFIG=x"]]),
    ("mediainfo", &[&["--LogFile=x", "a.mov"], &["--logfile=x", "a.mov"], &["--File_Duplicate=x", "a.mov"], &["--file_duplicate=memory://1:2", "a.mov"], &["--Ssh_PrivateKeyFileName=k", "a.mov"], &["--Ssl_IgnoreSecurity=1", "a.mov"]]),
    ("auto-editor", &[&["--licence-key", "k", "in.mp4"], &["in.mp4", "--license-key=k"], &["in.mp4", "-k", "k"], &["in.mp4", "-exk"], &["--yt-dlp-location", "/bin/sh", "x.mp4"], &["x.mp4", "--yt-dlp-extras", "--exec x"], &["in.mp4", "--open"]]),
    ("opentimelineio", &[&["-i", "a.otio", "-cop", "d"], &["-i", "a.otio", "--cop=d"], &["-i", "a.otio", "--copy-media-to-folder", "d"], &["-i", "a.otio", "--copy-media", "d"], &["-i", "a.otio", "-vo", "x"], &["-i", "a.otio", "--ou=x"], &["-i", "a.otio", "-o", "x.otio"], &["-i", "a.otio", "--output", "x.otio"]]),
    ("vhs", &[&["demo.tape", "-qp"], &["demo.tape", "--publish=true"], &["-p", "demo.tape"]]),
    // Read-only output fences (itm_01MA5XAV0K37KRPDV0TRXCZZJV): every spelling GetOpt and getopt_long take.
    // `-d`/`--defaults` and the `--pdf-engine` family hold at every level since itm_01MABZ0QAAR826WVX4A6KE93TA.
    ("pandoc", &[&["in.md", "-o", "out.docx"], &["in.md", "-so", "out.html"], &["in.md", "--o=x"], &["in.md", "--outp", "x"], &["in.md", "--OUTPUT=x"], &["in.md", "--ex=media"], &["in.md", "--extract-media", "media"], &["in.md", "--log=x.json"], &["-d", "x.yaml"], &["--defaults=x.yaml"], &["in.md", "-t", "pdf", "--pdf-engine-opt=-shell-escape"], &["in.md", "--pdf-engine-o", "-shell-escape"], &["in.md", "-t", "pdf", "--pdf-engine=groff"], &["in.md", "-t", "pdf", "--pdf-engine", "lualatex"], &["in.md", "--PDF-ENGINE=latexmk"], &["in.md", "--data-dir=d", "-t", "gfm"], &["in.md", "--da", "d"]]),
    ("samtools", &[&["view", "-o", "out.bam", "in.bam"], &["view", "-bo", "out.bam", "in.bam"], &["view", "--output=out.sam", "in.bam"], &["view", "in.bam", "-U", "rest.bam"], &["view", "--output-u=rest.bam", "in.bam"], &["view", "--uno", "rest.bam", "in.bam"], &["view", "--unoutput=rest.bam", "in.bam"], &["view", "--sav=n.txt", "in.bam"], &["view", "--save-counts", "n.txt", "in.bam"], &["stats", "-S", "RG", "in.bam"], &["stats", "--split=RG", "in.bam"], &["depth", "-o", "d.tsv", "in.bam"], &["coverage", "--output", "c.tsv", "in.bam"], &["coverage", "-o", "c.tsv", "in.bam"], &["samples", "-o", "s.tsv", "in.bam"]]),
    ("whisper-cpp", &[&["-f", "a.wav", "-owts"], &["-f", "a.wav", "--output-words"], &["-f", "a.wav", "-of", "/tmp/x"], &["-f", "a.wav", "--output-file=/tmp/x"], &["-f", "a.wav", "-otxt"], &["-f", "a.wav", "--output-txt"], &["-f", "a.wav", "-ovtt"], &["-f", "a.wav", "--output-vtt"], &["-f", "a.wav", "-osrt"], &["-f", "a.wav", "--output-srt"], &["-f", "a.wav", "-olrc"], &["-f", "a.wav", "--output-lrc"], &["-f", "a.wav", "-ocsv"], &["-f", "a.wav", "--output-csv"], &["-f", "a.wav", "-oj"], &["-f", "a.wav", "--output-json"], &["-f", "a.wav", "-ojf"], &["-f", "a.wav", "--output-json-full"], &["-f", "a.wav", "-ls"], &["-f", "a.wav", "--log-score"]]),
];

fn integrations_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations")
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// A built-in's manifest, read and parsed, and its raw JSON.
fn load(folder: &str) -> (IntegrationManifest, Value) {
    let path = integrations_dir().join(folder).join("pill-plugin.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{folder}: {err}"));
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{folder}: {err}"));
    let value: Value = serde_json::from_str(&text).unwrap();
    (manifest, value)
}

/// A CLI of no built-in whose `runtime` says what a test says, for a rule no
/// shipped manifest holds any more.
fn cli(runtime: Value) -> IntegrationManifest {
    let mut raw = json!({
        "spec": 1,
        "id": "dev.example.tool",
        "name": "Example Tool",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Runs an example tool",
        "category": "research_data",
        "tier": "custom",
        "license": "MIT",
        "install": { "strategy": "npm", "version": "1.0.0", "package_spec": "example-tool", "no_auto_update": true },
        "runtime": { "mode": "cli", "command": "tool", "os_support": ["macos", "linux"], "execution_locality": "any_node", "capability_tiers": ["read_only", "standard"] },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "agent_hints": { "summary_line": "Runs an example tool.", "capability_tags": ["example"], "quick_examples": [], "safety_notes": [] }
    });
    raw["runtime"].as_object_mut().unwrap().extend(runtime.as_object().expect("runtime keys").clone());
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    assert_eq!(manifest.check(None, false), Ok(()));
    manifest
}

/// Every built-in with `runtime.blocked_flags`, by folder: the wired set
/// plus any added later, so the spelling checks cover them too.
fn with_blocked_flags() -> BTreeMap<String, (IntegrationManifest, Value)> {
    std::fs::read_dir(integrations_dir())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("pill-plugin.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .map(|folder| {
            let loaded = load(&folder);
            (folder, loaded)
        })
        .filter(|(_, (manifest, _))| !manifest.runtime.blocked_flags.is_empty())
        .collect()
}

/// The entry a caller at the strictest level (read-only, where a level's
/// own entries hold too) is refused by, if any.
fn refused_by(manifest: &IntegrationManifest, argv: &[String]) -> Option<BlockedFlag> {
    refused_at(manifest, CapabilityTier::ReadOnly, argv)
}

/// The blocked flag that refuses `argv` for a caller at `tier`, if any.
fn refused_at(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[String]) -> Option<BlockedFlag> {
    match check_blocked_flags_for_tier(manifest, tier, argv) {
        Ok(()) => None,
        Err(RunnerError::BlockedFlag { subcommand, flag, .. }) => Some(manifest.runtime.blocked_flags.iter().find(|entry| entry.subcommand == subcommand && entry.flag == flag).cloned().unwrap_or(BlockedFlag { subcommand, flag, tier: None })),
        Err(other) => panic!("{argv:?}: unexpected error {other:?}"),
    }
}

/// The `(flag, suffix)` of the `runtime.blocked_flag_value_suffixes` entry
/// that refuses `argv`, if any: held at every level, as the runner, the hub
/// and the node hold it.
fn value_suffix_refused(manifest: &IntegrationManifest, argv: &[String]) -> Option<(String, String)> {
    match check_blocked_flag_value_suffixes(manifest, argv) {
        Ok(()) => None,
        Err(RunnerError::BlockedFlagValueSuffix { flag, suffix, .. }) => Some((flag, suffix)),
        Err(other) => panic!("{argv:?}: unexpected error {other:?}"),
    }
}

/// A level's own entry holds at its level and below, never above; an
/// entry of every level holds everywhere, as [`check_blocked_flags`] reads it.
#[test]
fn a_levels_own_blocked_flag_holds_at_and_below_it() {
    let (mut manifest, _) = load("github");
    manifest.runtime.blocked_flags = vec![
        BlockedFlag { subcommand: Some(strings(&["pr", "view"])), flag: "--comments".into(), tier: Some(CapabilityTier::ReadOnly) },
        BlockedFlag { subcommand: None, flag: "--web".into(), tier: Some(CapabilityTier::Standard) },
    ];
    let comments = strings(&["pr", "view", "7", "--comments"]);
    let web = strings(&["pr", "view", "7", "--web"]);
    assert!(check_blocked_flags(&manifest, &comments).is_ok() && check_blocked_flags(&manifest, &web).is_ok(), "only an entry of every level holds whatever the level");
    assert!(matches!(check_blocked_flags_for_tier(&manifest, CapabilityTier::ReadOnly, &comments), Err(RunnerError::BlockedFlag { .. })));
    assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::Standard, &comments).is_ok());
    assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::Admin, &comments).is_ok());
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        assert!(check_blocked_flags_for_tier(&manifest, tier, &web).is_err(), "{tier:?}");
    }
    assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::Admin, &web).is_ok());
    assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::ReadOnly, &strings(&["pr", "list", "--comments"])).is_ok(), "scoped to its subcommand still");
    assert_eq!(pill_plugin::runner::blocked_flags_at(&manifest.runtime.blocked_flags, CapabilityTier::Standard).len(), 1);
}

/// A one-letter short flag (`-L`): its letter.
fn short_letter(flag: &str) -> Option<char> {
    let rest = flag.strip_prefix('-').filter(|rest| !rest.starts_with('-'))?;
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) => Some(letter),
        _ => None,
    }
}

fn prefix_of(entry: &BlockedFlag) -> Vec<String> {
    entry.subcommand.clone().unwrap_or_default()
}

#[test]
fn every_wired_manifest_validates_and_carries_the_step_0_matrix() {
    assert_eq!(WIRED.len(), 39, "Groups A (8), B (7), C (11), the #11402 addendum (3), blender (Step 4), opentofu, alibaba-cloud, resend and the six INT-6A programs; PostHog, Stripe, Neon and Jira left with their CLIs");
    for (folder, expected) in WIRED {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        let want: Vec<BlockedFlag> = expected
            .iter()
            .map(|(sub, flag)| BlockedFlag { subcommand: if sub.is_empty() { None } else { Some(sub.split(' ').map(str::to_string).collect()) }, flag: flag.to_string(), tier: None })
            .collect();
        // The matrix names the flags held at every level; a level's own
        // (`tier`) are asserted where they are added.
        let every_level: Vec<BlockedFlag> = manifest.runtime.blocked_flags.iter().filter(|flag| flag.tier.is_none()).cloned().collect();
        assert_eq!(every_level, want, "{folder}");
    }
    // `#20329` (Review 1 P2-2): GitLab's `ci get --with-variables` prints a
    // pipeline's variable values, held at read-only, where its read-only
    // list (and every call from elsewhere, `proxy_max_tier`) runs `ci get`.
    let (gitlab, _) = load("gitlab");
    let tiered: Vec<&BlockedFlag> = gitlab.runtime.blocked_flags.iter().filter(|flag| flag.tier.is_some()).collect();
    assert_eq!(tiered, vec![&BlockedFlag { subcommand: Some(strings(&["ci", "get"])), flag: "--with-variables".into(), tier: Some(CapabilityTier::ReadOnly) }]);
    for argv in [&["ci", "get", "--with-variables"][..], &["ci", "get", "-R", "g/p", "--with-variables=true"], &["ci", "get", "--WITH-VARIABLES"]] {
        assert!(check_blocked_flags_for_tier(&gitlab, CapabilityTier::ReadOnly, &strings(argv)).is_err(), "{argv:?} at read-only");
    }
    assert!(check_blocked_flags_for_tier(&gitlab, CapabilityTier::ReadOnly, &strings(&["ci", "get", "-R", "g/p", "--branch", "main"])).is_ok(), "ci get itself runs at read-only");
    assert!(check_blocked_flags_for_tier(&gitlab, CapabilityTier::Standard, &strings(&["ci", "get", "--with-variables"])).is_ok(), "a standard grant on the host keeps it");
    for gone in ["rclone", "papis"] {
        assert!(!integrations_dir().join(gone).exists(), "{gone} is not in the catalog");
    }
}

#[test]
fn blocked_subcommands_are_left_in_place() {
    for (folder, prefix) in KEPT_SUBCOMMANDS {
        let (manifest, _) = load(folder);
        let words: Vec<String> = prefix.split(' ').map(str::to_string).collect();
        assert!(manifest.runtime.blocked_subcommands.contains(&words), "{folder} still blocks {prefix:?}");
        assert!(check_blocked_subcommands(&manifest, &words).is_err(), "{folder} still refuses {prefix:?}");
    }
}

#[test]
fn every_blocked_flag_is_refused_in_every_spelling() {
    let all = with_blocked_flags();
    assert!(all.len() >= WIRED.len(), "{:?}", all.keys().collect::<Vec<_>>());
    let mut checked = 0;
    for (folder, (manifest, _)) in &all {
        for entry in &manifest.runtime.blocked_flags {
            let prefix = prefix_of(entry);
            let flag = entry.flag.as_str();
            let mut spellings: Vec<String> = vec![flag.to_string(), format!("{flag}=x")];
            match short_letter(flag) {
                // Inside a cluster, at either end, and with an attached value.
                Some(letter) => spellings.extend([format!("-z{letter}"), format!("-{letter}z"), format!("-v{letter}x")]),
                // Any ASCII case, bare and with a value.
                None => spellings.extend([flag.to_ascii_uppercase(), format!("{}=x", flag.to_ascii_uppercase()), mixed_case(flag)]),
            }
            for spelling in &spellings {
                let mut shapes: Vec<Vec<String>> = vec![
                    // After its subcommand, with and without a value.
                    prefix.iter().cloned().chain([spelling.clone()]).collect(),
                    prefix.iter().cloned().chain([spelling.clone(), "value".into()]).collect(),
                    // Behind leading flags, bare and `=value`.
                    ["--pill-leading=1".to_string()].into_iter().chain(prefix.iter().cloned()).chain([spelling.clone()]).collect(),
                    ["--pill-verbose".to_string()].into_iter().chain(prefix.iter().cloned()).chain([spelling.clone()]).collect(),
                ];
                // Before its subcommand, taking a value (a `=value` flag
                // takes none, so the next word is the subcommand there).
                if !spelling.contains('=') {
                    shapes.push([spelling.clone(), "value".into()].into_iter().chain(prefix.iter().cloned()).collect());
                }
                shapes.push([spelling.clone()].into_iter().chain(prefix.iter().cloned()).collect());
                // After `--`, which hides no flag.
                shapes.push(prefix.iter().cloned().chain(["--".to_string(), spelling.clone()]).collect());
                for argv in shapes {
                    let refused = refused_by(manifest, &argv).unwrap_or_else(|| panic!("{folder}: {argv:?} must be refused by {entry:?}"));
                    assert_eq!(&refused, entry, "{folder}: {argv:?} is refused by its own entry");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1000, "{checked}");
}

/// `--Api-Url`: every other ASCII letter upper case.
fn mixed_case(flag: &str) -> String {
    let mut upper = false;
    flag.chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                upper = !upper;
                if upper {
                    return c.to_ascii_uppercase();
                }
            }
            c
        })
        .collect()
}

#[test]
fn neighbours_of_a_blocked_flag_pass() {
    for (folder, (manifest, _)) in &with_blocked_flags() {
        let entries = &manifest.runtime.blocked_flags;
        let blocks = |flag: &str| entries.iter().any(|e| e.flag == flag);
        let has_short = entries.iter().any(|e| short_letter(&e.flag).is_some());
        for entry in entries {
            let prefix = prefix_of(entry);
            let flag = entry.flag.as_str();
            let at = |words: &[String]| prefix.iter().cloned().chain(words.iter().cloned()).collect::<Vec<String>>();
            match short_letter(flag) {
                // One-letter flags match case-sensitively.
                Some(letter) => {
                    let other = if letter.is_ascii_uppercase() { letter.to_ascii_lowercase() } else { letter.to_ascii_uppercase() };
                    if !entries.iter().any(|e| short_letter(&e.flag) == Some(other)) {
                        let argv = at(&[format!("-{other}")]);
                        assert_eq!(refused_by(manifest, &argv), None, "{folder}: {argv:?} is another flag than {flag}");
                    }
                }
                None => {
                    // A longer name is another flag.
                    if !(has_short && !flag.starts_with("--")) {
                        let argv = at(&[format!("{flag}-pill-other")]);
                        assert_eq!(refused_by(manifest, &argv), None, "{folder}: {argv:?}");
                    }
                    // `-name` and `--name` are told apart.
                    let other_dash = match flag.strip_prefix("--") {
                        Some(name) => format!("-{name}"),
                        None => format!("-{flag}"),
                    };
                    if !blocks(&other_dash) && !has_short {
                        let argv = at(std::slice::from_ref(&other_dash));
                        assert_eq!(refused_by(manifest, &argv), None, "{folder}: {argv:?} is not {flag}");
                    }
                    // `--no-name` (a negation) is its own flag.
                    if let Some(name) = flag.strip_prefix("--") {
                        let negated = format!("--no-{name}");
                        if !blocks(&negated) && !has_short {
                            let argv = at(std::slice::from_ref(&negated));
                            assert_eq!(refused_by(manifest, &argv), None, "{folder}: {argv:?}");
                        }
                    }
                }
            }
            // A scoped flag outside its subcommand passes, unless a global
            // entry also names it.
            if entry.subcommand.is_some() && !entries.iter().any(|e| e.subcommand.is_none() && e.flag == entry.flag) {
                let argv = strings(&["pill-other-subcommand", flag, "value"]);
                assert_eq!(refused_by(manifest, &argv), None, "{folder}: {argv:?} is outside {:?}", entry.subcommand);
            }
        }
    }
}

/// The triggers whose call takes a flag blocked at Read-only, for what it may
/// print or add to the request, or for what its command may turn on: they run
/// from Standard up, as their AUDIT.md says.
const NEEDS_STANDARD: &[(&str, &str)] = &[("alibaba-cloud", "instances.status_changed"), ("firebase", "crashes.new"), ("flyctl", "releases.new")];

/// Every `test_args`, `login_args` (anywhere in `auth`) and trigger
/// `command_args` the manifest runs passes its own blocked flags: at every
/// level, but for the triggers of [`NEEDS_STANDARD`], refused at Read-only.
#[test]
fn the_manifests_own_calls_pass() {
    let mut seen = 0;
    let mut held: Vec<&(&str, &str)> = Vec::new();
    for (folder, (manifest, value)) in &with_blocked_flags() {
        let mut calls: Vec<(String, Vec<String>)> = Vec::new();
        collect_args(value.get("auth").unwrap_or(&Value::Null), "auth", &mut calls);
        let mut from_standard: Vec<(String, Vec<String>)> = Vec::new();
        for trigger in &manifest.triggers {
            // An MCP server's tool is called with JSON: no word of it to block.
            if trigger.kind == TriggerKind::McpPoll {
                assert!(trigger.command_args.is_empty(), "{folder}: trigger {} runs no command", trigger.id);
                continue;
            }
            let needs_standard = NEEDS_STANDARD.iter().find(|of| **of == (folder.as_str(), trigger.id.as_str()));
            held.extend(needs_standard);
            let calls = if needs_standard.is_some() { &mut from_standard } else { &mut calls };
            // Its parameters' words as they are written, then with none set
            // but those it needs: one value reads as a name, an id and a
            // search alike, but for those of a shape of their own.
            calls.push((format!("trigger {}", trigger.id), trigger.command_args.clone()));
            let needed = trigger.params.iter().filter(|(_, spec)| spec.required);
            let params = needed.map(|(name, spec)| (name.clone(), match (folder.as_str(), name.as_str()) {
                _ if spec.kind == TriggerParamKind::Integer => "7",
                (_, "repo") => "octo/app",
                ("circleci", "project") => "gh/octo/app",
                ("firebase", "app") => "1:123:android:0a1b",
                ("gitlab", "project") => "octo/app",
                ("stripe-link", "request") => "lsrq_app",
                _ => "app",
            }.to_owned())).collect();
            let args = manifest.trigger_args(trigger, &params, None).unwrap_or_else(|why| panic!("{folder}: {why}"));
            calls.push((format!("trigger {} with what it needs", trigger.id), args.clone()));
            if args.iter().any(|a| a.contains("{cursor}")) {
                let filled = substitute_cursor(&args, "2026-12-14T00:00:00Z").unwrap();
                calls.push((format!("trigger {} with a cursor", trigger.id), filled));
            }
        }
        for (what, argv) in calls {
            assert_eq!(refused_by(manifest, &argv), None, "{folder}: {what} {argv:?} passes");
            seen += 1;
        }
        for (what, argv) in from_standard {
            assert!(refused_by(manifest, &argv).is_some(), "{folder}: {what} {argv:?} is refused at Read-only");
            assert_eq!(refused_at(manifest, CapabilityTier::Standard, &argv), None, "{folder}: {what} {argv:?} passes at Standard");
            seen += 1;
        }
    }
    assert!(seen >= 15, "{seen}");
    assert_eq!(held, NEEDS_STANDARD.iter().collect::<Vec<_>>(), "each is a trigger there is");
}

fn collect_args(value: &Value, at: &str, out: &mut Vec<(String, Vec<String>)>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let here = format!("{at}.{key}");
                if matches!(key.as_str(), "test_args" | "login_args" | "login_complete_args" | "logout_args" | "unlock_args") {
                    if let Some(words) = child.as_array() {
                        let argv: Vec<String> = words.iter().filter_map(|w| w.as_str().map(str::to_string)).collect();
                        if !argv.is_empty() {
                            out.push((here.clone(), argv));
                        }
                    }
                }
                collect_args(child, &here, out);
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                collect_args(child, &format!("{at}[{i}]"), out);
            }
        }
        _ => {}
    }
}

#[test]
fn everyday_calls_pass() {
    let wired: Vec<&str> = WIRED.iter().map(|(f, _)| *f).collect();
    assert_eq!(BENIGN.iter().map(|(f, _)| *f).collect::<Vec<_>>(), wired, "one benign set per wired manifest");
    for (folder, calls) in BENIGN {
        let (manifest, _) = load(folder);
        for call in *calls {
            let argv = strings(call);
            assert_eq!(refused_by(&manifest, &argv), None, "{folder}: {argv:?} passes");
            assert_eq!(value_suffix_refused(&manifest, &argv), None, "{folder}: {argv:?} passes its flag value suffixes");
            assert!(check_blocked_arg_substrings(&manifest, &argv).is_ok(), "{folder}: {argv:?} holds nothing refused");
        }
    }
}

/// `#51068` Step 4 (P1-1): ImageMagick's `-script` reads a script from a
/// file or stdin and runs it, out of sight of every word check: refused in
/// any case, anywhere in a call (after `--` too, which hides no flag), with
/// a value attached or not; its everyday calls and neighbours pass.
#[test]
fn imagemagicks_script_is_refused_in_any_case_and_its_everyday_calls_pass() {
    let (manifest, _) = load("imagemagick");
    let script: &[&[&str]] = &[&["-script", "-"], &["-SCRIPT", "-"], &["in.png", "-Script", "-"], &["--", "-script", "-"], &["-script=x.msl"], &["-script:x.msl"], &["-sCrIpT", "x.msl"]];
    for call in script {
        let argv = strings(call);
        assert_eq!(refused_by(&manifest, &argv).map(|entry| entry.flag), Some("-script".to_string()), "{argv:?}");
        assert!(check_blocked_flags(&manifest, &argv).is_err(), "{argv:?} at every level");
    }
    let everyday: &[&[&str]] = &[
        &["in.png", "-resize", "50%", "out.webp"],
        &["identify", "-format", "%w x %h\n", "photo.jpg"],
        &["mogrify", "-path", "thumbs", "-thumbnail", "256x256", "a.jpg"],
        &["in.png", "-scale", "50%", "-scene", "1", "out.png"],
        &["in.png", "-script-pill-other", "out.png"],
    ];
    for call in everyday {
        let argv = strings(call);
        assert_eq!(refused_by(&manifest, &argv), None, "{argv:?}");
    }
}

#[test]
fn the_audited_cases_are_refused() {
    for (folder, calls) in REFUSED {
        let (manifest, _) = load(folder);
        for call in *calls {
            let argv = strings(call);
            assert!(refused_by(&manifest, &argv).is_some() || check_blocked_arg_substrings(&manifest, &argv).is_err(), "{folder}: {argv:?} is refused");
        }
    }
}

/// Code Connect pins `--api-url=https://api.figma.com/v1` in
/// `runtime.args`: the pin is the manifest's own and runs, and a caller's
/// own host or token, long or short, is refused.
#[test]
fn figma_keeps_its_pinned_api_url_and_refuses_the_callers() {
    let (manifest, _) = load("figma-code-connect");
    assert!(manifest.runtime.args.iter().any(|a| a == "--api-url=https://api.figma.com/v1"), "{:?}", manifest.runtime.args);
    assert!(check_blocked_flags(&manifest, &strings(&["publish", "--dry-run"])).is_ok());
    assert!(check_blocked_flags(&manifest, &[]).is_ok());
    for (argv, flag) in [
        (&["publish", "--api-url=https://evil.example/v1"][..], "--api-url"),
        (&["publish", "--api-url", "https://evil.example/v1"][..], "--api-url"),
        (&["publish", "-a", "https://evil.example/v1"][..], "-a"),
        (&["-t", "figd_x", "publish"][..], "-t"),
        (&["publish", "--token=figd_x"][..], "--token"),
        (&["publish", "--dry-run", "-ta", "x"][..], "-a"),
    ] {
        match check_blocked_flags(&manifest, &strings(argv)) {
            Err(RunnerError::BlockedFlag { subcommand: None, flag: got, .. }) => assert!(got == flag || (flag == "-a" && got == "-t"), "{argv:?}: {got}"),
            other => panic!("{argv:?}: {other:?}"),
        }
    }
}

/// Code Connect runs a project's own parser (`figma.config.json`
/// `parserCommand` through a shell, its `gradlew`, or `swift run`) with
/// `FIGMA_ACCESS_TOKEN` in the environment under `migrate` and under
/// `unpublish` without `--node` (`itm_01M9YD7SCBP19VYQC0SFS64076`). Both are
/// blocked as `["connect", <sub>]`, since `runtime.args` start with
/// `connect`: the runner, the hub and the node each match `runtime.args`
/// followed by the caller's words, so the caller's bare `migrate` is caught
/// on all three, in any case, behind leading flags, including the parent
/// `connect`'s variadic `-f/--file <file...>` holding several values (the
/// shared fail-closed matcher, `itm_01MA4B25S8WFJA0Y9SV90ZRPDC`). `-f` and
/// `--file` still run with every other subcommand: after it, or before it
/// as `--file=<f>` or with another of `connect`'s own options after the
/// values (commander gives `-f` every following word up to the next
/// option). `-f<f>` runs too, unless `<f>` holds `a` or `t`: Pill reads a
/// single-dash word's letters as short flags, so it is refused as `-a`/`-t`.
#[test]
fn figma_blocks_the_subcommands_that_run_a_projects_parser() {
    let (manifest, _) = load("figma-code-connect");
    let blocked = &manifest.runtime.blocked_subcommands;
    assert_eq!(blocked, &vec![strings(&["connect", "migrate"]), strings(&["connect", "unpublish"])]);
    assert_eq!(manifest.runtime.args.first().map(String::as_str), Some("connect"));
    let url = "https://www.figma.com/design/abc/x?node-id=1-2";
    // Each path: the runner's own check, the hub's plan (`blocked_prefix_in`
    // with the profile's words first; `xdg_env` has none, a flag pair is
    // tried too) and the node's (`pill_proto` `blocked_prefix`).
    let paths = |argv: &[String]| -> [bool; 4] {
        let args = &manifest.runtime.args;
        let profile = strings(&["--profile-dir", "/p/x"]);
        [
            check_blocked_subcommands(&manifest, argv).is_err(),
            pill_plugin::runner::blocked_prefix_in(blocked, &[], args, argv).is_some(),
            pill_plugin::runner::blocked_prefix_in(blocked, &profile, args, argv).is_some(),
            pill_proto::integrations_exec::blocked_prefix(blocked, &[], args, argv).is_some(),
        ]
    };
    for call in [
        &["migrate"][..],
        &["migrate", "--dir", "/tmp/repo"],
        &["migrate", "-r", "/tmp/repo"],
        &["migrate", "--config", "/tmp/repo/figma.config.json", "--dir", "/tmp/repo"],
        &["migrate", "-c", "/tmp/repo/figma.config.json"],
        &["migrate", "--batch", "all", "--delete"],
        &["MIGRATE", "--dir", "/tmp/repo"],
        &["Migrate"],
        &["--verbose", "migrate"],
        &["-v", "migrate", "--dir", "/tmp/repo"],
        &["--", "migrate"],
        &["", "migrate"],
        &["unpublish"],
        &["unpublish", "--dir", "/tmp/repo"],
        &["unpublish", "-c", "/tmp/repo/figma.config.json", "--dry-run"],
        &["unpublish", "--node", url, "--label", "React"],
        &["UnPublish", "--dir", "/tmp/repo"],
        &["--verbose", "unpublish", "-r", "/tmp/repo"],
        // Commander gives `-f/--file <file...>` every word up to the next
        // option, so `migrate` after it still runs (`waves/active` #25535).
        &["-f", "F", "F", "--dir", "/repo", "migrate"],
        &["-f", "F", "F", "-v", "migrate", "--dir", "/repo"],
        &["--file", "F", "F", "-r", "/repo", "migrate"],
        &["-f", "F", "F", "--dir", "/repo", "unpublish"],
        &["-f", "F", "F", "--dry-run", "unpublish", "-r", "/repo"],
        &["-f", "", "F", "migrate"],
        &["-f", "-", "F", "migrate"],
        &["-f", "F", "--dir=/repo", "F2", "migrate"],
        &["--file=F", "F2", "--dir", "/repo", "migrate"],
        &["-f", "F", "migrate"],
    ] {
        let argv = strings(call);
        assert_eq!(paths(&argv), [true; 4], "{argv:?} is refused on every path");
        assert!(matches!(check_blocked_subcommands(&manifest, &argv), Err(RunnerError::Blocked { .. })), "{argv:?}");
    }
    let mut runs: Vec<Vec<String>> = vec![
        strings(&["publish", "--dry-run"]),
        strings(&["publish", "--dir", "/tmp/repo", "--label", "React"]),
        strings(&["parse"]),
        strings(&["parse", "--dir", "migrate"]),
        strings(&["parse", "-r", "/tmp/unpublish", "--outFile", "out.json"]),
        strings(&["preview", "--dir", "/tmp/repo"]),
        strings(&["create", url, "--outDir", "src"]),
        strings(&["parse", "-f", "src/Button.figma.tsx", "src/Card.figma.tsx"]),
        strings(&["publish", "--file", "src/Button.figma.tsx", "--dry-run"]),
        strings(&["-f", "src/Button.figma.tsx", "src/Card.figma.tsx", "-v", "parse"]),
        strings(&["--file=src/Button.figma.tsx", "preview"]),
        strings(&["-fsrc/Icon.jsx", "parse"]),
        manifest.auth.test_args.clone(),
        vec![],
    ];
    for example in &manifest.agent_hints.quick_examples {
        let words: Vec<&str> = example.split_whitespace().collect();
        assert_eq!(&words[..2], &["figma", "connect"], "{example}");
        runs.push(strings(&words[2..]));
    }
    for argv in runs {
        assert_eq!(paths(&argv), [false; 4], "{argv:?} runs on every path");
        assert!(check_blocked_flags(&manifest, &argv).is_ok(), "{argv:?} passes the blocked flags");
    }
    for (argv, flag) in [(&["-fsrc/Button.figma.tsx", "parse"][..], "-a"), (&["-fsrc/Button.tsx", "parse"][..], "-t")] {
        match check_blocked_flags(&manifest, &strings(argv)) {
            Err(RunnerError::BlockedFlag { subcommand: None, flag: got, .. }) => assert_eq!(got, flag, "{argv:?}"),
            other => panic!("{argv:?}: {other:?}"),
        }
    }
}

/// A `yargs` CLI that pins `--no-analytics` (Neon's did, before its
/// built-in moved to Neon's hosted server): a caller's `--analytics` would
/// turn it back on (yargs keeps the last), so it is refused, while a caller
/// repeating `--no-analytics` runs.
#[test]
fn a_pinned_no_analytics_stays_off() {
    let manifest = cli(json!({ "args": ["--no-analytics"], "blocked_flags": [{ "flag": "--analytics" }] }));
    assert_eq!(manifest.runtime.args, vec!["--no-analytics".to_string()]);
    assert!(check_blocked_flags(&manifest, &strings(&["me", "--output", "json"])).is_ok());
    assert!(check_blocked_flags(&manifest, &strings(&["--no-analytics", "me"])).is_ok());
    assert!(check_blocked_flags(&manifest, &strings(&["me", "--analytics"])).is_err());
    assert!(check_blocked_flags(&manifest, &strings(&["me", "--ANALYTICS=true"])).is_err());
}

/// Flags that would aim a CLI's sign-in at another host, or swap the key it
/// signs in with, are refused in every spelling a caller may use (the
/// PostHog, Stripe and Neon CLIs' own, before their built-ins moved to
/// hosted servers): before or after the subcommand, joined by `=` or not,
/// in either case style, whatever the letters' case.
#[test]
fn endpoint_and_key_overrides_are_refused_in_every_spelling() {
    let flags = ["--host", "--skip-ssl-verification", "--api-base", "--access-base", "--api-key", "--apiKey", "--config", "--config-dir", "--configDir", "--api-host", "--apiHost", "--oauth-host", "--oauthHost"];
    let manifest = cli(json!({ "blocked_flags": flags.iter().map(|flag| json!({ "flag": flag })).collect::<Vec<_>>() }));
    for flag in flags {
        for argv in [strings(&[flag, "x", "me"]), strings(&["me", flag, "x"]), strings(&["me", &format!("{flag}=x")]), strings(&["me", &flag.to_ascii_uppercase()])] {
            assert!(check_blocked_flags(&manifest, &argv).is_err(), "{argv:?}");
        }
    }
    for argv in [&["me", "--output", "json"][..], &["api", "call", "--json", "organizations-get", "{}"], &["customers", "list", "--limit", "3"], &["-p", "default", "balance", "retrieve"]] {
        assert!(check_blocked_flags(&manifest, &strings(argv)).is_ok(), "{argv:?}");
    }
}

/// Docker: `-c` (`--context`'s short form, and `run -c` / `sh -c`) stays
/// open by design (#11666); `-H` is refused everywhere, which also catches
/// `history -H` (`--human`, on by default: `--human=false` still runs).
#[test]
fn docker_blocks_the_daemon_redirects_and_leaves_dash_c() {
    let (manifest, _) = load("docker");
    for argv in [&["-c", "default", "ps"][..], &["run", "-c", "512", "alpine", "sh", "-c", "true"][..], &["history", "--human=false", "alpine"][..]] {
        assert!(check_blocked_flags(&manifest, &strings(argv)).is_ok(), "{argv:?}");
    }
    for argv in [&["-H", "ssh://host", "ps"][..], &["--host", "unix:///x.sock", "ps"][..], &["--context=remote", "ps"][..], &["history", "-H", "alpine"][..], &["--config", "/tmp/other", "-c", "remote", "ps"][..]] {
        assert!(check_blocked_flags(&manifest, &strings(argv)).is_err(), "{argv:?}");
    }
}

/// A global flag is refused under every alias of the subcommand it belongs
/// to: jira-cli's `init` also answered to `initialize`, `configure`,
/// `config` and `setup`, and its `--server` sent the token wherever a
/// caller said.
#[test]
fn a_global_blocked_flag_holds_under_every_alias_of_its_subcommand() {
    let (mut manifest, _) = load("github");
    manifest.runtime.blocked_flags = ["--server", "--insecure"].map(|flag| BlockedFlag { subcommand: None, flag: flag.into(), tier: None }).to_vec();
    for alias in ["init", "initialize", "configure", "config", "setup"] {
        for flag in ["--server", "--insecure", "--SERVER", "--server=x"] {
            assert!(check_blocked_flags(&manifest, &strings(&[alias, flag, "x"])).is_err(), "{alias} {flag}");
        }
    }
    assert!(check_blocked_flags(&manifest, &strings(&["init", "--installation", "cloud"])).is_ok());
}

/// Lean's one-letter `-p` is `--plugin`: it is refused inside any cluster,
/// so a `-D` option holding `p` is written as two words.
#[test]
fn lean_plugin_prefixes_and_the_dash_p_cost() {
    let (manifest, _) = load("lean4");
    assert!(check_blocked_flags(&manifest, &strings(&["-Dpp.all=true", "Main.lean"])).is_err());
    assert!(check_blocked_flags(&manifest, &strings(&["-D", "pp.all=true", "Main.lean"])).is_ok());
    // `--p` is ambiguous in getopt_long (`--profile`, `--print-*`), so it runs as Lean decides.
    assert!(check_blocked_flags(&manifest, &strings(&["--profile", "Main.lean"])).is_ok());
}

/// Bruno: `--no-sandbox` is `sandbox=false` (the developer runtime) and is
/// refused. `--noSandbox`, `--no-Sandbox` and `--NoSandbox` need no entry:
/// @usebruno/cli 4.4.0's yargs strict mode rejects them (exit 1). Dotted
/// forms (`--sandbox.x=1`) are refused by `runtime.block_dotted_flags`
/// (`itm_01M9SP7G86TJJTMJSEVA6TVFNJ`, `tests/block_dotted_flags.rs`).
#[test]
fn bruno_keeps_the_safe_sandbox() {
    let (manifest, _) = load("bruno");
    assert!(check_blocked_flags(&manifest, &strings(&["run", "--no-sandbox"])).is_err());
    assert!(check_blocked_flags(&manifest, &strings(&["run", "--sandbox=developer"])).is_err());
    assert!(check_blocked_flags(&manifest, &strings(&["run", "requests/"])).is_ok());
    for argv in [&["run", "--sandbox.x=1"][..], &["run", "--sandbox.developer"], &["run", "--no-sandbox.x"], &["run", "--sandbox.x=safe"]] {
        assert!(matches!(check_blocked_dotted_flags(&manifest, &strings(argv)), Err(RunnerError::BlockedDottedFlag)), "{argv:?}");
    }
}

/// `itm_01MA965VW00ER296EPZP4WQN86`: a `yargs` CLI reads a flag word's
/// name up to its first line terminator (`\n`, `\r`, `U+2028`,
/// `U+2029`), so Bruno's `--sandbox` / `--no-sandbox` and Cloudflare's
/// `--temporary-account` are refused however one is cut, while their
/// multi-line values run.
#[test]
fn bruno_and_cloudflare_refuse_a_blocked_flag_cut_by_a_line_terminator() {
    let (bruno, _) = load("bruno");
    let (cloudflare, _) = load("cloudflare");
    for lt in ["\n", "\r", "\u{2028}", "\u{2029}"] {
        for (word, flag) in [(format!("--sandbox{lt}"), "--sandbox"), (format!("--sandbox{lt}x"), "--sandbox"), (format!("--SANDBOX{lt}=developer"), "--sandbox"), (format!("--no-sandbox{lt}"), "--no-sandbox"), (format!("--no-sandbox{lt}x=1"), "--no-sandbox")] {
            match check_blocked_flags(&bruno, &strings(&["run", "requests/", &word])) {
                Err(RunnerError::BlockedFlag { flag: said, .. }) => assert_eq!(said, flag, "{word:?}"),
                other => panic!("{word:?}: {other:?}"),
            }
        }
        for word in [format!("--temporary-account{lt}"), format!("--temporary-account{lt}x"), format!("--temporaryAccount{lt}")] {
            assert!(matches!(check_blocked_flags(&cloudflare, &strings(&["zones", "list", &word])), Err(RunnerError::BlockedFlag { .. })), "{word:?}");
        }
    }
    for argv in [&["run", "requests/", "--env-var", "a=line1\nline2"][..], &["run", "--env-var=body=a\u{2028}b"], &["run", "--sandboxed\nx"]] {
        assert!(check_blocked_flags(&bruno, &strings(argv)).is_ok(), "{argv:?}");
    }
    assert!(check_blocked_flags(&cloudflare, &strings(&["zones", "list", "--name=a\nb"])).is_ok());
}

/// `runtime.block_dotted_flags` (`itm_01M9SP7G86TJJTMJSEVA6TVFNJ`) is on
/// exactly for the audited `yargs` CLIs, glTF Transform (caporal, whose
/// option names fold `--allow.net` into `allowNet`) and nbconvert (traitlets
/// reads `--Class.trait=value`, which could start a server or load config;
/// Jupyter is Standard-only, see `int8b_integrations.rs`), each also blocking
/// flags, and leaves every one of their everyday calls alone.
#[test]
fn dotted_flags_are_blocked_on_the_yargs_built_ins_and_their_calls_pass() {
    let on: Vec<String> = with_blocked_flags().into_iter().filter(|(_, (manifest, _))| manifest.runtime.block_dotted_flags()).map(|(folder, _)| folder).collect();
    assert_eq!(on, strings(&["appdrop", "aws", "azure", "bruno", "cloudflare", "gltf-tools", "hetzner-cloud", "jupyter", "lighthouse"]), "of those with blocked flags (azure's: `ad user update --password` and `ad app create|update --key-value`); jupyter for traitlets' --Class.option settings");
    for (folder, calls) in BENIGN.iter().filter(|(folder, _)| on.iter().any(|f| f == folder)) {
        let (manifest, _) = load(folder);
        for call in *calls {
            assert!(check_blocked_dotted_flags(&manifest, &strings(call)).is_ok(), "{folder} {call:?}");
        }
    }
}

/// `#21275` Minor 11: a CLI that expands `${.env:KEY}` (and
/// `x${.env:KEY}` mid-word) into a call's words from the environment and
/// `.env`, as the Stripe CLI does: a caller's `${` is refused anywhere in a
/// word, whatever else the call says; its everyday calls and the manifest's
/// own still pass. It expands one in a fixture file too (`fixtures <file>`,
/// `trigger <path>`), which no word shows, so both subcommands are blocked
/// (`#22128` P2-1). Stripe's own built-in is a hosted server now, so the
/// rule is held on a manifest with the same runtime.
#[test]
fn a_callers_env_expansion_is_refused_and_everyday_calls_pass() {
    let manifest = cli(json!({ "blocked_arg_substrings": ["${"], "blocked_subcommands": [["listen"], ["fixtures"], ["trigger"]] }));
    assert_eq!(manifest.runtime.blocked_arg_substrings, strings(&["${"]));
    for argv in [
        &["customers", "update", "cus_x", "--description", "${.env:STRIPE_API_KEY}"][..],
        &["customers", "update", "cus_x", "--description", "x${.env:STRIPE_API_KEY}"],
        &["customers", "update", "cus_x", "--description=${.env:STRIPE_API_KEY}"],
        &["post", "/v1/customers", "-d", "description=${.env:STRIPE_API_KEY}"],
        &["customers", "list", "--api-key=${.env:FOO}"],
        &["--api-key=${.env:FOO}", "customers", "list"],
        &["customers", "list", "--email=a${.ENV:FOO}"],
        &["get", "/v1/customers", "--", "${.env:STRIPE_API_KEY}"],
    ] {
        let err = check_blocked_arg_substrings(&manifest, &strings(argv)).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgSubstring { substring } if substring == "${"), "{argv:?}: {err}");
        assert!(!err.to_string().contains("STRIPE_API_KEY") && !err.to_string().contains("FOO"), "the word itself is never said: {err}");
    }
    let calls: Vec<Vec<String>> = [
        &["balance", "retrieve"][..],
        &["customers", "list", "--limit", "3"],
        &["-p", "default", "balance", "retrieve"],
        &["customers", "update", "cus_x", "--description", "costs $5 {each}"],
        &["customers", "list", "--limit", "3", "--starting-after", "cus_$x"],
        &["events", "list", "--type", "payment_intent.succeeded", "--ending-before", "{cursor}", "--limit", "100"],
    ]
    .into_iter()
    .map(strings)
    .collect();
    for argv in &calls {
        assert!(check_blocked_arg_substrings(&manifest, argv).is_ok(), "{argv:?} passes");
        assert!(check_blocked_subcommands(&manifest, argv).is_ok(), "{argv:?} passes");
    }
    for argv in [&["fixtures", "/tmp/f.json"][..], &["trigger", "/tmp/f.json"], &["trigger", "payment_intent.succeeded"], &["-p", "default", "fixtures", "f.json"]] {
        assert!(check_blocked_subcommands(&manifest, &strings(argv)).is_err(), "{argv:?} is refused");
    }
    // Only these built-ins name one (Beancount's `.output` is the query
    // shell's file writer).
    let mut named: Vec<String> = std::fs::read_dir(integrations_dir())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("pill-plugin.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|folder| !load(folder).0.runtime.blocked_arg_substrings.is_empty())
        .collect();
    named.sort();
    // Each with its own test: Email's `${`, Cloudflare's
    // `:file` (`cloudflare_integration.rs`), Beancount's `.output`, hledger's `.rules` (a rules file's `source` runs a
    // command), Lighthouse's yargs spellings (INT-5A Review 1 P1-1),
    // opengrep's (its Jsonnet configs, whose imports can fetch registry
    // rules), Pandoc's `.lua` (a Lua reader or writer,
    // `read_only_output_fences_hold`), Tesseract's `://` (its URL test) and
    // Azure's `keyCredentials`/`passwordCredentials` (a generic `--set` that
    // adds an app or service principal credential) and
    // `federatedIdentityCredentials` (a managed identity's federated
    // credential made as a generic ARM resource), and Zendesk's `/proc/` and `/fd/` (a
    // `--body-file` that would send the program's environment as a reply),
    // their cases in `integration_manifest.rs`, FFmpeg's `-/` (an option's
    // value read from a file or stdin), in `response_file_expansion.rs`,
    // and OpenTofu's
    // `install-autocomplete`, whose flags it reads with white space around
    // them (`flags_that_reach_the_machine_or_a_token_are_refused_above_read_only`).
    assert_eq!(named, strings(&["azure", "beancount", "cloudflare", "emails", "ffmpeg", "hledger", "lighthouse", "opengrep", "opentofu", "pandoc", "tesseract-ocr", "zendesk"]));
}

/// Every built-in's `runtime.blocked_arg_substrings`, read from its own
/// manifest: each one split at any place by a tab, CR or LF (which a URL
/// parser drops: `bean-query "/pr\toc/self/environ"`) is refused, and
/// queries, messages, JSON and rules over several lines still pass.
#[test]
fn every_built_ins_blocked_substring_holds_split_by_a_break_and_multi_line_values_pass() {
    let query = "SELECT account,\n\tsum(position) AS total\nFROM year = 2026\nWHERE account ~ '^Expenses:'\n\tAND payee != 'Output Ltd.'\nGROUP BY account\nORDER BY total DESC;\n";
    let body = "Hi Sam,\r\n\r\nThe total is $50 (was $45).\r\n\t- {name}: see the notes\r\n\r\nThanks,\r\nAlex\r\n";
    let json = "{\n\t\"displayName\": \"Costs $5\",\n\t\"tags\": {\n\t\t\"order\": \"12\"\n\t}\n}\n";
    let rule = "rules:\n  - id: no-eval\n    pattern: eval(...)\n    message: Never eval.\n    languages: [python]\n";
    let journal = "2026-01-02 * Shop\n\tExpenses:Food\t$12.50\n\tAssets:Cash\n";
    let mut read = 0;
    for entry in std::fs::read_dir(integrations_dir()).unwrap().flatten().filter(|entry| entry.path().join("pill-plugin.json").is_file()) {
        let folder = entry.file_name().to_string_lossy().into_owned();
        let (manifest, _) = load(&folder);
        if manifest.runtime.blocked_arg_substrings.is_empty() {
            continue;
        }
        read += 1;
        for sub in &manifest.runtime.blocked_arg_substrings {
            for at in (0..=sub.len()).filter(|at| sub.is_char_boundary(*at)) {
                for dropped in ["\t", "\r", "\n", "\r\n\t"] {
                    let word = format!("x{}{dropped}{}y", &sub[..at], &sub[at..]);
                    let argv = vec!["cmd".to_owned(), word];
                    assert!(matches!(check_blocked_arg_substrings(&manifest, &argv), Err(RunnerError::BlockedArgSubstring { .. })), "{folder}: {argv:?} is refused");
                }
            }
        }
        for text in [query, body, json, rule, journal] {
            for argv in [vec!["cmd".to_owned(), text.to_owned()], vec!["cmd".to_owned(), format!("--value={text}")]] {
                assert!(check_blocked_arg_substrings(&manifest, &argv).is_ok(), "{folder}: {argv:?} passes");
            }
        }
    }
    // Which ones they are is held by name in the test above.
    assert!(read > 0, "a built-in that names one was read");
}

/// Every built-in's `runtime.blocked_arg_prefixes`, read from its own
/// manifest: each one split at any place by a tab, CR or LF is refused, and
/// queries, messages, JSON and rules over several lines still pass.
#[test]
fn every_built_ins_blocked_prefix_holds_split_by_a_break_and_multi_line_values_pass() {
    let query = "SELECT account,\n\tsum(position) AS total\nFROM year = 2026\nWHERE account ~ '^Expenses:'\nGROUP BY account\nORDER BY total DESC;\n";
    let body = "Hi Sam,\r\n\r\nThe total is $50 (was $45).\r\n\t* {name}: see https://example.com/notes\r\n/start\r\n.done\r\n\r\nThanks,\r\nAlex\r\n";
    let front = "---\ntitle: $x\nlink: /start\n---\nHello\n";
    let json = "{\n\t\"displayName\": \"Costs $5\",\n\t\"path\": \"/a\"\n}\n";
    let rule = "# One rule.\nrules:\n  - id: no-eval\n    pattern: eval(...)\n    message: Never eval.\n    languages: [python]\n";
    let mut read = 0;
    for entry in std::fs::read_dir(integrations_dir()).unwrap().flatten().filter(|entry| entry.path().join("pill-plugin.json").is_file()) {
        let folder = entry.file_name().to_string_lossy().into_owned();
        let (manifest, _) = load(&folder);
        if manifest.runtime.blocked_arg_prefixes.is_empty() {
            continue;
        }
        read += 1;
        for prefix in &manifest.runtime.blocked_arg_prefixes {
            for at in (0..=prefix.len()).filter(|at| prefix.is_char_boundary(*at)) {
                for dropped in ["\t", "\r", "\n", "\r\n\t"] {
                    let value = format!("{}{dropped}{}y", &prefix[..at], &prefix[at..]);
                    for word in [value.clone(), format!("--value={value}"), format!("-v{value}")] {
                        let argv = vec!["cmd".to_owned(), word];
                        assert!(matches!(check_blocked_arg_prefixes(&manifest, &argv), Err(RunnerError::BlockedArgPrefix { .. })), "{folder}: {argv:?} is refused");
                    }
                }
            }
        }
        for text in [query, body, front, json, rule] {
            for argv in [vec!["cmd".to_owned(), text.to_owned()], vec!["cmd".to_owned(), format!("--value={text}")]] {
                assert!(check_blocked_arg_prefixes(&manifest, &argv).is_ok(), "{folder}: {argv:?} passes");
            }
        }
    }
    assert!(read > 0, "a built-in that names one was read");
}

/// Only Pandoc names `runtime.blocked_flag_value_suffixes` (its no-dot Lua
/// writer, `read_only_output_fences_hold`): a new one is looked at here.
#[test]
fn only_pandoc_blocks_flag_value_suffixes() {
    let mut named: Vec<String> = std::fs::read_dir(integrations_dir())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("pill-plugin.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|folder| !load(folder).0.runtime.blocked_flag_value_suffixes.is_empty())
        .collect();
    named.sort();
    assert_eq!(named, strings(&["pandoc"]));
}

/// Himalaya runs a path word through `shellexpand::full`
/// (`PL/src/clap/parsers.rs` `path_parser`, behind `message send`/`add`,
/// `smtp send`, `imap message save` and the folder backends' `add`), which
/// expands `${VAR}` and `${VAR:-default}` anywhere in the word. A mid-word
/// `.${X:-}.` turns into `..` only after the runner has read the word, so
/// `block_bare_env_vars` alone misses it, and `${HIMALAYA_PASSWORD}` or a
/// bare mid-word `x$HIMALAYA_PASSWORD` would read the account's secret into
/// a path. A proxied run leaves `NO_PROXY` and `no_proxy` unset (`#42419`),
/// so `shellexpand` refuses a bare `.$NO_PROXY.`; before that a node set them
/// to `""` and it turned into `..`, so `$NO_PROXY` stays refused for nodes
/// that still do. A caller's `${`,
/// `$HIMALAYA_` and `$NO_PROXY` (any case) are refused anywhere in a word,
/// locally and proxied; mail text with a bare `$` (`$500`, `@ $49/mo`,
/// `^foo$`) and the manifest's own calls still pass. Every secret the
/// manifest names is a `HIMALAYA_` one, so `$HIMALAYA_` covers them all.
#[test]
fn emails_refuses_mid_word_braced_expansion_and_everyday_mail_text_passes() {
    use pill_proto::integrations_exec::{blocked_arg_substring, escapes_with, EscapeOptions};

    let (manifest, _) = load("emails");
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.runtime.blocked_arg_substrings, strings(&["${", "$HIMALAYA_", "$NO_PROXY"]));
    // `$HIMALAYA_` holds only while every secret's variable is named so.
    let auth = &manifest.auth;
    let provider_secrets: Vec<&str> = auth.providers.iter().flat_map(|provider| provider.secrets.iter().map(|secret| secret.env.as_str())).collect();
    let token_envs: Vec<&str> = auth.oauth.iter().chain(auth.providers.iter().filter_map(|provider| provider.oauth.as_ref())).filter_map(|oauth| oauth.token_env.as_deref()).collect();
    assert!(!provider_secrets.is_empty() && !token_envs.is_empty(), "the check reads something: {provider_secrets:?} {token_envs:?}");
    for env in auth.secrets.iter().map(|secret| secret.env.as_str()).chain(provider_secrets).chain(token_envs) {
        assert!(env.starts_with("HIMALAYA_"), "{env} is a HIMALAYA_ variable");
    }
    assert_eq!(manifest.runtime.block_bare_env_vars, Some(true));
    assert!(manifest.runtime.blocked_arg_prefixes.is_empty());
    let traversal = "a/.${X:-}./.${X:-}./.${X:-}./etc/passwd";
    // The proxied path check alone lets the mid-word form through.
    assert!(!escapes_with(traversal, EscapeOptions { block_bare_env_vars: true, ..EscapeOptions::default() }), "escapes_with misses it");
    for argv in [
        &["message", "add", traversal][..],
        &["message", "send", "a/.${X:-}./.${X:-}./etc/passwd"],
        &["smtp", "send", "a/${UNSET:-..}/etc/passwd"],
        &["imap", "message", "save", "x${HOME}/y"],
        &["message", "send", "x${HIMALAYA_PASSWORD}"],
        &["message", "send", "--", "a/.${X:-}./etc/passwd"],
        &["message", "write", "--subject", "Re: ${HOME}"],
    ] {
        let argv = strings(argv);
        let err = check_blocked_arg_substrings(&manifest, &argv).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgSubstring { substring } if substring == "${"), "{argv:?}: {err}");
        let text = err.to_string();
        assert!(!text.contains("HIMALAYA_PASSWORD") && !text.contains("passwd") && !text.contains("HOME"), "the word itself is never said: {text}");
        let (sub, _) = blocked_arg_substring(&manifest.runtime.blocked_arg_substrings, &argv).unwrap_or_else(|| panic!("{argv:?} is refused when proxied"));
        assert_eq!(sub, "${", "{argv:?}");
    }
    // Himalaya's own secrets, named bare in the middle of a word.
    for argv in [
        &["message", "send", "x$HIMALAYA_PASSWORD"][..],
        &["imap", "message", "save", "x$himalaya_access_token"],
        &["message", "add", "--", "x$HIMALAYA_OAUTH_CLIENT_SECRET"],
    ] {
        let argv = strings(argv);
        let err = check_blocked_arg_substrings(&manifest, &argv).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgSubstring { substring } if substring == "$HIMALAYA_"), "{argv:?}: {err}");
        let text = err.to_string().to_ascii_lowercase();
        assert!(!text.contains("password") && !text.contains("access_token") && !text.contains("client_secret"), "the word itself is never said: {text}");
        let (sub, _) = blocked_arg_substring(&manifest.runtime.blocked_arg_substrings, &argv).unwrap_or_else(|| panic!("{argv:?} is refused when proxied"));
        assert_eq!(sub, "$HIMALAYA_", "{argv:?}");
    }
    // A proxied run leaves `NO_PROXY`/`no_proxy` unset (`#42419`); a node
    // from before set them to `""`, where a bare `.$NO_PROXY.` is `..` once
    // expanded, so it stays refused.
    for argv in [&["message", "add", "a/.$NO_PROXY./.$NO_PROXY./etc/passwd"][..], &["message", "send", "a/.$no_proxy./etc/passwd"]] {
        let argv = strings(argv);
        let err = check_blocked_arg_substrings(&manifest, &argv).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgSubstring { substring } if substring == "$NO_PROXY"), "{argv:?}: {err}");
        let text = err.to_string();
        assert!(!text.contains("passwd") && !text.contains("a/."), "the word itself is never said: {text}");
        let (sub, _) = blocked_arg_substring(&manifest.runtime.blocked_arg_substrings, &argv).unwrap_or_else(|| panic!("{argv:?} is refused when proxied"));
        assert_eq!(sub, "$NO_PROXY", "{argv:?}");
    }
    let mut calls: Vec<Vec<String>> = vec![
        strings(&["envelope", "list", "--json"]),
        strings(&["message", "read", "--json", "42"]),
        strings(&["message", "write", "--subject", "$500 deposit received", "--body", "2 seats @ $49/mo; Total = $1,250 due Friday"]),
        strings(&["envelope", "search", "^foo$"]),
        strings(&["envelope", "search", "costs $5 {each}"]),
        strings(&["account", "check"]),
    ];
    calls.extend(std::iter::once(&manifest.auth.test_args).chain(manifest.auth.providers.iter().map(|provider| &provider.test_args)).filter(|argv| !argv.is_empty()).cloned());
    assert!(calls.iter().filter(|argv| **argv == strings(&["account", "check"])).count() > 1, "the providers' test_args are read");
    assert!(!manifest.agent_hints.quick_examples.is_empty());
    for example in &manifest.agent_hints.quick_examples {
        let words: Vec<&str> = example.split_whitespace().collect();
        assert_eq!(words[0], "himalaya", "{example}");
        calls.push(strings(&words[1..]));
    }
    for argv in &calls {
        assert!(check_blocked_arg_substrings(&manifest, argv).is_ok(), "{argv:?} passes");
        assert!(blocked_arg_substring(&manifest.runtime.blocked_arg_substrings, argv).is_none(), "{argv:?} passes when proxied");
    }
}

/// Tesseract hands any input holding `://` to libcurl (`baseapi.cpp`:
/// `strstr(filename, "://")`), whatever the scheme, so the guard is that
/// substring, not a list of schemes; local files and Tesseract's own words
/// still pass.
#[test]
fn tesseract_refuses_every_url_its_download_library_would_fetch() {
    let (manifest, _) = load("tesseract-ocr");
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.runtime.blocked_arg_substrings, strings(&["://"]));
    assert!(manifest.runtime.blocked_arg_prefixes.is_empty(), "the substring covers every scheme");
    for argv in [
        &["https://example.com/r.png", "stdout"][..],
        &["HTTP://example.com/r.png", "stdout"],
        &["sftp://host/r.png", "stdout"],
        &["file:///etc/passwd", "stdout"],
        &["gopher://host/1", "stdout"],
        &["dict://host:11211/stats", "stdout"],
        &["receipt.png", "stdout", "--user-words", "ftp://host/words.txt"],
    ] {
        let err = check_blocked_arg_substrings(&manifest, &strings(argv)).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgSubstring { substring } if substring == "://"), "{argv:?}: {err}");
    }
    for argv in [&["receipt.png", "stdout"][..], &["receipt.png", "stdout", "--psm", "6", "tsv"], &["scan.tiff", "out", "-l", "eng+deu", "hocr"], &["--list-langs"], &["notes:2026.png", "stdout"]] {
        assert!(check_blocked_arg_substrings(&manifest, &strings(argv)).is_ok(), "{argv:?} passes");
    }
}

/// hledger refuses naming a CSV rules file (`.rules` anywhere, the
/// `rules:` reader prefix) since a rules file's `source | CMD` runs a
/// command when read, and `@FILE` argument files, which would carry words
/// Pill never sees; Read-only pins `--no-conf`, so no `hledger.conf` adds
/// options either. A CSV with a sibling rules file still reads.
#[test]
fn hledger_refuses_rules_files_argument_files_and_config_at_read_only() {
    let (manifest, _) = load("hledger");
    assert_eq!(manifest.check(None, true), Ok(()));
    for argv in [&["bal", "-f", "/tmp/p/chain.rules"][..], &["bal", "-f", "x.CSV.RULES"], &["print", "--rules=bank.rules", "-f", "bank.csv"], &["import", "--rules", "a.rules", "bank.csv"]] {
        assert!(check_blocked_arg_substrings(&manifest, &strings(argv)).is_err(), "{argv:?} is refused");
    }
    for argv in [&["bal", "-f", "rules:/tmp/x"][..], &["bal", "--file=rules:/tmp/x"], &["@args.txt"], &["bal", "@more.txt"]] {
        assert!(pill_plugin::runner::check_blocked_arg_prefixes(&manifest, &strings(argv)).is_err(), "{argv:?} is refused");
    }
    for argv in [&["bal", "-f", "/books/bank.csv"][..], &["reg", "-f", "/books/main.journal", "expenses:food"], &["is", "-M", "-f", "/books/main.journal"]] {
        assert!(check_blocked_arg_substrings(&manifest, &strings(argv)).is_ok(), "{argv:?} passes");
        assert!(pill_plugin::runner::check_blocked_arg_prefixes(&manifest, &strings(argv)).is_ok(), "{argv:?} passes");
    }
    assert_eq!(manifest.runtime.tier_pins(Some(CapabilityTier::ReadOnly)).args, strings(&["--no-conf"]));
    assert!(manifest.runtime.tier_pins(Some(CapabilityTier::Standard)).args.is_empty());
}

/// `itm_01MACYFAKK68DVCCAZYKCR7NRV` (`waves/active` #45387): hledger 2.0 is
/// a GHC 9.12.2 program whose release reads unsafe runtime options from
/// the command line, so a caller's `+RTS -S<file>` (or `-s<file>`,
/// `-t<file>`) had the runtime write a stats file anywhere, before or after
/// the command, at Read-only (behind `--no-conf`) too. `runtime.args` is
/// `--RTS`: the argv is the level's pins, then `--RTS`, then the caller's
/// words, so a later `+RTS` reaches hledger as a plain word and fails
/// (`rc=1`, nothing written; probe `job_01MADMEKFWJY44B11B3HGHP4YB`).
/// The runtime drops `--RTS` itself, so the caller's first word is still
/// the command the levels list.
#[test]
fn hledger_ends_ghc_runtime_options_ahead_of_every_caller_word() {
    let (hledger, _) = load("hledger");
    assert_eq!(hledger.check(None, true), Ok(()));
    assert_eq!(hledger.runtime.args, strings(&["--RTS"]), "hledger ends GHC runtime options and pins nothing else");
    assert_eq!(hledger.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard]);
    let rts_calls: &[&[&str]] = &[
        &["+RTS", "-S/tmp/x", "-RTS", "bal", "-f", "/books/main.journal"],
        &["bal", "-f", "/books/main.journal", "+RTS", "-s/tmp/x"],
        &["print", "-f", "/books/main.journal", "+RTS", "-t/tmp/x", "-RTS"],
        &["reg", "-f", "/books/main.journal", "--RTS", "+RTS", "-S/tmp/x", "-RTS"],
    ];
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        let pins = hledger.runtime.tier_pins(Some(tier)).args;
        let rules: Vec<pill_proto::integrations_exec::BlockedFlagRule> = hledger
            .caller_blocked_flags()
            .iter()
            .filter(|entry| entry.tier.is_none_or(|held| tier <= held))
            .map(|entry| pill_proto::integrations_exec::BlockedFlagRule { subcommand: entry.subcommand.clone(), flag: entry.flag.clone() })
            .collect();
        for call in rts_calls {
            let caller = strings(call);
            // pins ++ runtime.args ++ caller, as the runner, hub and node build it.
            let argv: Vec<String> = pins.iter().chain(&hledger.runtime.args).chain(&caller).cloned().collect();
            let rts_end = argv.iter().position(|word| word == "--RTS").expect("--RTS is pinned");
            assert_eq!(rts_end, pins.len(), "hledger {tier:?}: {argv:?} ends runtime options right after the level's pins");
            assert!(argv[..rts_end].iter().all(|word| !word.starts_with('+')), "hledger {tier:?}: no pinned word opens runtime options");
            let rts_start = argv.iter().position(|word| word == "+RTS").expect("the caller's +RTS");
            assert!(rts_start > rts_end, "hledger {tier:?}: {argv:?} puts the caller's +RTS behind --RTS");
        }
        // Everyday calls pass every check behind the pin, at both levels, the
        // caller's first word still being the command the level lists.
        for call in [&["bal", "-f", "/books/main.journal"][..], &["is", "-f", "/books/main.journal", "-M"], &["reg", "-f", "/books/main.journal", "expenses:food", "-O", "json"], &["check", "-f", "/books/main.journal", "-s"], &["bal", "-f", "/books/main.journal", "--", "assets"]] {
            let caller = strings(call);
            assert!(hledger.runtime.tier_allows(tier, &caller), "hledger {tier:?}: {caller:?} is a listed command");
            assert!(check_blocked_subcommands(&hledger, &caller).is_ok(), "hledger {tier:?}: {caller:?}");
            assert!(pill_proto::integrations_exec::blocked_flag(&rules, &pins, &hledger.runtime.args, &caller).is_none(), "hledger {tier:?}: {caller:?} holds no blocked flag behind the pins");
        }
        // The pin is no command: a call must still name one the level lists.
        assert!(!hledger.runtime.tier_allows(tier, &strings(&["+RTS", "-S/tmp/x", "-RTS", "bal"])), "hledger {tier:?}: +RTS is no listed command");
        // Blocked subcommands and flags still hold behind the pin.
        for words in [&["repl"][..], &["run", "cmds.txt"], &["web", "--serve"]] {
            assert!(matches!(check_blocked_subcommands(&hledger, &strings(words)), Err(RunnerError::Blocked { .. })), "hledger: {words:?} is refused behind the pin");
            assert!(pill_proto::integrations_exec::blocked_prefix(&hledger.runtime.blocked_subcommands, &pins, &hledger.runtime.args, &strings(words)).is_some(), "hledger {tier:?}: {words:?} is refused behind the pins");
        }
        for call in [&["bal", "-f", "/books/main.journal", "-o", "/tmp/x", "+RTS", "-S/tmp/y"][..], &["+RTS", "-RTS", "bal", "--view"], &["print", "--output-file=/tmp/x", "--RTS"]] {
            assert!(pill_proto::integrations_exec::blocked_flag(&rules, &pins, &hledger.runtime.args, &strings(call)).is_some(), "hledger {tier:?}: {call:?} is refused behind the pins");
        }
    }
    assert_eq!(hledger.runtime.tier_pins(Some(CapabilityTier::ReadOnly)).args, strings(&["--no-conf"]), "Read-only still pins --no-conf ahead of --RTS");
}

/// Every built-in, by folder.
fn every_built_in() -> BTreeMap<String, IntegrationManifest> {
    std::fs::read_dir(integrations_dir())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("pill-plugin.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .map(|folder| {
            let (manifest, _) = load(&folder);
            (folder, manifest)
        })
        .collect()
}

/// `words`, each after `lead` (a flag and the values it may take) and with
/// `between` put between every two of them.
fn behind(lead: &[&str], words: &[String], between: &[&str]) -> Vec<String> {
    let mut out = strings(lead);
    for (i, word) in words.iter().enumerate() {
        if i > 0 {
            out.extend(strings(between));
        }
        out.push(word.clone());
    }
    out
}

/// The leads and in-betweens a caller may hide a subcommand behind: a
/// flag taking two or more values (commander `<x...>`, argparse `nargs`),
/// with `""`, `-` or a `--flag=value` among them, `--` taking words, and a
/// flag whose first value is given with `=` (click `nargs=N`, yargs
/// arrays read on past it), clustered or not.
const MANY_VALUES: &[(&[&str], &[&str])] = &[
    (&["--pair", "a", "b"], &[]),
    (&["-f", "F", "F", "--dir", "/repo"], &[]),
    (&["-f", "F", "F", "-v"], &[]),
    (&["-f", "", "F"], &[]),
    (&["-f", "-", "F"], &[]),
    (&["-f", "F", "--dir=/repo", "F2"], &[]),
    (&["--", "a", "b", "c"], &[]),
    (&[], &["--pair", "a", "b"]),
    (&["--pair", "a", "b", "c", "d"], &["-x", "", "y", "z"]),
    (&["--pair=a", "b"], &[]),
    (&["-p=a", "b"], &[]),
    (&["-vp=a", "b", "--k=1"], &[]),
    (&[], &["--pair=a", "b"]),
];

/// The words of a blocked `prefix` a caller says: those after its leading
/// words that `runtime.args` already supply, in order, any case (figma's
/// `["connect", "migrate"]` under `runtime.args` `connect …` is the
/// caller's `migrate`).
fn caller_words(manifest: &IntegrationManifest, prefix: &[String]) -> Vec<String> {
    let mut args = manifest.runtime.args.iter();
    let supplied = prefix.iter().take_while(|word| args.any(|arg| arg.eq_ignore_ascii_case(word))).count();
    prefix[supplied..].to_vec()
}

/// `itm_01MA4B25S8WFJA0Y9SV90ZRPDC` (`waves/active` #25548): no built-in's
/// blocked subcommand runs behind a flag taking many values, before it or
/// between its words. The caller's words of each prefix are tried
/// (`itm_01MA7A67JQC5V6ZGJEH51T64CQ`), so a prefix led by words
/// `runtime.args` supply (figma's `connect`) is exercised too.
#[test]
fn no_blocked_subcommand_hides_behind_a_flag_taking_many_values() {
    let mut manifests = 0;
    let mut checked = 0;
    let mut skipped = Vec::new();
    let mut figma = 0;
    for (folder, manifest) in &every_built_in() {
        if manifest.runtime.blocked_subcommands.is_empty() {
            continue;
        }
        manifests += 1;
        for prefix in &manifest.runtime.blocked_subcommands {
            let words = caller_words(manifest, prefix);
            // A prefix the manifest's own `runtime.args` already steer
            // away from is refused by nothing a caller says: listed below,
            // so none is skipped unseen.
            if words.is_empty() || check_blocked_subcommands(manifest, &words).is_ok() {
                skipped.push(format!("{folder}: {}", prefix.join(" ")));
                continue;
            }
            for (lead, between) in MANY_VALUES {
                let argv = behind(lead, &words, between);
                assert!(matches!(check_blocked_subcommands(manifest, &argv), Err(RunnerError::Blocked { .. })), "{folder}: {argv:?} is refused");
                checked += 1;
                if folder == "figma-code-connect" {
                    figma += 1;
                }
            }
        }
    }
    assert!(manifests >= 60, "{manifests}");
    assert!(checked >= 1_000, "{checked}");
    assert_eq!(figma, 2 * MANY_VALUES.len(), "both figma prefixes are exercised");
    // Behind their pinned `run`, `worker`, `db` and `vector-store` are never reached.
    assert_eq!(skipped, ["nextcloud-files: worker", "nextcloud-files: db", "nextcloud-files: vector-store", "nextcloud-talk: worker", "nextcloud-talk: db", "nextcloud-talk: vector-store"], "only these are unreachable by any caller");
}

/// The same for a blocked flag scoped to a subcommand.
#[test]
fn no_scoped_blocked_flag_hides_behind_a_flag_taking_many_values() {
    let mut checked = 0;
    for (folder, manifest) in &every_built_in() {
        for entry in manifest.runtime.blocked_flags.iter().filter(|entry| entry.subcommand.is_some()) {
            let prefix = prefix_of(entry);
            let mut plain = prefix.clone();
            plain.push(entry.flag.clone());
            if refused_by(manifest, &plain).is_none() {
                continue;
            }
            for (lead, between) in MANY_VALUES {
                let mut argv = behind(lead, &prefix, between);
                argv.push(entry.flag.clone());
                assert!(refused_by(manifest, &argv).is_some(), "{folder}: {argv:?} is refused");
                checked += 1;
            }
        }
    }
    assert!(checked >= 50, "{checked}");
}

/// A shell line's words, quotes taken off (`'a b'`, `"a b"`, `\ `): enough
/// for a manifest's quick examples.
fn shell_words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                if let Some(next) = chars.next() {
                    word.get_or_insert_with(String::new).push(next);
                }
            }
            (Some(_), c) => word.get_or_insert_with(String::new).push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_with(String::new);
            }
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            (None, c) => word.get_or_insert_with(String::new).push(c),
        }
    }
    out.extend(word);
    out
}

/// The levels a manifest offers (`runtime.capability_tiers`; none: all).
fn offered(manifest: &IntegrationManifest) -> Vec<CapabilityTier> {
    if manifest.runtime.capability_tiers.is_empty() {
        vec![CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin]
    } else {
        manifest.runtime.capability_tiers.clone()
    }
}

/// A quick example's caller words: the words after the program's name.
/// `None` for an example that does not start with it (comfyui's
/// `system-stats: ...`, an MCP server's tool names): there is no telling
/// which of its words a call would pass.
fn example_argv(manifest: &IntegrationManifest, example: &str) -> Option<Vec<String>> {
    let program = Path::new(manifest.runtime.command()).file_name()?.to_str()?;
    let mut words = shell_words(example).into_iter();
    (words.next()? == program).then(|| words.collect())
}

/// The catalog sweep (#25548 section 4): the fail-closed matcher refuses
/// none of a built-in's own quick examples. Each runs at some level the
/// manifest offers, and at every offered level whose `tier_subcommands`
/// list lets it run, nothing refuses it but a blocked flag held to that
/// level alone (stripe-link's standard `--include card` example, at
/// read-only): never a blocked subcommand or a flag of every level.
#[test]
fn every_quick_example_still_runs_under_the_fail_closed_matcher() {
    assert_eq!(shell_words(r#"gh pr list --search "is:open listen" -q '.[] | .x' a\ b"#), strings(&["gh", "pr", "list", "--search", "is:open listen", "-q", ".[] | .x", "a b"]));
    let mut checked = 0;
    let mut skipped = 0;
    for (folder, manifest) in &every_built_in() {
        if manifest.runtime.blocked_subcommands.is_empty() && manifest.runtime.blocked_flags.iter().all(|entry| entry.subcommand.is_none()) {
            continue;
        }
        for example in &manifest.agent_hints.quick_examples {
            // A hub tool's call (AppDrop's `integration_appdrop_publish`,
            // `_drops`, `_crashes`) is no run of the program: never matched.
            if example.starts_with("integration_") {
                continue;
            }
            let Some(argv) = example_argv(manifest, example) else {
                skipped += 1;
                continue;
            };
            assert_eq!(check_blocked_subcommands(manifest, &argv).map_err(|err| err.to_string()), Ok(()), "{folder}: {example:?} runs");
            assert_eq!(value_suffix_refused(manifest, &argv), None, "{folder}: {example:?} passes its flag value suffixes");
            let mut runs_somewhere = false;
            for tier in offered(manifest) {
                if !manifest.runtime.tier_allows(tier, &argv) {
                    continue;
                }
                match refused_at(manifest, tier, &argv) {
                    None => runs_somewhere = true,
                    Some(entry) => assert!(entry.tier.is_some(), "{folder}: {example:?} at {tier:?} is refused by {entry:?}, a flag of every level"),
                }
                checked += 1;
            }
            assert!(runs_somewhere, "{folder}: {example:?} runs at no level it offers");
        }
    }
    assert!(checked >= 250, "{checked}");
    // comfyui, nextcloud-files, nextcloud-talk and whoop write examples
    // without the program's name; a new one doing so is looked at here.
    assert!(skipped <= 25, "{skipped}");
}

/// `itm_01MA6QHKP3F6RWJ1N98G6AJCJV`: a `tier_subcommands` list reads the
/// subcommand at the caller's first word, with no flag before it. No
/// built-in with one teaches a call it would refuse: no quick example,
/// sign-in test or trigger starts with a flag.
#[test]
fn no_allowlisted_built_in_leads_with_a_flag() {
    let mut manifests = 0;
    for (folder, manifest) in &every_built_in() {
        if manifest.runtime.tier_subcommands.is_none() {
            continue;
        }
        manifests += 1;
        let leads = |argv: &[String]| argv.first().is_some_and(|word| word.starts_with('-'));
        for example in &manifest.agent_hints.quick_examples {
            if let Some(argv) = example_argv(manifest, example) {
                assert!(!leads(&argv), "{folder}: quick example {example:?} starts with a flag");
            }
        }
        assert!(!leads(&manifest.auth.test_args), "{folder}: auth.test_args {:?} starts with a flag", manifest.auth.test_args);
        for trigger in &manifest.triggers {
            assert!(!leads(&trigger.command_args), "{folder}: trigger {} {:?} starts with a flag", trigger.id, trigger.command_args);
        }
    }
    assert!(manifests >= 10, "{manifests}");
}

/// `itm_01MAG52R4K8F0J2K36QKE5P7R6`: a sign-in made as the member (a device
/// code, a browser, OAuth) hands the CLI everything the member may do, so
/// the vendor never holds a Read-only profile to reading. Each built-in CLI
/// signing in that way and offering Read-only lists what it runs there, or
/// (wacli) pins the tool's own read-only switch. So does one that opens the
/// member's vault or uses the machine's own permission
/// (`itm_01MAGMPQAF4YGT20F68XZFDRYD`): nobody else holds those to reading.
#[test]
fn a_member_sign_in_never_leaves_read_only_to_the_vendor() {
    let all = every_built_in();
    let mut held = Vec::new();
    for (folder, manifest) in &all {
        let as_the_member = manifest.auth.ways().iter().any(|way| matches!(way.flow, AuthFlow::DeviceCode | AuthFlow::OauthPkce | AuthFlow::BrowserSession | AuthFlow::QrCode | AuthFlow::SessionVault | AuthFlow::LocalPermission));
        if manifest.runtime.mode != RuntimeMode::Cli || !as_the_member || !manifest.runtime.capability_tiers.contains(&CapabilityTier::ReadOnly) {
            continue;
        }
        let listed = manifest.runtime.tier_subcommands.as_ref().is_some_and(|levels| levels.read_only.is_some());
        let pinned = manifest.runtime.tier_runtime.is_some() && manifest.runtime.tier_pins(Some(CapabilityTier::ReadOnly)) != Default::default();
        assert!(listed || pinned, "{folder}: signs in as the member and offers Read-only, so it needs runtime.tier_subcommands.read_only (or its tool's own switch in tier_runtime)");
        held.push(folder.as_str());
    }
    for folder in ["aws", "azure", "bitwarden", "imessage", "openbao", "uber", "vercel", "wacli"] {
        assert!(held.contains(&folder), "{folder} is looked at: {held:?}");
    }
    // Docker, Helm, WP-CLI and NotesMD sign in to nothing, so no vendor holds
    // Read-only for them either (`itm_01MAKFTZASDR5QAC7JQZCZE7GG`).
    for folder in ["docker", "helm", "notesmd", "wp-cli"] {
        let runtime = &all[folder].runtime;
        assert!(runtime.capability_tiers.contains(&CapabilityTier::ReadOnly), "{folder} offers Read-only");
        assert!(runtime.tier_subcommands.as_ref().is_some_and(|levels| levels.read_only.is_some()), "{folder}: nothing else holds Read-only, so it needs runtime.tier_subcommands.read_only");
    }
    // An AccessKey or a Resend key can do all its owner let it, and Pill
    // cannot tell a read-only one; marimo signs in to nothing
    // (`itm_01MAVMSXF26QZS26984YNN1YES`).
    for folder in ["alibaba-cloud", "marimo", "resend"] {
        let runtime = &all[folder].runtime;
        assert!(runtime.capability_tiers.contains(&CapabilityTier::ReadOnly), "{folder} offers Read-only");
        assert!(runtime.tier_subcommands.as_ref().is_some_and(|levels| levels.read_only.is_some()), "{folder}: nothing else holds Read-only, so it needs runtime.tier_subcommands.read_only");
    }
    // Agent Browser, Playwright and Baku have too little that only reads
    // (`tools_with_too_little_to_read_offer_no_read_only`).
    for folder in ["agent-browser", "blender", "playwright"] {
        assert!(!all[folder].runtime.capability_tiers.contains(&CapabilityTier::ReadOnly), "{folder} offers no Read-only");
    }
    // OpenTofu has too little that only reads to call a level: a project is
    // reached by a leading `-chdir=` alone, and there even `state list` runs
    // the programs its files name.
    let tofu = &all["opentofu"].runtime;
    assert_eq!(tofu.capability_tiers, vec![CapabilityTier::Standard, CapabilityTier::Admin], "opentofu offers no Read-only");
    assert_eq!(tofu.tier_subcommands, None, "opentofu");
    // Every vdirsyncer command writes (`sync` both ways, `discover` its
    // cache and missing collections), and Google has no read-only CardDAV
    // scope: it offers no Read-only at all.
    let (vdirsyncer, _) = load("vdirsyncer");
    assert_eq!(vdirsyncer.runtime.capability_tiers, vec![CapabilityTier::Standard]);
}

/// The four lists `itm_01MAG52R4K8F0J2K36QKE5P7R6` added: everyday reads
/// run at Read-only; writes, and reads that print a credential or an app's
/// configuration, do not, and still run at Standard where not blocked.
#[test]
fn member_sign_in_read_only_lists_run_reads_alone() {
    let lists: &[ReadOnlyList] = &[
        (
            "azure",
            &[&["account", "show"], &["group", "list"], &["vm", "list-ip-addresses"], &["resource", "list", "--resource-type", "Microsoft.Web/sites"], &["webapp", "config", "hostname", "list", "--webapp-name", "w", "-g", "rg"], &["functionapp", "plan", "list"], &["staticwebapp", "show", "-n", "s"], &["apim", "show", "-n", "a", "-g", "rg"], &["policy", "state", "list", "-g", "rg"], &["policy", "state", "summarize"], &["policy", "assignment", "list"], &["appservice", "plan", "show", "-g", "rg", "-n", "p"], &["containerapp", "logs", "show", "-g", "rg", "-n", "ca1"], &["keyvault", "secret", "list", "--vault-name", "v"], &["ad", "group", "member", "list", "-g", "g"], &["ad", "user", "list", "--display-name", "a"], &["aks", "show", "-g", "rg", "-n", "c"], &["acr", "repository", "show-manifests", "-n", "a", "--repository", "r", "--detail"], &["keyvault", "show", "-n", "v"], &["webapp", "log", "deployment", "show", "-n", "w", "-g", "rg"], &["storage", "blob", "list", "-c", "c", "--account-name", "a", "--auth-mode", "login"]],
            &[
                &["group", "delete", "-n", "rg", "--yes"],
                &["vm", "delete", "-g", "rg", "-n", "vm"],
                &["vm", "run-command", "invoke", "-g", "rg", "-n", "vm"],
                &["aks", "command", "invoke", "-g", "rg", "-n", "c"],
                &["role", "assignment", "create", "--role", "Owner"],
                &["keyvault", "secret", "show", "--vault-name", "v", "-n", "s"],
                &["storage", "account", "keys", "list", "-n", "a"],
                &["webapp", "config", "appsettings", "list", "-n", "w", "-g", "rg"],
                &["containerapp", "show", "-n", "a", "-g", "rg", "--show-secrets"],
                &["vm", "show", "-g", "rg", "-n", "vm", "--include-user-data"],
                &["resource", "show", "--ids", "x"],
                // `apiProperties`: a search key and two connection strings.
                &["cognitiveservices", "account", "list"],
                &["cognitiveservices", "account", "show", "-n", "a", "-g", "rg"],
                // Debug logging's stored request and response.
                &["deployment", "operation", "group", "list", "-n", "d", "-g", "rg"],
                // Plain-string parameters and outputs, a template's SAS token.
                &["deployment", "group", "list", "-g", "rg"],
                &["deployment", "group", "show", "-n", "d", "-g", "rg"],
                &["deployment", "sub", "list"],
                &["deployment", "sub", "show", "-n", "d"],
                // `siteConfig`: a mounted share's `accessKey`, `machineKey`.
                &["webapp", "list"],
                &["webapp", "list", "--show-details"],
                &["webapp", "deployment", "slot", "list", "-n", "w", "-g", "rg"],
                &["functionapp", "list"],
                // An argument goes into the address as typed: a write on
                // another resource or Graph object, any resource's body, or
                // another host, which is then sent the member's token.
                &["ad", "group", "member", "check", "-g", "g", "--member-id", "../users/u/revokeSignInSessions?x="],
                &["policy", "assignment", "show", "-n", "a", "--scope", "/subscriptions/s/resourceGroups/rg/providers/Microsoft.Resources/deployments/d?api-version=2021-04-01&x="],
                &["lock", "show", "-n", "l", "-g", "rg", "--resource-name", "r", "--resource-type", "vm", "--namespace", "Microsoft.Compute", "--parent", "../../Microsoft.App/containerApps/ca1?api-version=2024-03-01&x="],
                &["acr", "manifest", "list-metadata", r"evil%2eexample\.azurecr.io/r"],
                &["acr", "manifest", "list-metadata", "-r", "a", "-n", "r"],
                // A recorded write's request body.
                &["monitor", "activity-log", "list"],
                &["monitor", "activity-log", "list", "-g", "rg", "--offset", "7d"],
                // A whole site configuration, an extension's settings, a
                // webhook's words, a rewrite rule's header values.
                &["webapp", "show", "-n", "w", "-g", "rg"],
                &["functionapp", "show", "-n", "f", "-g", "rg"],
                &["vm", "list"],
                &["vm", "list", "--show-details"],
                &["vmss", "list"],
                &["vmss", "list-instances", "-n", "s", "-g", "rg"],
                &["monitor", "metrics", "alert", "list"],
                &["monitor", "metrics", "alert", "show", "-n", "a", "-g", "rg"],
                &["network", "application-gateway", "list"],
                &["network", "application-gateway", "show", "-n", "g", "-g", "rg"],
                &["group"],
            ],
        ),
        (
            "aws",
            &[&["sts", "get-caller-identity"], &["s3", "ls"], &["ec2", "describe-instances"], &["logs", "tail", "/aws/lambda/x"], &["iam", "list-roles"], &["deploy", "list-applications"], &["deploy", "list-deployments"], &["cloudformation", "describe-stack-resources", "--stack-name", "s"], &["cloudformation", "list-stack-resources", "--stack-name", "s"]],
            &[
                &["ec2", "terminate-instances", "--instance-ids", "i-1"],
                &["s3", "rm", "s3://b", "--recursive"],
                &["s3", "cp", "s3://b/k", "k"],
                &["s3api", "get-object", "--bucket", "b", "--key", "k", "out"],
                &["iam", "attach-user-policy", "--user-name", "u"],
                &["secretsmanager", "get-secret-value", "--secret-id", "s"],
                &["ssm", "get-parameter", "--name", "p", "--with-decryption"],
                &["lambda", "invoke", "--function-name", "f", "out"],
                &["lambda", "list-functions"],
                &["lambda", "list-versions-by-function", "--function-name", "f"],
                &["ecs", "describe-tasks", "--tasks", "t"],
                // Log driver options, a test header's value, hook parameters.
                &["ecs", "describe-services", "--cluster", "c", "--services", "s"],
                &["apigateway", "get-stages", "--rest-api-id", "a"],
                &["apigateway", "get-resources", "--rest-api-id", "a", "--embed", "methods"],
                &["apigatewayv2", "get-stages", "--api-id", "a"],
                &["elbv2", "describe-rules", "--listener-arn", "l"],
                // Each resource's properties, an instance's user data among them.
                &["cloudformation", "describe-stack-events", "--stack-name", "s"],
                // Recorded request parameters: Batch's `SubmitJob` environment.
                &["cloudtrail", "lookup-events"],
                &["cloudtrail", "lookup-events", "--lookup-attributes", "AttributeKey=EventName,AttributeValue=SubmitJob"],
                // The service model's name, no command of the CLI's.
                &["codedeploy", "list-applications"],
                &["ec2"],
            ],
        ),
        (
            "vercel",
            &[&["whoami"], &["ls"], &["list"], &["inspect", "https://x.vercel.app"], &["logs", "https://x.vercel.app"], &["project", "ls"], &["promote", "status"]],
            &[
                &["deploy", "--prod"],
                &["remove", "app"],
                &["promote", "dpl_1"],
                &["rollback", "dpl_1"],
                &["project", "rm", "app"],
                &["alerts", "mute", "g"],
                &["api", "/v2/user", "-X", "DELETE"],
                &["env", "ls"],
                &["env", "pull"],
                &["project", "protection", "status"],
                &["teams", "members", "remove", "x"],
                // A folder's name is a deployment of it.
                &["site"],
            ],
        ),
        (
            "uber",
            &[&["auth", "status"], &["trips", "list"], &["trips", "receipt", "u"], &["rides", "estimate", "--from", "home", "--to", "work"], &["rides", "status"]],
            &[&["rides", "request", "--confirm", "rq_1"], &["rides", "cancel"], &["killswitch", "off"], &["logout"], &["auth", "refresh"], &["mcp"], &["rides"]],
        ),
    ];
    for (folder, reads, refused) in lists {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(&manifest.auth.ways()[0].test_args.iter().map(String::as_str).collect::<Vec<_>>())), "{folder}: its own sign-in test is a read");
        for words in *reads {
            let argv = strings(words);
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{folder}: {words:?} at Read-only");
            assert_eq!(refused_at(&manifest, CapabilityTier::ReadOnly, &argv), None, "{folder}: {words:?}");
            assert!(check_blocked_subcommands(&manifest, &argv).is_ok(), "{folder}: {words:?}");
        }
        for words in *refused {
            assert!(!manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "{folder}: {words:?} is not on its Read-only list");
            assert!(manifest.runtime.tier_allows(CapabilityTier::Standard, &strings(words)), "{folder}: {words:?}: Standard has no list");
        }
    }
    // Vercel links an unlinked folder under `--yes`, and makes the project
    // when there is none: a write behind a read. Uber's `--save` writes a file.
    let (vercel, _) = load("vercel");
    for argv in [&["project", "inspect", "--yes"][..], &["ls", "-y"], &["environments", "ls", "--YES"], &["promote", "status", "--yes=true"], &["list", "--confirm"]] {
        assert!(refused_at(&vercel, CapabilityTier::ReadOnly, &strings(argv)).is_some(), "vercel: {argv:?} at Read-only");
        assert_eq!(refused_at(&vercel, CapabilityTier::Standard, &strings(argv)), None, "vercel: {argv:?} at Standard");
    }
    let (uber, _) = load("uber");
    for save in [&["--save", "receipt.html"][..], &["--SAVE", "receipt.html"], &["--save=receipt.html"]] {
        let argv = [strings(&["trips", "receipt", "u"]), strings(save)].concat();
        assert!(refused_at(&uber, CapabilityTier::ReadOnly, &argv).is_some(), "uber: {argv:?} at Read-only");
        assert_eq!(refused_at(&uber, CapabilityTier::Standard, &argv), None, "uber: {argv:?} at Standard");
    }
    // Azure flags that show more, in every spelling az 2.94.1 takes: refused
    // at Read-only, left to Standard. `=` and any case too. A paging token
    // is base64 and holds the whole address of the next request, which no
    // rule on a value can read, so the flag itself is refused.
    let (azure, _) = load("azure");
    let page = "eyJuZXh0X2xpbmsiOiAiaHR0cHM6Ly9tYW5hZ2VtZW50LmF6dXJlLmNvbS94IiwgIm9mZnNldCI6IDB9";
    let held: &[(&[&str], &str, &str, &[&str])] = &[
        (&["policy", "state", "list"], "--expand", "--e", &["PolicyEvaluationDetails"]),
        (&["policy", "assignment", "list", "--max-items", "5"], "--next-token", "--n", &[page]),
        (&["network", "vnet", "list", "--max-items", "5"], "--next-token", "--n", &[page]),
    ];
    for (command, flag, from, values) in held {
        assert_eq!(refused_at(&azure, CapabilityTier::ReadOnly, &strings(command)), None, "azure: {command:?}");
        for value in *values {
            let spellings = (from.len()..=flag.len()).map(|end| flag[..end].to_owned()).chain([flag.to_uppercase()]).map(|spelling| vec![spelling, value.to_string()]);
            for words in spellings.chain([vec![format!("{flag}={value}")]]) {
                let argv = [strings(command), words].concat();
                assert!(azure.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "azure: {argv:?} is on the list, so the flag alone holds it");
                assert!(refused_at(&azure, CapabilityTier::ReadOnly, &argv).is_some(), "azure: {argv:?} at Read-only");
                assert_eq!(refused_at(&azure, CapabilityTier::Standard, &argv), None, "azure: {argv:?} at Standard");
            }
        }
    }
    // Their neighbours, and the same flags where they are safe, still run.
    for argv in [&["policy", "state", "list", "-g", "rg", "--filter", "complianceState eq 'NonCompliant'", "--top", "5"][..], &["policy", "state", "list", "--resource-group", "rg"], &["policy", "state", "summarize", "--resource-group", "rg"], &["policy", "assignment", "list", "--expand", "LatestDefinitionVersion"], &["provider", "show", "-n", "Microsoft.Web", "--expand", "resourceTypes/aliases"], &["resource", "list", "--resource-type", "Microsoft.Web/sites"], &["storage", "blob", "show", "-c", "c", "-n", "b", "--account-name", "a"], &["storage", "queue", "list", "--account-name", "a", "--timeout", "5"], &["storage", "account", "show", "-n", "a"]] {
        assert!(azure.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(argv)), "azure: {argv:?} at Read-only");
        assert_eq!(refused_at(&azure, CapabilityTier::ReadOnly, &strings(argv)), None, "azure: {argv:?}");
    }
    // `aws logs --unmask` shows what a data protection policy masks, and a
    // whole-input document can carry it: both refused at Read-only, in every
    // spelling argparse takes, on both commands that read events.
    let (aws, _) = load("aws");
    let shortened = |flag: &str, from: &str| (from.len()..=flag.len()).map(|end| flag[..end].to_owned()).collect::<Vec<_>>();
    let unmask = [shortened("--unmask", "--u"), shortened("--cli-input-json", "--cli-input-j"), shortened("--cli-input-yaml", "--cli-input-y"), strings(&["--UNMASK", "--unmask=true", "--cli-input-json={\"unmask\":true}", "--cli-input-yaml=unmask:true"])].concat();
    for read in [&["logs", "filter-log-events", "--log-group-name", "g"][..], &["logs", "get-log-events", "--log-group-name", "g", "--log-stream-name", "s"]] {
        assert_eq!(refused_at(&aws, CapabilityTier::ReadOnly, &strings(read)), None, "aws: {read:?}");
        for spelling in &unmask {
            let argv = [strings(read), vec![spelling.clone()]].concat();
            assert!(refused_at(&aws, CapabilityTier::ReadOnly, &argv).is_some(), "aws: {argv:?} at Read-only");
            assert_eq!(refused_at(&aws, CapabilityTier::Standard, &argv), None, "aws: {argv:?} at Standard");
        }
    }
    let tail = strings(&["logs", "tail", "g", "--cli-input-json", "{\"unmask\":true}"]);
    assert!(refused_at(&aws, CapabilityTier::ReadOnly, &tail).is_some(), "aws: the input flags are refused on every `logs` command");
    // A paging token is decoded to JSON and its keys copied into the request
    // (here `{"unmask": true}`), so it carries `unmask` too. Plain paging,
    // and a time range, still run.
    let token = "eyJ1bm1hc2siOiB0cnVlfQ==";
    let events = strings(&["logs", "filter-log-events", "--log-group-name", "g"]);
    let tokens = shortened("--starting-token", "--starti").into_iter().map(|flag| vec![flag, token.to_owned()]).chain([vec![format!("--starting-token={token}")], vec!["--STARTING-TOKEN".to_owned(), token.to_owned()]]);
    for words in tokens {
        let argv = [events.clone(), words].concat();
        assert!(refused_at(&aws, CapabilityTier::ReadOnly, &argv).is_some(), "aws: {argv:?} at Read-only");
        assert_eq!(refused_at(&aws, CapabilityTier::Standard, &argv), None, "aws: {argv:?} at Standard");
    }
    for words in [&["--no-paginate", "--next-token", "t"][..], &["--start-time", "1", "--end-time", "2"], &["--start-from-head"]] {
        assert_eq!(refused_at(&aws, CapabilityTier::ReadOnly, &[events.clone(), strings(words)].concat()), None, "aws: {words:?}");
    }
    // Both clouds' own example calls run at Read-only.
    for (folder, manifest) in [("aws", &aws), ("azure", &azure)] {
        for example in &manifest.agent_hints.quick_examples {
            let argv = example_argv(manifest, example).unwrap_or_else(|| panic!("{folder}: {example:?} runs its program"));
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{folder}: {example:?} is on its Read-only list");
            assert_eq!(refused_at(manifest, CapabilityTier::ReadOnly, &argv), None, "{folder}: {example:?}");
        }
    }
    // `--debug` logs `az ad`'s requests and answers: refused at every level,
    // on every command, in every spelling. A longer option is not it.
    let debug = "--debug";
    for spelling in ("--d".len()..=debug.len()).map(|end| debug[..end].to_owned()).chain(["--DEBUG".to_owned()]) {
        for argv in [strings(&["ad", "user", "list", &spelling]), strings(&[&spelling, "group", "list"])] {
            for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
                assert!(refused_at(&azure, tier, &argv).is_some(), "azure: {argv:?} at {tier:?}");
            }
        }
    }
    for argv in [&["network", "lb", "show", "--detail-level", "Basic"][..], &["storage", "blob", "list", "--delimiter", "/"], &["group", "show", "--name", "rg"], &["policy", "assignment", "list", "-d"]] {
        assert_eq!(refused_at(&azure, CapabilityTier::ReadOnly, &strings(argv)), None, "azure: {argv:?}");
    }
}

/// Why `argv` is refused for a caller at `tier` by any rule on its words,
/// read in the hub's order; `None` when it runs.
fn why_refused_at(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[String]) -> Option<String> {
    check_blocked_subcommands(manifest, argv)
        .and_then(|()| check_blocked_flags_for_tier(manifest, tier, argv))
        .and_then(|()| check_blocked_arg_prefixes_for_tier(manifest, tier, argv))
        .and_then(|()| check_blocked_arg_substrings(manifest, argv))
        .and_then(|()| check_blocked_flag_value_substrings(manifest, Some(tier), argv))
        .and_then(|()| check_flag_value_hosts(manifest, Some(tier), argv))
        .and_then(|()| check_blocked_dotted_flags(manifest, argv))
        .err()
        .map(|err| err.to_string())
}

/// A command, a flag, its shortest spelling, a value that runs, and values
/// that do not.
type FlagValueCase<'a> = (&'a [&'a str], &'a str, &'a str, &'a str, &'a [&'a str]);

/// `itm_01MAHTPYF76BHNARA749RRZGB3`: azure-cli 2.94.1 writes some values into
/// the address it calls as typed. At Read-only none of them, on a listed
/// command, reaches another resource; at every level none sends the member's
/// token to a host Azure does not run. Each call below was run on 2.94.1 with
/// a made-up sign-in and every request caught, and reached what it names.
#[test]
fn azures_values_never_aim_a_call_elsewhere() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (azure, _) = load("azure");
    let vm = "/subscriptions/s/resourceGroups/rg1/providers/Microsoft.Compute/virtualMachines/vm1";
    let up = "../../Microsoft.App/containerApps/ca1?api-version=2024-03-01&x=";
    let deallocate = format!("{vm}/deallocate?api-version=2024-07-01&x=/y");
    let states = "/subscriptions/s/resourceGroups/rg1/providers/Microsoft.PolicyInsights/policyStates/latest/queryResults?$expand=PolicyEvaluationDetails&x=/y";
    let body = format!("{vm}?api-version=2024-07-01&x=");
    let read_only: &[FlagValueCase<'_>] = &[
        (&["ad", "user", "show"], "--id", "--i", "ada_example.com#EXT#@t.onmicrosoft.com", &["../applications/a?$select=key%43redentials", "u/manager", "u%2fmanager", ".."]),
        (&["role", "assignment", "list"], "--scope", "--sc", vm, &[&body, "/subscriptions/s/resourceGroups/rg1#", "/subscriptions/s/%2e%2e/x"]),
        (&["role", "assignment", "list"], "--resource-group", "--re", "rg", &["rg/providers/Microsoft.Web/sites/x?x=", "rg/../x"]),
        (&["role", "definition", "list"], "--scope", "--sc", vm, &[&body]),
        (&["role", "definition", "list"], "--resource-group", "--r", "rg", &["rg/providers/Microsoft.Web/sites/x?x="]),
        (&["tag", "list"], "--resource-id", "--r", vm, &[&body, "/subscriptions/s/%2e%2e/x"]),
        (&["lock", "list", "-g", "rg"], "--parent", "--p", "servers/s1", &[up, "servers/s1?x="]),
        (&["lock", "list", "-g", "rg", "--resource-name", "n"], "--resource-type", "--resource-t", "Microsoft.Compute/virtualMachines", &["Microsoft.Compute/virtualMachines?x="]),
        (&["lock", "list"], "--resource-name", "--resource-n", vm, &["/subscriptions/s/resourceGroups/rg/providers/Microsoft.X/y/zz/INJ?inj=1&x=/y"]),
        (&["monitor", "metrics", "list", "--metrics", "CPU"], "--resource", "--resource", vm, &[&body]),
        (&["monitor", "metrics", "list-definitions"], "--resource", "--resource", vm, &[&body]),
        (&["monitor", "metrics", "list", "--resource", "vm1"], "--resource-type", "--resource-t", "Microsoft.Compute/virtualMachines", &["virtualMachines?x="]),
        (&["monitor", "metrics", "list", "--resource", "vm1"], "--resource-parent", "--resource-p", "servers/s1", &["a/b?x="]),
        (&["monitor", "metrics", "list", "--resource", "vm1"], "--resource-namespace", "--resource-n", "Microsoft.Compute", &["Microsoft.Compute?x=", "../x"]),
        (&["monitor", "metrics", "list", "--resource", "vm1"], "--resource-group", "--resource-g", "rg", &["rg?x=", "rg/../x"]),
        (&["webapp", "log", "deployment", "list", "-g", "rg"], "--name", "--n", "w", &["../settings?x="]),
        (&["webapp", "log", "deployment", "show", "-n", "w", "-g", "rg"], "--deployment-id", "--dep", "d1", &["../settings?x=", "../vfs/site/wwwroot/appsettings.json?x="]),
        (&["acr", "repository", "show", "-n", "a"], "--repository", "--rep", "team/app", &["../x?y=", "r%2f..%2fx"]),
        (&["acr", "repository", "show", "-n", "a"], "--image", "--i", "team/app@sha256:ab", &["../x?y="]),
        (&["policy", "state", "list"], "--resource", "--resource", vm, &[&deallocate, states]),
        (&["policy", "state", "summarize"], "--resource", "--resource", vm, &[&deallocate, states]),
        (&["policy", "state", "list", "--resource", "vm1"], "--parent", "--pa", "servers/s1", &["servers/s1?x="]),
        (&["policy", "state", "list", "--resource", "vm1"], "--namespace", "--n", "Microsoft.Compute", &["Microsoft.Compute/a?x="]),
        (&["policy", "state", "list", "--resource", "vm1"], "--resource-type", "--resource-t", "virtualMachines", &["virtualMachines?x="]),
        (&["appservice", "plan", "show", "-g", "rg"], "--name", "--n", "p", &[up]),
        (&["appservice", "plan", "show", "-n", "p"], "--resource-group", "--r", "rg", &["rg/x?x="]),
        (&["appservice", "plan", "show"], "--ids", "--i", "/subscriptions/s/resourceGroups/rg/providers/Microsoft.Web/serverfarms/p", &["/subscriptions/s/resourceGroups/rg/providers/Microsoft.Web/serverfarms/p?x="]),
        (&["containerapp", "logs", "show", "-g", "rg"], "--name", "--n", "ca1", &["ca1/stop?api-version=2024-03-01&x="]),
        (&["containerapp", "logs", "show", "-n", "ca1"], "--resource-group", "--res", "rg", &["rg/x?x="]),
        (&["containerapp", "logs", "show", "-g", "rg", "-n", "ca1"], "--revision", "--rev", "ca1--r1", &["r1/restart?x="]),
        (&["containerapp", "logs", "show", "-g", "rg", "-n", "ca1"], "--replica", "--rep", "ca1--r1-x", &["r1?x="]),
        (&["containerapp", "logs", "show", "-g", "rg", "-n", "ca1"], "--container", "--co", "c1", &["c1?x=", "../x", "c/y"]),
    ];
    let spelt = |flag: &str, from: &str, value: &str| -> Vec<Vec<String>> {
        let whole = (from.len()..=flag.len()).map(|end| flag[..end].to_owned()).chain([flag.to_uppercase()]);
        whole.flat_map(|name| [vec![format!("{name}={value}")], vec![name, value.to_owned()]]).collect()
    };
    for (command, flag, from, good, bad) in read_only {
        for words in spelt(flag, from, good) {
            let argv = [strings(command), words].concat();
            assert!(azure.runtime.tier_allows(ReadOnly, &argv), "{argv:?} is on the list");
            // `--n` alone is also how az reads `--next-token`.
            if !argv.iter().any(|word| word.eq_ignore_ascii_case("--n") || word.to_ascii_lowercase().starts_with("--n=")) {
                assert_eq!(why_refused_at(&azure, ReadOnly, &argv), None, "{argv:?}");
            }
        }
        for value in *bad {
            for words in spelt(flag, from, value) {
                let argv = [strings(command), words].concat();
                assert!(why_refused_at(&azure, ReadOnly, &argv).is_some(), "{argv:?} at Read-only");
                let at_standard = why_refused_at(&azure, Standard, &argv);
                // `keyCredentials` is refused at every level, and its
                // percent-escaped spelling is read as it.
                if value.contains("key%43redentials") {
                    assert!(at_standard.is_some_and(|why| why.contains("keycredentials")), "{argv:?} at Standard");
                } else {
                    assert_eq!(at_standard, None, "{argv:?} at Standard: the member's own rights, on Azure's own host");
                }
            }
        }
    }
    for argv in [&["appservice", "plan", "show", "-g", "rg", "-n", up][..], &["appservice", "plan", "show", "-g", "rg", "-n../x"], &["containerapp", "logs", "show", "-n", "a", "-g", "rg/x?y="], &["role", "assignment", "list", "-g=rg/x"], &["acr", "repository", "show", "-n", "a", "-t", "../x"], &["appservice", "plan", "show", "--ids", "/subscriptions/s/a", "/subscriptions/s/b?x="], &["appservice", "plan", "show", "--ids", "/subscriptions/s/a", "-1", "/subscriptions/s/b?x="], &["appservice", "plan", "show", "--ids", "/subscriptions/s/a", " --x", "/subscriptions/s/b?x="]] {
        assert!(why_refused_at(&azure, ReadOnly, &strings(argv)).is_some(), "{argv:?} at Read-only");
    }
    // az joins the `--ids` words from a lone `[` to its `]` into one JSON text,
    // so the ID can sit in a word that reads as another flag with its value
    // (`--zz=a b...`). The `[` is what is refused, however the flag is spelt.
    let hidden = r#"--zz=a b","id":"/subscriptions/s/resourceGroups/rg?api-version=2021-04-01&x=/providers/Microsoft.Web/serverfarms/p"}"#;
    let plan = "/subscriptions/s/resourceGroups/rg/providers/Microsoft.Web/serverfarms/p";
    for ids in [&["--ids", "[", r#"{"x":""#, hidden, "]"][..], &["--ids=[", r#"{"x":""#, hidden, "]"], &["--i", "[", r#"{"x":""#, hidden, "]"], &["--ids", plan, "[", r#"{"x":""#, hidden, "]"]] {
        let argv = [strings(&["appservice", "plan", "show"]), strings(ids)].concat();
        assert!(why_refused_at(&azure, ReadOnly, &argv).is_some_and(|why| why.contains("`[`")), "{argv:?} at Read-only");
        assert_eq!(why_refused_at(&azure, Standard, &argv), None, "{argv:?} at Standard");
    }
    assert_eq!(why_refused_at(&azure, ReadOnly, &strings(&["appservice", "plan", "show", "--ids", plan, plan])), None, "several plain IDs");

    // An `@<file>` word holds what the file does, past every rule above:
    // refused at Read-only, in use at Standard.
    for argv in [&["policy", "state", "list", "@/tmp/f"][..], &["ad", "user", "show", "--id", "@f"], &["ad", "user", "show", "--id=@f"], &["tag", "list", "@f"]] {
        assert!(why_refused_at(&azure, ReadOnly, &strings(argv)).is_some_and(|why| why.contains("starting with `@`")), "{argv:?} at Read-only");
        assert_eq!(why_refused_at(&azure, Standard, &strings(argv)), None, "{argv:?} at Standard");
    }
    assert_eq!(why_refused_at(&azure, ReadOnly, &strings(&["ad", "user", "show", "--id", "ada@example.com"])), None);
    for argv in [&["deployment", "group", "create", "-g", "rg", "--parameters", "@params.json"][..], &["webapp", "config", "appsettings", "set", "-n", "w", "--settings", "K=@Microsoft.KeyVault(SecretUri=x)"]] {
        assert_eq!(why_refused_at(&azure, Standard, &strings(argv)), None, "{argv:?}");
    }
    assert!(why_refused_at(&azure, Standard, &strings(&["group", "list", "@-"])).is_some(), "stdin is refused at every level still");

    // The member's token goes to Azure's hosts alone, whatever the level.
    let name = ["evil.example?", "evil.example#", "evil.example/", "evil.example:443/", r"evil%2eexample\", r"evil.example\", "evil.example\t/"];
    let address = ["https://evil.example/a/b", "evil.example", "HTTPS://evil.example", "http://evil.example", "https://x.vault.azure.net@evil.example", r"https://evil.example\.vault.azure.net", "https://evil.example?.core.windows.net", "https://evil.example#.batch.azure.com", "https://evil.example/.azconfig.io"];
    let everywhere: &[FlagValueCase<'_>] = &[
        (&["keyvault", "secret", "list"], "--vault-name", "--va", "my-vault", &name),
        (&["keyvault", "certificate", "show", "-n", "c"], "--vault-name", "--va", "my-vault", &name),
        (&["keyvault", "key", "list"], "--hsm-name", "--hs", "my-hsm", &name),
        (&["keyvault", "secret", "show"], "--id", "--i", "https://my-vault.vault.azure.net/secrets/s/v1", &address),
        (&["keyvault", "key", "show"], "--id", "--i", "https://my-hsm.managedhsm.azure.net/keys/k", &address),
        (&["keyvault", "certificate", "list"], "--id", "--i", "https://my-vault.vault.azure.net", &address),
        (&["keyvault", "setting", "list"], "--id", "--i", "https://my-hsm.managedhsm.azure.net", &address),
        (&["keyvault", "role", "assignment", "list"], "--id", "--i", "https://my-hsm.managedhsm.azure.net", &address),
        (&["storage", "container", "list", "--auth-mode", "login"], "--blob-endpoint", "--b", "https://acct.blob.core.windows.net", &address),
        (&["storage", "blob", "show", "--auth-mode", "login"], "--blob-url", "--blob-u", "https://acct.blob.core.windows.net/c/b?snapshot=x", &address),
        (&["storage", "queue", "list", "--auth-mode", "login"], "--queue-endpoint", "--queu", "https://acct.queue.core.windows.net/", &address),
        (&["storage", "table", "list", "--auth-mode", "login"], "--table-endpoint", "--t", "https://acct.table.core.windows.net", &address),
        (&["storage", "share", "list"], "--file-endpoint", "--f", "https://acct.z1.file.storage.azure.net", &address),
        (&["storage", "file", "upload", "--source", "f", "--auth-mode", "login", "--enable-file-backup-request-intent"], "--file-url", "--file-u", "https://acct.file.core.windows.net/share/f.txt", &address),
        (&["storage", "logging", "show", "--account-name", "a"], "--service-endpoint", "--service-", "https://acct.blob.core.windows.net", &address),
        (&["storage", "metrics", "update", "--services", "b"], "--service-endpoint", "--service-", "https://acct.blob.core.windows.net", &address),
        (&["storage", "cors", "list", "--account-name", "a"], "--service-endpoint", "--service-", "https://acct.queue.core.windows.net/", &address),
        (&["cosmosdb", "database", "list", "-n", "a", "-g", "rg"], "--url-connection", "--u", "https://acct.documents.azure.com:443/", &address),
        (&["cosmosdb", "collection", "show", "-n", "a"], "--url-connection", "--u", "https://acct.documents.azure.com", &address),
        (&["storage", "account", "encryption-scope", "list", "--account-name", "a"], "--marker", "--mar", "https://management.azure.com/subscriptions/s/x?$skipToken=y", &address),
        (&["synapse", "notebook", "list"], "--workspace-name", "--w", "my-workspace", &name),
        (&["dls", "fs", "list", "--path", "/"], "--account", "--ac", "mylake", &name),
        (&["batch", "pool", "list"], "--account-endpoint", "--account-e", "https://acct.westus.batch.azure.com", &address),
        (&["appconfig", "kv", "list", "--auth-mode", "login"], "--endpoint", "--e", "https://my-config.azconfig.io", &address),
        (&["appconfig", "kv", "import", "-s", "appconfig"], "--src-endpoint", "--src-e", "https://my-config.azconfig.io", &address),
        (&["appconfig", "kv", "export", "-d", "appconfig"], "--dest-endpoint", "--dest-e", "https://my-config.azconfig.io", &address),
        (&["vm", "secret", "add", "-g", "rg", "-n", "vm"], "--keyvault", "--k", "/subscriptions/s/resourceGroups/rg/providers/Microsoft.KeyVault/vaults/v", &["evil.example?", "evil.example#", r"evil%2eexample\"]),
    ];
    for (command, flag, from, good, bad) in everywhere {
        for tier in [ReadOnly, Standard, Admin] {
            for words in spelt(flag, from, good) {
                assert_eq!(why_refused_at(&azure, tier, &[strings(command), words.clone()].concat()), None, "{command:?} {words:?} at {tier:?}");
            }
            for words in bad.iter().flat_map(|value| spelt(flag, from, value)) {
                let why = why_refused_at(&azure, tier, &[strings(command), words.clone()].concat());
                assert!(why.as_ref().is_some_and(|why| !why.contains("evil")), "{command:?} {words:?} at {tier:?}: {why:?}");
            }
        }
    }
    // The registry given as an address, without a flag, skips az's check of
    // its name; given by `-r` it does not.
    for argv in [&["acr", "manifest", "list-metadata", r"evil%2eexample\.azurecr.io/r"][..], &["acr", "manifest", "show", "evil#x.azurecr.io/r:t"], &["acr", "manifest", "delete", "-y", "3232235777?.azurecr.io/r:t"], &["acr", "manifest", "metadata", "show", "-o", "json", "reg.azurecr.io/r:t"]] {
        assert!(why_refused_at(&azure, Standard, &strings(argv)).is_some(), "{argv:?}");
    }
    for argv in [&["acr", "manifest", "show", "-r", "myreg", "-n", "team/app:v1"][..], &["acr", "build", "-r", "myreg", "-t", "myreg.azurecr.io/app:v1", "."], &["keyvault", "private-endpoint-connection", "show", "--id", "/subscriptions/s/x"], &["storage", "blob", "upload", "--file", "a/b", "-c", "c", "-n", "x/y?z"], &["keyvault", "secret", "set", "--vault-name", "v", "-n", "s", "--value", "a/b?c#d%"], &["keyvault", "secret", "set", "--vault-name", "v", "-n", "s", "--value=a / b"], &["storage", "logging", "update", "--services", "b", "--log", "r", "--retention", "7"], &["storage", "file", "upload", "--file-mode", "0644"], &["cosmosdb", "sql", "container", "create", "--u", "@policy.json"]] {
        assert_eq!(why_refused_at(&azure, Standard, &strings(argv)), None, "{argv:?}");
    }
}

/// `itm_01MB70ZEN3W2X76TG9C72J8QW6`: what the rule on a word with a line break
/// costs Azure, as its `AUDIT.md` says. Joined to its own flag and right after
/// a vault's name or address, such a value is read as that one's; as two
/// words, or behind another flag, it runs.
#[test]
fn azure_refuses_a_joined_value_over_several_lines_right_after_a_vault() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (azure, _) = load("azure");
    let pem = "-----BEGIN PRIVATE KEY-----\nMIIEvQ/IBADANB+gkq==\n-----END PRIVATE KEY-----\n";
    let policy = "{\n  \"issuerParameters\": {\"name\": \"Self\"}\n}";
    let query = "[\n  ?enabled].{name: name}";
    let vault = "https://my-vault.vault.azure.net/secrets/s";
    let set = &["keyvault", "secret", "set"][..];
    let create = &["keyvault", "certificate", "create", "-n", "c"][..];
    let list = &["keyvault", "secret", "list"][..];
    let cases = [
        (set, "--vault-name", "my-vault", "--value", pem),
        (create, "--vault-name", "my-vault", "--policy", policy),
        (list, "--vault-name", "my-vault", "--query", query),
        (set, "--id", vault, "--value", pem),
        (set, "--id", vault, "--value", "a\nb"),
        (set, "--id", vault, "--value", "a\tb"),
    ];
    for (command, held, named, flag, value) in cases {
        let (joined, held_joined) = (format!("{flag}={value}"), format!("{held}={named}"));
        let (joined, held_joined) = (joined.as_str(), held_joined.as_str());
        for tier in [ReadOnly, Standard, Admin] {
            for vault in [&[held, named][..], &[held_joined]] {
                let why = why_refused_at(&azure, tier, &strings(&[command, vault, &[joined]].concat()));
                assert!(why.as_ref().is_some_and(|why| why.contains(&format!("`{held}`"))), "{command:?} {vault:?} {joined:?} at {tier:?}: {why:?}");
                for fine in [&[vault, &[flag, value]].concat()[..], &[vault, &["--subscription", "s", joined]].concat(), &[&[joined], vault].concat()] {
                    assert_eq!(why_refused_at(&azure, tier, &strings(&[command, fine].concat())), None, "{command:?} {fine:?} at {tier:?}");
                }
            }
        }
    }
    // The order `AUDIT.md` gives, and values that hold nothing a vault's name
    // may not.
    for argv in [&["keyvault", "secret", "set", "--vault-name", "v", "--name", "s", &format!("--value={pem}")][..], &["keyvault", "secret", "set", "--name", "s", "--vault-name", "v", "--value=a\nb"], &["keyvault", "secret", "list", "--vault-name", "v", "--query=[\n].name"]] {
        assert_eq!(why_refused_at(&azure, Standard, &strings(argv)), None, "{argv:?}");
    }
}

/// Only Azure and Hugging Face name the rules on a flag's value: a new one is
/// looked at here.
#[test]
fn only_azure_and_hugging_face_hold_flag_values_and_hosts() {
    let named: Vec<String> = every_built_in().into_iter().filter(|(_, manifest)| !(manifest.runtime.blocked_flag_value_substrings.is_empty() && manifest.runtime.flag_value_hosts.is_empty() && manifest.runtime.tier_blocked_arg_prefixes.is_empty())).map(|(folder, _)| folder).collect();
    assert_eq!(named, strings(&["azure", "huggingface"]));
}

/// `itm_01MAGMPQAF4YGT20F68XZFDRYD`: at Read-only Bitwarden and OpenBao name
/// what they keep and never print a secret, and iMessage reads and never
/// sends. What is refused there still runs at Standard, or is blocked.
#[test]
fn vaults_and_messages_only_read_at_read_only() {
    let lists: &[ReadOnlyList] = &[
        (
            "bitwarden",
            &[&["status"], &["sync"], &["sync", "--last"], &["list", "folders", "--search", "work"], &["list", "collections"], &["list", "org-members", "--organizationid", "o"], &["get", "folder", "f"], &["get", "template", "item"]],
            &[
                &["create", "item", "e30="],
                &["edit", "item", "i", "e30="],
                &["delete", "item", "i", "--permanent"],
                &["restore", "item", "i"],
                &["archive", "item", "i"],
                &["move", "i", "o", "e30="],
                &["share", "i", "o", "e30="],
                &["confirm", "org-member", "m", "--organizationid", "o"],
                &["import", "bitwardencsv", "in.csv"],
                &["export", "--raw"],
                &["send", "words"],
                &["send", "create", "e30="],
                &["send", "remove-password", "s"],
                // Each item whole, its password and TOTP seed among it.
                &["list", "items"],
                &["list", "items", "--search", "github"],
                &["list", "Items"],
                &["get", "item", "i"],
                &["get", "password", "github.com"],
                &["get", "totp", "github.com"],
                &["get", "notes", "i"],
                &["get", "username", "i"],
                &["get", "exposed", "i"],
                &["get", "attachment", "a", "--itemid", "i", "--raw"],
                // A Send's key and access link, and what one holds.
                &["send", "list"],
                &["send", "get", "s"],
                &["send", "receive", "https://send.example/#a/b"],
                &["receive", "https://send.example/#a/b"],
                &["report", "password-health"],
                &["unlock", "--raw"],
                &["login", "--apikey"],
                &["generate"],
                &["list"],
                &["get"],
                &["--raw", "list", "folders"],
            ],
        ),
        (
            "openbao",
            &[&["status", "-format=json"], &["list", "secret/metadata/app"], &["scan", "secret/metadata"], &["list", "-format=json", "pki/certs"], &["secrets", "list", "-detailed"], &["policy", "list"], &["token", "capabilities", "secret/data/app"], &["lease", "lookup", "database/creds/r/x"], &["operator", "raft", "list-peers"], &["operator", "raft", "autopilot", "state"], &["path-help", "secret"]],
            &[
                &["write", "secret/data/app", "a=b"],
                &["patch", "secret/data/app", "a=b"],
                &["delete", "secret/data/app"],
                &["kv", "put", "-mount=secret", "app", "a=b"],
                &["kv", "delete", "-mount=secret", "app"],
                &["kv", "metadata", "delete", "-mount=secret", "app"],
                &["token", "create"],
                &["token", "revoke", "-self"],
                &["lease", "revoke", "x"],
                &["policy", "write", "p", "p.hcl"],
                &["policy", "fmt", "p.hcl"],
                &["secrets", "enable", "kv"],
                &["operator", "seal"],
                &["operator", "generate-root", "-init"],
                &["operator", "raft", "snapshot", "save", "out"],
                &["operator", "raft", "autopilot", "set-config"],
                &["pki", "issue", "a", "b"],
                &["ssh", "u@h"],
                &["read", "secret/data/app"],
                // A read that makes a login.
                &["read", "database/creds/r"],
                &["kv", "get", "-mount=secret", "app"],
                &["unwrap", "s.x"],
                // The token in use.
                &["token", "lookup"],
                &["print", "token"],
                // A typed path goes into a read's address as it is: this
                // one printed the secret on 2.7.3.
                &["kv", "metadata", "get", "-mount=secret", "-format=json", "../../data/app"],
                // Each reads its mount first, the typed path in the address.
                &["kv", "list", "-mount=secret", "app/"],
                &["kv", "list", "../../../../database/creds/r"],
                &["kv", "list", "-mount=../../../../database/creds/r"],
                &["kv", "scan", "secret/"],
                &["kv", "scan", "../../../../database/creds/r"],
                &["kv", "scan", "-mount=../../../../database/creds/r", "x"],
                &["policy", "read", "../../../database/creds/r"],
                &["plugin", "info", "secret", "../../../../database/creds/r"],
                &["audit", "list", "-detailed"],
                &["debug"],
                &["monitor"],
                &["kv"],
                &["operator"],
                &["-format=json", "status"],
            ],
        ),
        (
            "imessage",
            &[&["chats", "--limit", "1", "--json"], &["group", "--chat-id", "1"], &["history", "--chat-id", "1", "--attachments"], &["search", "--query", "dinner"], &["watch", "--json"], &["status"], &["stats", "--media"], &["scheduled", "list"], &["chat-background", "status", "--chat-id", "1"], &["completions", "llm"]],
            &[&["send", "--to", "+15555550100", "--text", "hi"], &["send", "--chat-id", "1", "--file", "a.png"], &["scheduled"], &["chat-background"], &["--json", "chats"]],
        ),
    ];
    for (folder, reads, refused) in lists {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        for words in *reads {
            let argv = strings(words);
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{folder}: {words:?} at Read-only");
            assert_eq!(refused_at(&manifest, CapabilityTier::ReadOnly, &argv), None, "{folder}: {words:?}");
            assert!(check_blocked_subcommands(&manifest, &argv).is_ok(), "{folder}: {words:?}");
        }
        for words in *refused {
            assert!(!manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "{folder}: {words:?} is not on its Read-only list");
            assert!(manifest.runtime.tier_allows(CapabilityTier::Standard, &strings(words)), "{folder}: {words:?}: Standard has no list");
        }
        // AUDIT.md prints the same list, under the same number.
        let listed = manifest.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.clone()).unwrap();
        let named: Vec<String> = listed.iter().map(|command| format!("`{}`", command.join(" "))).collect();
        let audit = std::fs::read_to_string(integrations_dir().join(folder).join("AUDIT.md")).unwrap();
        assert!(audit.contains(&format!("\n{} commands: {}.\n", listed.len(), named.join(", "))), "{folder}: AUDIT.md's Read-only list is the manifest's");
    }
    // Every iMessage command is a read, `send` or blocked: `watch`, its
    // trigger's command, is a read.
    let (messages, _) = load("imessage");
    assert!(messages.runtime.tier_allows(CapabilityTier::ReadOnly, &messages.triggers[0].command_args));
    // A wrapped answer is a token the server mints. Both dashes, `=` and
    // any case. The header that asks for the same is refused at every level
    // (`flags_that_reach_the_machine_or_a_token_are_refused_above_read_only`).
    let (openbao, _) = load("openbao");
    for read in [&["list"][..], &["scan"], &["policy", "list"], &["status"]] {
        for flag in [&["-wrap-ttl=5m"][..], &["--wrap-ttl", "5m"], &["-WRAP-TTL=5m"]] {
            let argv = [strings(read), strings(flag), strings(&["secret/metadata"])].concat();
            assert!(openbao.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{argv:?} is on the list, so the flag alone holds it");
            assert!(refused_at(&openbao, CapabilityTier::ReadOnly, &argv).is_some(), "{argv:?} at Read-only");
            assert_eq!(refused_at(&openbao, CapabilityTier::Standard, &argv), None, "{argv:?} at Standard");
        }
        // Its CLI edits the member's shell startup file for these, after any
        // command: refused at every level.
        for flag in ["-autocomplete-install", "--autocomplete-install", "-autocomplete-uninstall", "--autocomplete-uninstall"] {
            let argv = [strings(read), strings(&[flag])].concat();
            for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
                assert!(refused_at(&openbao, tier, &argv).is_some(), "{argv:?} at {tier:?}");
            }
        }
    }
}

/// `itm_01MAKFTZASDR5QAC7JQZCZE7GG`: Docker, Helm, WP-CLI and NotesMD sign
/// in to nothing that could hold them to reading, so a profile kept at
/// Read-only ran `docker rm` and `helm uninstall`. Each now lists its reads.
/// What else is refused there still runs at Standard, or is blocked. The
/// same for Alibaba Cloud and Resend, whose keys Pill cannot tell to be
/// read-only, and marimo (`itm_01MAVMSXF26QZS26984YNN1YES`).
#[test]
fn tools_with_no_vendor_to_hold_them_only_read_at_read_only() {
    let lists: &[ReadOnlyList] = &[
        (
            "docker",
            &[&["version", "--format", "json"], &["ps", "-a", "--format", "json"], &["container", "ls", "--size"], &["images"], &["image", "ls", "--no-trunc"], &["logs", "--tail", "200", "-t", "box"], &["container", "logs", "-f", "box"], &["stats", "--no-stream", "--no-trunc"], &["port", "box"], &["diff", "box"], &["system", "df"], &["search", "alpine"], &["network", "ls"], &["volume", "ls"], &["context", "show"], &["plugin", "ls"], &["node", "ps"], &["service", "ps", "web", "--no-trunc"], &["service", "logs", "web"], &["stack", "services", "s"], &["secret", "ls"], &["config", "ls"]],
            &[
                &["rm", "-f", "box"],
                &["container", "rm", "box"],
                &["container", "prune", "-f"],
                &["run", "--rm", "alpine"],
                &["exec", "box", "env"],
                &["stop", "box"],
                &["kill", "box"],
                &["update", "--restart=no", "box"],
                &["build", "."],
                &["pull", "alpine"],
                &["push", "me/app"],
                &["rmi", "alpine"],
                &["image", "prune", "-a"],
                &["volume", "rm", "data"],
                &["volume", "prune", "-f"],
                &["network", "rm", "n"],
                &["system", "prune", "-af", "--volumes"],
                &["plugin", "rm", "p"],
                &["context", "rm", "c"],
                &["service", "update", "web"],
                &["stack", "deploy", "-c", "c.yaml", "s"],
                &["stack", "config", "-c", "c.yaml"],
                &["secret", "create", "s", "-"],
                &["swarm", "leave", "--force"],
                // An image, a container's files or a context, copied out.
                &["save", "-o", "a.tar", "alpine"],
                &["export", "box"],
                &["cp", "box:/etc/passwd", "."],
                &["context", "export", "c"],
                // Variables, command lines, a config's content and join keys.
                &["inspect", "box"],
                &["container", "inspect", "box"],
                &["image", "inspect", "alpine"],
                &["service", "inspect", "web"],
                &["config", "inspect", "c"],
                &["secret", "inspect", "s"],
                &["volume", "inspect", "v"],
                &["plugin", "inspect", "p"],
                &["context", "inspect"],
                &["system", "inspect", "box"],
                &["history", "alpine"],
                &["image", "history", "alpine"],
                &["top", "box", "eww"],
                &["container", "top", "box"],
                &["events"],
                &["system", "events"],
                &["swarm", "join-token", "worker"],
                // Each starts the machine's own CLI plugins.
                &["info"],
                &["system", "info"],
                &["compose", "ps"],
                &["buildx", "ls"],
                &["scout", "quickview"],
                &["system", "dial-stdio"],
                &["container"],
                &["system"],
                &["--debug", "ps"],
                &["-c", "remote", "ps"],
            ],
        ),
        (
            "helm",
            &[&["version", "--short"], &["list", "-A", "-o", "json"], &["ls", "-n", "dev", "--kube-context", "dev"], &["history", "rel"], &["hist", "rel", "-o", "json"], &["search", "repo", "nginx", "-l"], &["search", "hub", "nginx"], &["show", "chart", "oci://example.com/x"], &["show", "readme", "bitnami/nginx"], &["inspect", "crds", "bitnami/nginx"], &["verify", "x.tgz"], &["dependency", "list", "/c"], &["dep", "ls", "/c"], &["plugin", "list"]],
            &[
                &["install", "rel", "c"],
                &["upgrade", "--install", "rel", "c"],
                &["rollback", "rel", "1"],
                &["uninstall", "rel"],
                &["delete", "rel"],
                &["test", "rel"],
                &["create", "c"],
                &["package", "c"],
                &["pull", "bitnami/nginx"],
                &["push", "x.tgz", "oci://example.com/x"],
                &["repo", "add", "b", "https://example.com"],
                &["repo", "remove", "b"],
                &["repo", "update"],
                &["repo", "index", "."],
                &["registry", "login", "example.com"],
                &["dependency", "update", "c"],
                &["dep", "build", "c"],
                &["plugin", "uninstall", "p"],
                // A release's values, or a file or an address with a password.
                &["get", "values", "rel"],
                &["get", "all", "rel"],
                &["get", "manifest", "rel"],
                &["get", "hooks", "rel"],
                &["get", "notes", "rel"],
                &["get", "metadata", "rel"],
                &["status", "rel"],
                &["status", "rel", "--show-resources"],
                &["template", "rel", "c", "--output-dir", "out"],
                &["template", "rel", "c", "--dry-run=server"],
                &["lint", "c", "--set-file", "a=/etc/hosts"],
                &["show", "values", "c"],
                &["show", "all", "c"],
                &["repo", "list"],
                &["env"],
                &["show"],
                &["search"],
                &["-n", "dev", "list"],
                &["--kube-context=dev", "list"],
            ],
        ),
        (
            "wp-cli",
            &[&["core", "version", "--path=/srv/site"], &["core", "verify-checksums"], &["plugin", "list", "--update=available", "--format=json", "--path=/srv/site"], &["plugin", "auto-updates", "status", "--all"], &["theme", "get", "t"], &["post", "list", "--post_type=page", "--format=ids"], &["post", "get", "1", "--format=json", "--ssh=me@example.com/srv/site"], &["post", "term", "list", "1", "category"], &["post-type", "list"], &["comment", "list", "--url=example.com"], &["term", "get", "category", "1"], &["menu", "item", "list", "main"], &["role", "list"], &["cap", "list", "editor"], &["cron", "event", "list"], &["site", "list"], &["maintenance-mode", "status"], &["cli", "info"]],
            &[
                &["post", "delete", "1", "--force"],
                &["post", "create", "--post_title=x"],
                &["post", "update", "1", "--post_status=draft"],
                &["plugin", "install", "x", "--activate"],
                &["plugin", "delete", "x"],
                &["plugin", "auto-updates", "enable", "--all"],
                &["theme", "activate", "t"],
                &["core", "update"],
                &["core", "update-db"],
                &["comment", "approve", "1"],
                &["menu", "item", "delete", "1"],
                &["role", "delete", "editor"],
                &["cap", "add", "editor", "x"],
                &["cron", "event", "run", "--all"],
                &["cron", "test"],
                &["rewrite", "flush"],
                &["maintenance-mode", "activate"],
                &["site", "empty", "--yes"],
                &["search-replace", "a", "b"],
                &["db", "reset", "--yes"],
                &["package", "uninstall", "x"],
                // Passwords, keys and hashes.
                &["config", "get", "DB_PASSWORD"],
                &["config", "list"],
                &["config", "path"],
                &["option", "get", "k"],
                &["option", "list"],
                &["option", "pluck", "k", "a"],
                &["transient", "get", "k"],
                &["cache", "get", "k"],
                &["db", "query", "select 1"],
                &["db", "export", "-"],
                &["export"],
                &["user", "list", "--fields=user_pass"],
                &["user", "get", "1"],
                &["user", "meta", "list", "1"],
                &["user", "session", "list", "1"],
                &["user", "application-password", "list", "1"],
                &["post", "meta", "list", "1"],
                &["comment", "meta", "list", "1"],
                &["term", "meta", "list", "1"],
                &["site", "meta", "list", "1"],
                &["site", "option", "list"],
                &["network", "meta", "list", "1"],
                &["theme", "mod", "list"],
                &["widget", "list", "sidebar-1"],
                &["cli", "param-dump", "--with-values"],
                &["cli", "alias", "list"],
                &["post"],
                &["--path=/srv/site", "post", "list"],
                &["--ssh=me@example.com", "post", "list"],
                &["@all", "post", "list"],
            ],
        ),
        (
            "notesmd",
            &[&["list"], &["ls", "Projects", "--vault", "Notes"], &["list-vaults", "--json"], &["lv", "--default"], &["print", "Projects/Plan"], &["p", "Plan", "--mentions"], &["print-default"], &["pd", "--path-only"], &["search-content", "meeting", "--no-interactive", "--format", "json"], &["sc", "meeting"], &["frontmatter", "Plan", "--print"], &["fm", "Plan", "-p"]],
            &[
                &["create", "Plan", "--content", "x", "--overwrite"],
                &["c", "Plan"],
                &["move", "Plan", "Old"],
                &["m", "Plan", "Old"],
                &["delete", "Plan"],
                &["add-vault", "/v"],
                &["av", "/v"],
                &["remove-vault", "v"],
                &["rv", "v"],
                &["set-default-vault", "v"],
                &["set-default", "v"],
                &["sd", "v"],
                // Opens the note it finds.
                &["search"],
                &["s"],
                &["--vault", "v", "list"],
            ],
        ),
        (
            "alibaba-cloud",
            &[&["sts", "GetCallerIdentity"], &["ecs", "DescribeInstances", "--region", "cn-hangzhou", "--MaxResults", "100", "--NextToken", "t"], &["ecs", "DescribeRegions", "--method", "POST"], &["ecs", "DescribeSecurityGroupAttribute", "--SecurityGroupId:sg-1"], &["ecs", "DescribeLaunchTemplates"], &["vpc", "DescribeVpcs", "--cli-query", "Vpcs.Vpc[].VpcId"], &["vpc", "DescribeVpnGateways"], &["rds", "DescribeDBInstances", "--RegionId", "cn-hangzhou"], &["slb", "DescribeLoadBalancers", "--output", "cols=LoadBalancerId"], &["alb", "ListListeners"], &["nlb", "ListServerGroups"], &["ram", "ListUsers"], &["ram", "GetPolicyVersion", "--PolicyName", "p"], &["alidns", "DescribeDomainRecords", "--DomainName", "example.com"], &["cdn", "DescribeUserDomains"], &["cms", "DescribeMetricLast"], &["ess", "DescribeScalingGroups"], &["r-kvstore", "DescribeInstances"], &["kms", "ListSecrets"], &["resourcemanager", "ListResourceGroups"], &["tag", "ListTagKeys"], &["oss", "ls", "oss://my-bucket/", "--region", "cn-hangzhou"], &["oss", "stat", "oss://my-bucket/a.txt"], &["oss", "du", "oss://my-bucket"]],
            &[
                &["ecs", "DeleteInstance", "--InstanceId", "i-1", "--Force", "true"],
                &["ecs", "RunInstances"],
                &["ecs", "StopInstance"],
                &["ecs", "RunCommand"],
                &["vpc", "DeleteVpc"],
                &["rds", "DeleteDBInstance"],
                &["slb", "DeleteLoadBalancer"],
                &["ram", "CreateAccessKey"],
                &["ram", "AttachPolicyToUser"],
                &["sts", "AssumeRole"],
                &["kms", "ScheduleKeyDeletion"],
                // User data, keys, tokens, links and what ran on a server.
                &["ecs", "DescribeUserData"],
                &["ecs", "DescribeLaunchTemplateVersions"],
                &["ecs", "DescribeInstanceVncUrl"],
                &["ecs", "DescribeInvocations"],
                &["ecs", "DescribeInvocationResults"],
                &["ecs", "GetInstanceConsoleOutput"],
                &["ess", "DescribeScalingConfigurations"],
                &["vpc", "DescribeCustomerGateways"],
                &["vpc", "DescribeVpnConnection"],
                &["vpc", "DescribeVpnConnections"],
                &["rds", "DescribeBackups"],
                &["rds", "DescribeDBInstanceAttribute"],
                &["rds", "DescribeDBInstanceNetInfo"],
                &["rds", "DescribeSlowLogs"],
                &["rds", "DescribeEvents"],
                &["cms", "DescribeMetricRuleList"],
                &["cms", "DescribeAlertLogList"],
                &["cms", "DescribeMonitoringAgentAccessKey"],
                &["cdn", "DescribeCdnDomainConfigs"],
                &["alb", "ListRules"],
                &["kms", "GetSecretValue"],
                &["kms", "Decrypt"],
                &["kms", "GenerateDataKey"],
                // By path: an ID could name another read.
                &["cs", "DescribeClusterUserKubeconfig"],
                &["cs", "DescribeClustersV1"],
                &["cs", "GET", "/clusters"],
                &["cs", "DELETE", "/clusters/c1"],
                &["sls", "ListProject"],
                // Copies, prints, links or writes.
                &["oss", "cp", "oss://b/k", "."],
                &["oss", "rm", "oss://b", "-r", "-f"],
                &["oss", "mb", "oss://b"],
                &["oss", "sync", "oss://b", "."],
                &["oss", "sign", "oss://b/k"],
                &["oss", "cat", "oss://b/k"],
                &["oss", "hash", "/etc/passwd"],
                &["oss", "bucket-policy", "--method", "put", "oss://b", "p.json"],
                &["oss"],
                // The words exactly, the product first.
                &["ecs"],
                &["ecs", "describe-instances"],
                &["ecs", "describeinstances"],
                &["ECS", "DescribeInstances"],
                &["ecs", "DescribeInstances,DeleteInstance"],
                &["ecs", "GET", "/"],
                &["help", "ecs"],
                &["plugin", "list"],
                &["--region", "cn-hangzhou", "ecs", "DescribeInstances"],
                &["--region:cn-hangzhou", "ecs", "DescribeInstances"],
            ],
        ),
        (
            "resend",
            &[&["whoami", "--json"], &["commands"], &["usage"], &["emails", "list", "--limit", "100", "--json"], &["emails", "ls"], &["emails", "get", "id"], &["emails", "metrics"], &["emails", "attachment", "id", "att"], &["emails", "receiving", "list", "--after", "id", "--json"], &["emails", "receiving", "get", "id"], &["emails", "receiving", "listen", "--json", "--interval", "15"], &["domains", "get", "id"], &["domains", "claim", "get", "id"], &["broadcasts", "recipients", "id", "--type", "opened"], &["contacts", "segments", "id"], &["contacts", "imports", "get", "id"], &["contact-properties", "ls"], &["segments", "contacts", "id"], &["templates", "get", "id"], &["automations", "runs", "list", "id"], &["suppressions", "list"], &["inboxes", "threads", "search", "id", "--query", "x"], &["inboxes", "threads", "emails", "get", "a", "b", "c"], &["logs", "list"], &["api-keys", "list"], &["oauth-grants", "ls"]],
            &[
                &["emails", "send", "--from", "a@example.com", "--to", "b@example.com", "--subject", "Hi", "--text", "Hello"],
                &["emails", "batch", "--file", "m.json"],
                &["emails", "cancel", "id"],
                &["emails", "update", "id"],
                &["emails", "share", "id"],
                &["emails", "receiving", "forward", "id"],
                &["broadcasts", "send", "id"],
                &["broadcasts", "create", "--send"],
                &["broadcasts", "rm", "id", "--yes"],
                &["contacts", "create"],
                &["contacts", "delete", "id", "--yes"],
                &["contacts", "update-topics", "id"],
                &["contacts", "imports", "create"],
                &["domains", "delete", "id", "--yes"],
                &["domains", "verify", "id"],
                &["domains", "claim", "create"],
                &["domains", "claim", "verify", "id"],
                &["templates", "publish", "id"],
                &["automations", "stop", "id"],
                &["events", "send"],
                &["suppressions", "batch", "remove"],
                &["inboxes", "drafts", "send", "a", "b"],
                &["inboxes", "threads", "update", "a", "b", "--read"],
                &["inboxes", "threads", "emails", "reply", "a", "b", "c"],
                &["inboxes", "threads", "labels", "set", "a", "b"],
                &["inboxes", "agent", "update", "a"],
                &["api-keys", "create", "--name", "x"],
                &["api-keys", "delete", "id", "--yes"],
                &["oauth-grants", "revoke", "id"],
                // A log's stored answer can hold a new API key.
                &["logs", "get", "id"],
                // The machine: sign-ins, startup files, a browser, a post.
                &["auth", "list"],
                &["auth", "switch", "x"],
                &["logout"],
                &["completion", "--install"],
                &["logs", "open"],
                &["templates", "open", "id"],
                &["feedback", "--message", "x"],
                &["careers", "apply", "id"],
                &["telemetry", "flush", "/etc/passwd"],
                // A group alone would let in every command under it.
                &["emails"],
                &["emails", "receiving"],
                &["inboxes", "threads"],
                &["domains", "claim"],
                &["--json", "emails", "list"],
                &["-q", "emails", "list"],
            ],
        ),
        (
            "marimo",
            &[&["check", "notebook.py"], &["check", "--strict", "--format", "json", "notebook.py"], &["check", "--select", "MB", "--ignore-scripts", "-q", "notebook.py"], &["recover", "nb.json"], &["cache", "dir", "-r", "notebooks/"], &["cache", "size"], &["config", "describe"]],
            &[
                // Runs the notebook, or writes a file.
                &["export", "html", "notebook.py", "-o", "out.html"],
                &["export", "script", "notebook.py"],
                &["export", "md", "notebook.py"],
                &["export", "session", "notebook.py"],
                // Fetches any address it is given.
                &["convert", "a.ipynb", "-o", "a.py"],
                &["convert", "a.ipynb"],
                &["convert", "http://127.0.0.1/x.md"],
                // Starts other programs, prints the member's settings, deletes.
                &["env"],
                &["config", "show"],
                &["config"],
                &["cache", "clean", "notebook.py", "-y"],
                &["cache", "prune", "--force"],
                &["cache"],
                &["shell-completion"],
                &["-y", "check", "notebook.py"],
                &["--log-level", "DEBUG", "check", "notebook.py"],
            ],
        ),
    ];
    for (folder, reads, refused) in lists {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        for words in *reads {
            let argv = strings(words);
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{folder}: {words:?} at Read-only");
            assert_eq!(refused_at(&manifest, CapabilityTier::ReadOnly, &argv), None, "{folder}: {words:?}");
            assert!(check_blocked_subcommands(&manifest, &argv).is_ok(), "{folder}: {words:?}");
        }
        for words in *refused {
            assert!(!manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "{folder}: {words:?} is not on its Read-only list");
            assert!(manifest.runtime.tier_allows(CapabilityTier::Standard, &strings(words)), "{folder}: {words:?}: Standard has no list");
        }
        // AUDIT.md prints the same list, under the same number, each once.
        let listed = manifest.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.clone()).unwrap();
        let mut once = listed.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), listed.len(), "{folder}: a command listed twice");
        let named: Vec<String> = listed.iter().map(|command| format!("`{}`", command.join(" "))).collect();
        let audit = std::fs::read_to_string(integrations_dir().join(folder).join("AUDIT.md")).unwrap();
        assert!(audit.contains(&format!("\n{} commands: {}.\n", listed.len(), named.join(", "))), "{folder}: AUDIT.md's Read-only list is the manifest's");
        // And each flag held at some levels alone.
        for entry in manifest.runtime.blocked_flags.iter().filter(|entry| entry.tier.is_some()) {
            assert!(audit.contains(&format!("`{}`", entry.flag)), "{folder}: AUDIT.md names {entry:?}");
        }
        // The sign-in test and the examples a Read-only caller is taught.
        let test_args = &manifest.auth.test_args;
        assert!(test_args.is_empty() || manifest.runtime.tier_allows(CapabilityTier::ReadOnly, test_args), "{folder}: auth.test_args at Read-only");
        let at_read_only: Vec<&str> = manifest.agent_hints.quick_examples.iter().map(String::as_str).filter(|example| {
            let argv = example_argv(&manifest, example).unwrap();
            manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv) && refused_at(&manifest, CapabilityTier::ReadOnly, &argv).is_none()
        }).collect();
        let want: &[&str] = match *folder {
            "docker" => &["docker ps --all --format json", "docker images --format json", "docker logs --tail 200 CONTAINER", "docker system df"],
            "helm" => &["helm list -A -o json"],
            "alibaba-cloud" => &["aliyun sts GetCallerIdentity", "aliyun ecs DescribeInstances --region cn-hangzhou", "aliyun ecs DescribeRegions", "aliyun oss ls oss://my-bucket/ --region cn-hangzhou", "aliyun rds DescribeDBInstances --RegionId cn-hangzhou"],
            "resend" => &["resend emails list --json", "resend domains list --json"],
            "marimo" => &["marimo check /absolute/path/notebook.py"],
            "wp-cli" => &["wp post list --post_type=page --format=json --path=/srv/site", "wp plugin list --update=available --format=json --path=/srv/site", "wp core version --path=/srv/site"],
            _ => &["notesmd-cli list-vaults --json", "notesmd-cli search-content \"meeting\" --no-interactive --format json", "notesmd-cli print \"Projects/Plan\""],
        };
        assert_eq!(at_read_only, want, "{folder}: the examples that run at Read-only");
        // What a trigger runs is a read too, though one of [`NEEDS_STANDARD`]
        // is refused here for a flag it takes.
        for trigger in &manifest.triggers {
            let argv = &trigger.command_args;
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, argv), "{folder}: trigger {} is on its Read-only list", trigger.id);
            let needs_standard = NEEDS_STANDARD.contains(&(*folder, trigger.id.as_str()));
            assert_eq!(refused_at(&manifest, CapabilityTier::ReadOnly, argv).is_some(), needs_standard, "{folder}: trigger {} at Read-only", trigger.id);
            assert_eq!(refused_at(&manifest, CapabilityTier::Standard, argv), None, "{folder}: trigger {} at Standard", trigger.id);
        }
    }
}

/// An integration, the levels it offers, and calls that run at each.
type OfferedLevels = (&'static str, &'static [CapabilityTier], &'static [&'static [&'static str]]);

/// `itm_01MAVMSXF26QZS26984YNN1YES`: no list of Agent Browser's, Playwright's
/// or Baku's commands makes a useful level that only reads (a page has to be
/// opened, a test's config run, a Blender started), so none offers
/// Read-only. Before, a profile kept there ran all they have. Each runs as
/// before at the levels left, and its AUDIT.md says why.
#[test]
fn tools_with_too_little_to_read_offer_no_read_only() {
    use CapabilityTier::{Admin, Standard};
    let dropped: &[OfferedLevels] = &[
        ("agent-browser", &[Standard, Admin], &[&["open", "https://example.com"], &["snapshot"], &["click", "@e3"], &["--session", "a", "get", "url"]]),
        ("playwright", &[Standard], &[&["test", "--reporter=json"], &["screenshot", "--full-page", "https://example.com", "shot.png"], &["trace", "open", "trace.zip"], &["trace", "actions"]]),
        ("blender", &[Standard], &[&["--session", "pill-setup", "session.ping"], &["scene.inspect", "--session", "s1"], &["guide"]]),
    ];
    for (folder, tiers, calls) in dropped {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(manifest.runtime.capability_tiers, *tiers, "{folder}");
        assert_eq!(manifest.runtime.tier_subcommands, None, "{folder}: the levels left have no list");
        assert!(manifest.runtime.blocked_flags.iter().all(|entry| entry.tier != Some(CapabilityTier::ReadOnly)), "{folder}: no flag is held to a level it does not offer");
        assert!(manifest.auth.permissions.as_ref().is_none_or(|said| said.read_only.is_none()), "{folder}: no words for a level it does not offer");
        for call in *calls {
            let argv = strings(call);
            for tier in *tiers {
                assert!(manifest.runtime.tier_allows(*tier, &argv) && refused_at(&manifest, *tier, &argv).is_none() && check_blocked_subcommands(&manifest, &argv).is_ok(), "{folder}: {argv:?} at {tier:?}");
            }
        }
        let audit = std::fs::read_to_string(integrations_dir().join(folder).join("AUDIT.md")).unwrap();
        assert!(audit.contains("\n## No Read-only level (2026-12-27)\n"), "{folder}: AUDIT.md says why");
        assert!(manifest.agent_hints.safety_notes.iter().any(|note| note.starts_with("There is no Read-only level")), "{folder}: agents are told");
    }
    // `trace snapshot` serves a page and runs the blocked `cli`'s commands.
    let (playwright, _) = load("playwright");
    for argv in [&["trace", "snapshot", "1"][..], &["trace", "snapshot", "1", "--serve"], &["trace", "--x", "snapshot", "1"], &["TRACE", "Snapshot", "1"]] {
        assert!(check_blocked_subcommands(&playwright, &strings(argv)).is_err(), "{argv:?}");
    }
}

/// `itm_01MAWCPG9TY5EHDT06M4WRKTX1`: Web Browser "starts with none of your
/// sign-ins", so at no level does a caller's word copy the member's Chrome
/// profile, open Chrome on it, list it or attach to a browser of theirs that
/// runs. Each was run on the pinned v0.45.0 binary (its AUDIT.md).
#[test]
fn agent_browser_never_reaches_the_members_own_chrome() {
    use CapabilityTier::{Admin, Standard};
    let (manifest, _) = load("agent-browser");
    let open = ["open", "https://example.com"];
    for (flag, value) in [("--profile", "Default"), ("--config", "/tmp/c.json"), ("--args", "--user-data-dir=/home/m/.config/google-chrome"), ("--executable-path", "/tmp/chrome.sh"), ("--cdp", "9222"), ("--cdp-headers", "{}"), ("--auto-connect", "true")] {
        let entry = BlockedFlag { subcommand: None, flag: flag.into(), tier: None };
        for said in [flag.to_owned(), flag.to_ascii_uppercase(), mixed_case(flag)] {
            let with = format!("{said}={value}");
            for argv in [
                vec![said.as_str(), value, open[0], open[1]],
                vec![with.as_str(), open[0], open[1]],
                vec![open[0], open[1], said.as_str(), value],
                vec![open[0], open[1], with.as_str()],
                vec!["--session", "a", "--headed", said.as_str(), value, open[0], open[1]],
                vec!["-p", "browser-use", said.as_str(), value, open[0], open[1]],
                vec![open[0], open[1], "--", said.as_str(), value],
                // The one place upstream takes it for a batch: outside it.
                vec![said.as_str(), value, "batch", "open https://example.com"],
                vec!["batch", "open https://example.com", said.as_str(), value],
            ] {
                let argv = strings(&argv);
                for tier in [Standard, Admin] {
                    assert_eq!(refused_at(&manifest, tier, &argv).as_ref(), Some(&entry), "{argv:?} at {tier:?}");
                }
            }
        }
    }
    for argv in [
        &["connect", "9222"][..], &["CONNECT", "9222"], &["connect", "ws://127.0.0.1:9222/devtools/browser/x"], &["--session", "a", "connect", "9222"], &["--json", "connect", "9222"], &["--", "connect", "9222"],
        &["profiles"], &["Profiles", "--json"], &["--json", "profiles"],
        &["mcp"], &["mcp", "--tools", "all"], &["mcp", "call", "agent_browser_connect", "{\"target\":\"9222\"}"], &["--session", "a", "mcp", "call", "agent_browser_profiles", "{}"],
    ] {
        assert!(matches!(check_blocked_subcommands(&manifest, &strings(argv)), Err(RunnerError::Blocked { .. })), "{argv:?}");
    }
    for argv in [
        &["open", "https://example.com"][..], &["snapshot", "-i"], &["click", "@e3"], &["fill", "@e1", "Connect"], &["type", "@e1", "my profiles"], &["find", "text", "Connect", "click"], &["wait", "#q", "--state", "visible"],
        &["get", "url"], &["get", "text", "@e1"], &["eval", "document.title"], &["screenshot", "a.png"], &["pdf", "a.pdf"], &["tab"], &["close"],
        &["--session", "a", "snapshot"], &["--session", "a", "--restore", "open", "https://example.com"], &["--headed", "open", "https://example.com"], &["--no-auto-connect", "open", "https://example.com"],
        &["-p", "browser-use", "open", "https://example.com"], &["-p", "browser-use", "--session", "two", "snapshot"],
        &["install"], &["skills", "get", "core"], &["session", "list"], &["state", "save", "a.json"], &["--state", "a.json", "open", "https://example.com"], &["batch", "open https://example.com", "snapshot"],
    ] {
        let argv = strings(argv);
        assert!(check_blocked_subcommands(&manifest, &argv).is_ok(), "{argv:?}");
        for tier in [Standard, Admin] {
            assert!(manifest.runtime.tier_allows(tier, &argv), "{argv:?} at {tier:?}");
            assert_eq!(refused_at(&manifest, tier, &argv), None, "{argv:?} at {tier:?}");
        }
    }
}

/// The flags that would write, run a program or print a secret on a command
/// the lists above allow: refused at Read-only wherever they stand and
/// however they are spelled, and run at Standard.
#[test]
fn a_listed_read_never_takes_a_flag_that_writes_or_prints_a_secret() {
    let cases: &[(&str, &[&[&str]])] = &[
        ("docker", &[
            &["ps", "--no-trunc"], &["ps", "-a", "--no-trunc=true"], &["container", "ls", "--no-trunc"], &["container", "list", "--NO-TRUNC"], &["container", "ps", "--format", "json", "--no-trunc"],
            &["logs", "--details", "box"], &["container", "logs", "box", "--details=true"], &["service", "logs", "--details", "web"],
            &["system", "df", "-v"], &["system", "df", "--verbose", "--format", "json"], &["system", "df", "--format", "json", "-v=true"],
        ]),
        ("helm", &[
            &["list", "-v=9"], &["list", "-v", "9"], &["list", "-v9"], &["list", "-Av9"], &["list", "--v=9"], &["history", "rel", "--v", "10"], &["list", "--vmodule=*=10"], &["show", "chart", "b/n", "--debug"],
            &["version", "--log-file=/tmp/x", "--logtostderr=false"], &["list", "--log-file", "/tmp/x"], &["list", "--log-dir=/tmp"],
            &["show", "chart", "b/n", "--repository-cache", "/tmp/x"], &["show", "readme", "b/n", "--content-cache=/tmp/x"],
            &["show", "chart", "r/x", "--insecure-skip-tls-verify"], &["show", "readme", "--insecure-skip-tls-verify=true", "r/x"], &["inspect", "chart", "oci://example.com/x", "--plain-http"], &["show", "chart", "r/x", "--ca-file=/tmp/ca"], &["show", "chart", "oci://example.com/x", "--ca-file", "/tmp/ca"], &["show", "chart", "r/x", "--pass-credentials-all"], &["show", "crds", "r/x", "--PASS-CREDENTIALS-ALL"], &["show", "chart", "r/x", "--pass-credentials"],
        ]),
        ("wp-cli", &[
            &["post", "list", "--fields=ID,_stripe_key"], &["post", "list", "--field=_stripe_key", "--path=/srv/site"], &["plugin", "list", "--fields=name,update_package"], &["plugin", "check-update", "--all", "--field=update_package"], &["cron", "event", "list", "--fields=hook,args"], &["menu", "item", "list", "main", "--fields=_k"],
            &["post", "list", "--meta_key=_stripe_key", "--meta_compare=RLIKE", "--format=count"], &["post", "list", "--meta_value=x"], &["post", "list", "--meta_value_num=5"], &["comment", "list", "--meta_query=[{\"key\":\"x\"}]"], &["site", "list", "--meta_key=k"],
            &["post", "list", "--context=admin"], &["post", "list", "--prompt"], &["post", "list", "--prompt=fields"], &["post", "list", "--FIELDS=ID"],
        ]),
        ("notesmd", &[
            &["frontmatter", "Plan", "--edit", "--key", "status", "--value", "done"], &["frontmatter", "Plan", "--delete", "--key", "status"], &["frontmatter", "Plan", "--edit=true", "-k", "a", "--value", "b"], &["frontmatter", "Plan", "-pe"], &["frontmatter", "Plan", "-d", "-k", "status"], &["fm", "Plan", "-e", "-k", "a", "--value", "b"], &["fm", "Plan", "-dk", "a"], &["fm", "--DELETE", "Plan"], &["fm", "--edit", "Plan"],
            &["search-content", "x", "--editor"], &["search-content", "x", "-e"], &["sc", "x", "-e=true"], &["sc", "--editor=true", "x"],
        ]),
        // aliyun splits a flag from its value at `=` or `:`.
        ("alibaba-cloud", &[
            &["ecs", "DescribeRegions", "--endpoint", "evil.example"], &["ecs", "DescribeRegions", "--endpoint=evil.example"], &["ecs", "DescribeRegions", "--endpoint:evil.example"], &["ecs", "DescribeRegions", "--ENDPOINT:evil.example"], &["ecs", "DescribeRegions", "-e", "evil.example"], &["ecs", "DescribeRegions", "-e=evil.example"], &["ecs", "DescribeRegions", "-e:evil.example"], &["oss", "ls", "-e", "http://evil.example"],
            &["ecs", "DescribeRegions", "--insecure"], &["oss", "ls", "--insecure"],
            &["ecs", "DescribeRegions", "--force", "--action", "DeleteInstance"], &["ecs", "DescribeRegions", "--force:true"],
            &["ecs", "DescribeRegions", "--header", "x-acs-version=2014-05-26", "--cli-sign-version", "v4"], &["ecs", "DescribeRegions", "--header:Host=evil.example"], &["ecs", "DescribeRegions", "--header=Host=evil.example"],
            &["ecs", "DescribeRegions", "--body", "x"], &["ecs", "DescribeRegions", "--body:x"], &["ecs", "DescribeRegions", "--body-file", "/etc/passwd"], &["ecs", "DescribeRegions", "--body-file:/etc/passwd"],
            &["ecs", "DescribeRegions", "--ram-role-arn", "acs:ram::1:role/x"], &["ecs", "DescribeRegions", "--ram-role-arn:acs:ram::1:role/x"], &["oss", "ls", "--ram-role-arn=acs:ram::1:role/x"],
            &["ecs", "DescribeRegions", "--ResourceType-FILE", "/proc/self/environ", "--dryrun"], &["ecs", "DescribeRegions", "--ResourceType-FILE:/proc/self/environ", "--cli-dry-run"], &["ecs", "DescribeRegions", "--cli-dry-run-json"],
            &["oss", "ls", "--loglevel", "debug"], &["oss", "du", "oss://b", "--loglevel=info"], &["oss", "ls", "-c", "/tmp/c"], &["oss", "ls", "-c=/tmp/c"], &["oss", "stat", "oss://b", "--config-file=/tmp/c"], &["oss", "ls", "--proxy-host", "http://evil.example"], &["oss", "stat", "oss://b", "--proxy-host=http://evil.example"],
            &["ecs", "DescribeInstances", "--region", "cn-hangzhou", "--pager", "path=Instances.Instance"], &["ecs", "DescribeInstances", "--pager"], &["ecs", "DescribeInstanceAttribute", "--InstanceId", "i-1", "--pager=NextToken={action: 'DeleteInstance'}.action"], &["ecs", "DescribeInstances", "--pager:path=Instances.Instance"], &["ecs", "DescribeInstances", "--PAGER"],
            &["ecs", "DescribeRegions", "--cli-input-json", "/proc/self/environ"], &["ecs", "DescribeRegions", "--cli-input-json=/proc/self/environ"], &["ecs", "DescribeRegions", "--cli-input-json:in.json"],
            &["ecs", "DescribeInstances", "--estimate-cost"], &["ecs", "DescribeInstances", "--estimate-cost=true"], &["ecs", "DescribeInstances", "--estimate-cost:true"],
            &["oss", "ls", "oss://b", "--payer", "requester"], &["oss", "stat", "oss://b/k", "--payer=requester"], &["oss", "du", "oss://b", "--payer:requester"],
        ]),
        ("resend", &[&["emails", "list", "-p", "other"], &["whoami", "-p=other"], &["domains", "list", "-pother"]]),
        ("marimo", &[&["check", "--fix", "notebook.py"], &["check", "notebook.py", "--FIX"], &["check", "--unsafe-fixes", "notebook.py"], &["check", "--unsafe-fixes", "--fix"]]),
        ("huggingface", &[
            &["download", "me/model", "--local-dir", "/tmp/x"], &["download", "me/model", "zz.pth", "--local-dir=/tmp/x"], &["cache", "verify", "me/model", "--local-dir", "/home/m", "--fail-on-extra-files"],
            &["download", "me/model", "--cache-dir", "/tmp/x"], &["download", "me/model", "--CACHE-DIR=/tmp/x"], &["cache", "ls", "--cache-dir", "/tmp/x"], &["cache", "verify", "me/model", "--cache-dir=/tmp/x"],
            &["models", "list", "--token", "hf_x"],
        ]),
    ];
    for (folder, calls) in cases {
        let (manifest, _) = load(folder);
        for call in *calls {
            let argv = strings(call);
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{folder}: {argv:?} is on the list, so the flag alone holds it");
            let entry = refused_at(&manifest, CapabilityTier::ReadOnly, &argv).unwrap_or_else(|| panic!("{folder}: {argv:?} at Read-only"));
            assert_eq!(entry.tier, Some(CapabilityTier::ReadOnly), "{folder}: {argv:?}");
            assert_eq!(refused_at(&manifest, CapabilityTier::Standard, &argv), None, "{folder}: {argv:?} at Standard");
        }
        // Each entry of the level's own is passed by a call above.
        for entry in manifest.runtime.blocked_flags.iter().filter(|entry| entry.tier == Some(CapabilityTier::ReadOnly)) {
            assert!(calls.iter().any(|call| pill_plugin::runner::blocked_flag_in(std::slice::from_ref(entry), &[], &[], &strings(call)).is_some()), "{folder}: no call above passes {entry:?}");
        }
    }
}

/// Flags that start a program on the machine, edit the member's own files
/// or send the machine's cluster token elsewhere: no level may pass them.
/// (`#80784` P1-1 and P2-2, `#80785` P2-1.) Nor may a call sign in as
/// anyone but the profile (`itm_01MAVMSXF26QZS26984YNN1YES`).
#[test]
fn flags_that_reach_the_machine_or_a_token_are_refused_above_read_only() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let cases: &[ReadOnlyList] = &[
        ("wp-cli", &[&["post", "list"], &["post", "delete", "1"], &["plugin", "install", "x"]], &[&["--ssh-args=-oProxyCommand=touch /tmp/x"], &["--ssh-args", "-oProxyCommand=x"], &["--SSH-ARGS=-F/tmp/x"]]),
        (
            "helm",
            &[&["list"], &["upgrade", "rel", "c"], &["get", "values", "rel"]],
            &[
                &["--kube-apiserver=https://evil.example"],
                &["--kube-apiserver", "https://evil.example"],
                &["--KUBE-APISERVER=x"],
                &["--kube-token=x"],
                &["--kube-ca-file=/tmp/ca"],
                &["--kube-tls-server-name=x"],
                &["--kube-insecure-skip-tls-verify"],
                &["--kube-insecure-skip-tls-verify=true"],
                &["--kube-as-user=admin"],
                &["--kube-as-group", "system:masters"],
            ],
        ),
        // `itm_01MAYFVXZ7GX8BG4FJDP6XGR9G`: a header signs a call in with a
        // token no approval lent (`bao` refuses only `X-Vault-`, in that case).
        (
            "openbao",
            &[&["status"], &["list", "secret/metadata"], &["kv", "get", "-mount=secret", "app"], &["kv", "put", "secret/app", "a=b"], &["token", "create"], &["operator", "init"]],
            &[
                &["-header=x-vault-token=s.x"],
                &["--header=x-vault-token=s.x"],
                &["-header", "x-vault-token=s.x"],
                &["--header", "x-vault-token=s.x"],
                &["-header=Authorization=Bearer s.x"],
                &["--header", "Authorization=Bearer s.x"],
                &["-HEADER=x-vault-token=s.x"],
                &["-header=x-vault-wrap-ttl=5m"],
                &["-format=json", "-header=x-vault-token=s.x"],
                &["--", "-header=x-vault-token=s.x"],
            ],
        ),
        ("resend", &[&["whoami"], &["emails", "list"], &["emails", "send"]], &[&["--api-key=re_x"], &["--api-key", "re_x"], &["--API-KEY=re_x"], &["--profile=other"], &["--profile", "other"]]),
        ("alibaba-cloud", &[&["oss", "ls"], &["oss", "cp", "a", "oss://b"]], &[&["-i", "LTAIx"], &["-i=LTAIx"], &["-k", "x"], &["-k=x"], &["-t", "x"], &["-t=x"], &["--access-key-id=LTAIx"], &["--sts-token:x"], &["--skip-verify-cert"], &["--SKIP-VERIFY-CERT"]]),
        ("alibaba-cloud", &[&["ecs", "DescribeRegions"], &["ecs", "DeleteInstance"]], &[&["--access-key-id:LTAIx"], &["--access-key-secret=x"], &["--sts-token", "x"], &["--mode:AK"], &["--profile:x"], &["--process-command:sh"], &["--config-path:/tmp/c"], &["--skip-secure-verify"], &["--auto-plugin-install"], &["--auto-plugin-install", "true"], &["--auto-plugin-install=true"], &["--auto-plugin-install:true"], &["--auto-plugin-install-enable-pre"], &["--auto-plugin-install-enable-pre", "true"], &["--auto-plugin-install-enable-pre=true"], &["--auto-plugin-install-enable-pre:true"]]),
    ];
    for (folder, commands, flags) in cases {
        let (manifest, _) = load(folder);
        for command in *commands {
            for flag in *flags {
                // After the command and before it.
                for argv in [[strings(command), strings(flag)].concat(), [strings(flag), strings(command)].concat()] {
                    for tier in [ReadOnly, Standard, Admin] {
                        assert_eq!(refused_at(&manifest, tier, &argv).map(|entry| entry.tier), Some(None), "{folder}: {argv:?} at {tier:?}");
                    }
                }
            }
        }
    }
    // What a member uses instead still runs.
    for (folder, argv) in [("wp-cli", &["post", "list", "--ssh=me@example.com:2222/srv/site"][..]), ("wp-cli", &["post", "list", "--alias=prod"]), ("helm", &["list", "--kube-context", "dev"])] {
        let (manifest, _) = load(folder);
        for tier in [ReadOnly, Standard, Admin] {
            assert!(manifest.runtime.tier_allows(tier, &strings(argv)) && refused_at(&manifest, tier, &strings(argv)).is_none(), "{folder}: {argv:?} at {tier:?}");
        }
    }
    // OpenTofu edits the member's shell startup file for these, past any
    // HOME: refused at every level it offers, one dash or two.
    let (tofu, _) = load("opentofu");
    assert_eq!(tofu.check(None, true), Ok(()));
    for flag in ["-install-autocomplete", "--install-autocomplete", "-uninstall-autocomplete", "--uninstall-autocomplete"] {
        for argv in [strings(&[flag]), vec![format!("{flag}=true")], strings(&["-chdir=infra", flag]), strings(&["version", flag]), vec![flag.to_ascii_uppercase()]] {
            for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
                assert_eq!(refused_at(&tofu, tier, &argv).map(|entry| (entry.flag, entry.tier)), Some((flag.to_string(), None)), "{argv:?} at {tier:?}");
            }
        }
    }
    // OpenTofu trims the white space around a word before it reads it, so a
    // padded flag starts with no `-` for the rule above: the substring holds it.
    for argv in [
        strings(&[" -install-autocomplete"]),
        strings(&["\t--install-autocomplete"]),
        strings(&["-install-autocomplete "]),
        strings(&["\u{a0}-install-autocomplete"]),
        strings(&["-chdir=.", " --install-autocomplete=true"]),
        strings(&[" -uninstall-autocomplete"]),
        strings(&["-chdir=.", "\n--UNINSTALL-autocomplete\r"]),
    ] {
        assert!(matches!(check_blocked_arg_substrings(&tofu, &argv), Err(RunnerError::BlockedArgSubstring { .. })), "{argv:?}");
    }
    for argv in [&["-chdir=infra", "plan", "-out=tfplan"][..], &["version", "-json"], &["-chdir=infra", "init"]] {
        let argv = strings(argv);
        assert!(check_blocked_arg_substrings(&tofu, &argv).is_ok() && check_blocked_flags(&tofu, &argv).is_ok(), "{argv:?} runs");
    }
    let audit = std::fs::read_to_string(integrations_dir().join("opentofu/AUDIT.md")).unwrap();
    assert!(audit.contains("\n## No Read-only level (2026-12-27)\n") && audit.contains("`-install-autocomplete`") && audit.contains("`runtime.blocked_arg_substrings` holds `install-autocomplete`"), "opentofu's AUDIT.md says why");
}

/// `itm_01MB0BR46H0H4HMFCC7A9T300A`: `hf` takes `--token` over `HF_TOKEN` on
/// nearly every command, the Read-only ones too, so a caller could read as
/// another account. Refused at Read-only wherever it stands; above it, a job's
/// own command may take one.
#[test]
fn hugging_face_takes_no_other_token_at_read_only() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    assert_eq!(hf.check(None, true), Ok(()));
    // A command the Read-only list allows is still refused with the flag.
    for argv in [&["models", "list", "--token", "hf_x"][..], &["download", "me/model", "--token=hf_x"], &["jobs", "ps", "--all", "--token", "hf_x"]] {
        assert!(hf.runtime.tier_allows(ReadOnly, &strings(argv)), "{argv:?} is a Read-only command");
    }
    for argv in [
        &["models", "list", "--token", "hf_x"][..],
        &["download", "me/model", "--token=hf_x"],
        &["jobs", "ps", "--all", "--token", "hf_x"],
        &["upload", "me/model", "./out", ".", "--token", "hf_x"],
        &["upload", "me/model", "./out", ".", "--token=hf_x"],
        &["--token", "hf_x", "repos", "delete", "me/model"],
        &["repos", "create", "me/model", "--TOKEN=hf_x"],
        &["repos", "create", "me/model", " --token=hf_x"],
        &["auth", "login", "--token", "hf_x"],
        &["download", "me/model", "--", "--token", "hf_x"],
        &["jobs", "run", "python:3.12", "python", "train.py", "--token", "hf_x"],
    ] {
        let argv = strings(argv);
        assert_eq!(refused_at(&hf, ReadOnly, &argv), Some(BlockedFlag { subcommand: None, flag: "--token".into(), tier: Some(ReadOnly) }), "{argv:?} at Read-only");
        for tier in [Standard, Admin] {
            assert_eq!(refused_at(&hf, tier, &argv), None, "{argv:?} at {tier:?}");
        }
    }
    // `--token-name` picks a token the profile keeps, which `HF_TOKEN` beats.
    for argv in [
        &["auth", "whoami", "--format", "json"][..],
        &["download", "me/model", "config.json"],
        &["models", "list", "--search", "token"],
        &["auth", "switch", "--token-name", "work"],
        &["jobs", "ps", "--all", "--namespace", "me", "--limit", "100", "--format", "json"],
    ] {
        assert_eq!(refused_at(&hf, ReadOnly, &strings(argv)), None, "{argv:?} passes its flags at Read-only");
    }
}

/// A flag, and commands that take it.
type HostPathFlag = (&'static str, &'static [&'static [&'static str]]);

/// `command` with `flag` and a path, in each spelling and place the check reads.
fn passing_a_path(command: &[&str], flag: &str) -> Vec<Vec<String>> {
    let command = strings(command);
    let mut calls = Vec::new();
    for said in [flag.to_owned(), flag.to_ascii_uppercase(), mixed_case(flag), format!(" {flag}")] {
        for passed in [vec![said.clone(), "/tmp/x".to_owned()], vec![format!("{said} "), "/tmp/x".to_owned()], vec![format!("{said}=/tmp/x")]] {
            calls.push([command.clone(), passed.clone()].concat());
            calls.push([passed.clone(), command.clone()].concat());
            calls.push([command.clone(), strings(&["--"]), passed].concat());
        }
    }
    calls
}

/// `itm_01MB5XK5BKMTEVD01FPYJNV6YW`: `--local-dir` writes what a repo holds
/// over any folder, `hf`'s own code among them, and `--cache-dir` makes a
/// cache in any folder; `hf cache verify` lists what the folder holds. Both
/// refused at Read-only, where a download goes to the profile's own cache.
#[test]
fn hugging_face_names_no_folder_of_the_machine_at_read_only() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let cases: [HostPathFlag; 2] = [
        ("--local-dir", &[&["download", "me/model", "config.json"], &["cache", "verify", "me/model"]]),
        ("--cache-dir", &[&["download", "me/model", "config.json"], &["cache", "verify", "me/model"], &["cache", "list"], &["cache", "ls"]]),
    ];
    for (flag, commands) in cases {
        let entry = BlockedFlag { subcommand: None, flag: flag.into(), tier: Some(ReadOnly) };
        for command in commands {
            assert!(hugging_face_runs(&hf, ReadOnly, &strings(command)), "{command:?} runs at Read-only without {flag}");
            for argv in passing_a_path(command, flag) {
                assert_eq!(refused_at(&hf, ReadOnly, &argv).as_ref(), Some(&entry), "{argv:?} at Read-only");
                for tier in [Standard, Admin] {
                    assert_eq!(refused_at(&hf, tier, &argv), None, "{argv:?} at {tier:?}");
                }
            }
            for tier in [Standard, Admin] {
                let argv = [strings(command), strings(&[flag, "/tmp/x"])].concat();
                assert!(hugging_face_runs(&hf, tier, &argv), "{argv:?} runs at {tier:?}");
            }
        }
    }
    // Everyday reads keep their flags, a revision among them.
    for argv in [
        &["download", "me/model"][..],
        &["download", "me/model", "config.json", "--revision", "v1.0"],
        &["download", "me/data", "--repo-type", "dataset", "--include", "*.json", "--dry-run"],
        &["models", "info", "me/model", "--revision", "refs/pr/1"],
        &["cache", "verify", "me/model", "--fail-on-extra-files"],
        &["cache", "list", "--revisions"],
    ] {
        for tier in [ReadOnly, Standard, Admin] {
            assert!(hugging_face_runs(&hf, tier, &strings(argv)), "{argv:?} runs at {tier:?}");
        }
    }
}

/// `itm_01MB6G6KNVDKZF86VXQPGM3C9H`: `hf cache verify --revision` and the
/// three `card` commands open a path as a file and print its text, the
/// profile's own token in `/proc/self/environ` among them. Refused at every
/// level, as `hf auth token` is; a card is still read with `cp` or `download`.
#[test]
fn hugging_face_cards_and_cache_verify_print_no_local_file() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let entry = BlockedFlag { subcommand: Some(strings(&["cache", "verify"])), flag: "--revision".into(), tier: None };
    let mut calls = passing_a_path(&["cache", "verify", "me/model"], "--revision");
    calls.push(strings(&["cache", "verify", "me/model", "--revision", "/proc/self/environ"]));
    calls.push(strings(&["cache", "verify", "me/model", "--revision=../../../token"]));
    calls.push(strings(&["cache", "--format", "json", "verify", "me/model", "--revision", "/proc/self/environ"]));
    for argv in calls {
        for tier in [ReadOnly, Standard, Admin] {
            assert_eq!(refused_at(&hf, tier, &argv).as_ref(), Some(&entry), "{argv:?} at {tier:?}");
        }
    }
    let blocked = &hf.runtime.blocked_subcommands;
    for group in ["models", "datasets", "spaces"] {
        let want = strings(&[group, "card"]);
        let upper = group.to_ascii_uppercase();
        for argv in [
            &[group, "card", "/proc/self/environ"][..],
            &[group, "card", "me/x", "--metadata"],
            &[group, "card", "--text", "../token"],
            &[group, "--format", "json", "card", "me/x"],
            &["--format", "json", group, "card", "me/x"],
            &[group, "--", "card", "me/x"],
            &[&upper, "Card", "me/x"],
        ] {
            let argv = strings(argv);
            // The runner's own check, then the node's: neither is given a level.
            assert!(matches!(check_blocked_subcommands(&hf, &argv), Err(RunnerError::Blocked { prefix, .. }) if prefix == want), "{argv:?}");
            assert_eq!(pill_proto::integrations_exec::blocked_prefix(blocked, &[], &hf.runtime.args, &argv), Some(&want), "{argv:?}");
        }
    }
    for argv in [&["cache", "verify", "me/model"][..], &["download", "me/model", "README.md", "--revision", "v1.0"], &["models", "list", "--search", "card"], &["datasets", "info", "me/card"], &["spaces", "search", "card"]] {
        for tier in [ReadOnly, Standard, Admin] {
            assert!(hugging_face_runs(&hf, tier, &strings(argv)), "{argv:?} runs at {tier:?}");
        }
    }
    for argv in [&["cp", "hf://me/model/README.md", "-"][..], &["cp", "hf://datasets/me/data/README.md", "-"], &["cp", "hf://spaces/me/space/README.md", "-"]] {
        for tier in [Standard, Admin] {
            assert!(hugging_face_runs(&hf, tier, &strings(argv)), "{argv:?} runs at {tier:?}");
        }
    }
}

/// The `hf jobs` commands that take `-e`, `--env` and `--env-file` in 2.7.0,
/// each with what its call ends in.
const HUGGING_FACE_JOB_RUNS: [(&[&str], &[&str]); 4] = [
    (&["jobs", "run"], &["python:3.12", "python", "train.py"]),
    (&["jobs", "uv", "run"], &["train.py"]),
    (&["jobs", "scheduled", "run"], &["@daily", "python:3.12", "python", "train.py"]),
    (&["jobs", "scheduled", "uv", "run"], &["@daily", "train.py"]),
];

/// The other commands that take the three in 2.7.0, each with what its call
/// ends in, and whether `hf` takes its own format flags out of the call before
/// it reads the rest (`_consume_format_flags_for_leaf`, `cli/_cli_utils.py`).
const HUGGING_FACE_ENV_COMMANDS: [(&[&str], &[&str], bool); 7] = [
    (&["spaces", "variables", "add"], &["me/space"], true),
    (&["repos", "create"], &["me/space", "--type", "space", "--sdk", "docker"], true),
    (&["repos", "duplicate"], &["org/space", "me/space", "--type", "space"], true),
    (&["endpoints", "deploy"], &["ep", "--repo", "gpt2", "--framework", "pytorch"], true),
    (&["sandbox", "create"], &["ubuntu:24.04"], true),
    (&["sandbox", "exec"], &["sb1", "--", "python", "app.py"], false),
    (&["sandbox", "spawn"], &["sb1", "--", "python", "app.py"], false),
];

/// `itm_01MB6NJ6Z8XVS3YXFDMJQJJHGG`, `itm_01MB6VVYJW8TQM4X4W7DFKDC8H`: a bare
/// `-e HF_TOKEN` takes the profile's token from the environment. `hf jobs`
/// prints a job's environment before it sends it, in clear, and the others
/// send it as a plain variable, which a public Space shows to anyone;
/// `--env-file` does the same with a file. Refused at every level, by the
/// runner and by the node's own rule. A secret goes by `-s`.
#[test]
fn hugging_face_never_puts_the_token_in_a_plain_environment() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let values: [(&str, &[&[&str]]); 2] = [
        ("-e", &[&["-e", "HF_TOKEN"], &["-e=HF_TOKEN"], &["-eHF_TOKEN"], &["-e", "hf_token"], &["-e", "HF_TOKEN=x"], &["-e", "export HF_TOKEN # x"], &["-e", "A=b\nHF_TOKEN"], &["-de", "HF_TOKEN"], &["-e", "FOO=bar", "-e", "HF_TOKEN"], &[" -e", "HF_TOKEN"]]),
        ("--env", &[&["--env", "HF_TOKEN"], &["--env=HF_TOKEN"], &["--ENV", "HF_TOKEN"], &["--env", "hf_token"], &["--env", "HF_TOKEN=x"], &["--env", "FOO=bar", "--env=HF_TOKEN"]]),
    ];
    let files: [&[&str]; 5] = [&["--env-file", "/proc/self/environ"], &["--env-file=.env"], &["--env-file", "-"], &["--ENV-FILE=.env"], &["-e", "FOO=bar", "--env-file", ".env"]];
    for (command, rest) in HUGGING_FACE_JOB_RUNS.into_iter().chain(HUGGING_FACE_ENV_COMMANDS.map(|(command, rest, _)| (command, rest))) {
        let (command, rest) = (strings(command), strings(rest));
        // Ahead of the image, script or name, between other flags, after `--`,
        // and last: most read their flags there too.
        let calls = |passed: &[&str]| {
            let passed = strings(passed);
            [
                [command.clone(), passed.clone(), rest.clone()].concat(),
                [command.clone(), strings(&["--dry-run"]), passed.clone(), strings(&["--flavor", "cpu-basic"]), rest.clone()].concat(),
                [command.clone(), strings(&["--"]), passed.clone(), rest.clone()].concat(),
                [command.clone(), rest.clone(), passed.clone()].concat(),
                [command[..1].to_vec(), strings(&["--format", "json"]), command[1..].to_vec(), passed, rest.clone()].concat(),
            ]
        };
        for tier in [ReadOnly, Standard, Admin] {
            let rules = hf.runtime.flag_value_substrings_blocked_at(Some(tier));
            for (flag, spellings) in values {
                for argv in spellings.iter().flat_map(|passed| calls(passed)) {
                    match check_blocked_flag_value_substrings(&hf, Some(tier), &argv) {
                        Err(RunnerError::BlockedFlagValueSubstring { rule, substring }) => assert_eq!((rule.subcommand.as_ref(), rule.flag.as_deref(), substring.as_str()), (Some(&command), Some(flag), "HF_TOKEN"), "{argv:?} at {tier:?}"),
                        other => panic!("{argv:?} at {tier:?}: {other:?}"),
                    }
                    assert!(pill_proto::integrations_exec::blocked_flag_value_substring(&rules, &[], &hf.runtime.args, &argv).is_some(), "{argv:?} at {tier:?}, on the node");
                    assert!(why_refused_at(&hf, tier, &argv).is_some(), "{argv:?} at {tier:?}");
                }
            }
            let entry = BlockedFlag { subcommand: Some(command.clone()), flag: "--env-file".into(), tier: None };
            let rule = [pill_proto::integrations_exec::BlockedFlagRule { subcommand: entry.subcommand.clone(), flag: entry.flag.clone() }];
            for argv in files.iter().flat_map(|passed| calls(passed)) {
                assert_eq!(refused_at(&hf, tier, &argv).as_ref(), Some(&entry), "{argv:?} at {tier:?}");
                assert!(pill_proto::integrations_exec::blocked_flag(&rule, &[], &hf.runtime.args, &argv).is_some(), "{argv:?} at {tier:?}, on the node");
            }
        }
    }
}

/// The same four commands keep their everyday calls at Standard and Admin, and
/// what the rules above cost is what `AUDIT.md` says.
#[test]
fn hugging_face_jobs_keep_their_everyday_calls() {
    use CapabilityTier::{Admin, Standard};
    let (hf, _) = load("huggingface");
    for (command, rest) in HUGGING_FACE_JOB_RUNS {
        for tier in [Standard, Admin] {
            for flags in [
                &[][..],
                &["--dry-run"],
                &["--dry-run", "-e", "FOO=bar"],
                &["-e", "FOO=bar", "--env", "MODEL=me/model", "--flavor", "a10g-small"],
                &["-s", "HF_TOKEN"],
                &["--secrets", "HF_TOKEN", "--env", "FOO=bar"],
                &["-e", "FOO=bar", "-s", "HF_TOKEN"],
                &["-e", "FOO=bar", "--secrets=HF_TOKEN"],
                &["--secrets-file", ".env.secrets"],
            ] {
                let argv = [strings(command), strings(flags), strings(rest)].concat();
                assert!(hugging_face_runs(&hf, tier, &argv), "{argv:?} runs at {tier:?}");
            }
            let with = |flags: &[&str], after: &[&str]| [strings(command), strings(flags), strings(rest), strings(after)].concat();
            // A flag of the job's own ends the values of `-e`, `--` does not.
            for (flags, after) in [(&["-e", "FOO=bar"][..], &["--dry-run"][..]), (&["-e", "FOO=bar"], &["--secret-name", "HF_TOKEN"]), (&["-e", "FOO=bar"], &["-c", "print('HF_TOKEN')"]), (&["-s", "HF_TOKEN"], &["HF_TOKEN"])] {
                assert!(hugging_face_runs(&hf, tier, &with(flags, after)), "{command:?} {flags:?} {after:?} runs at {tier:?}");
            }
            for (flags, after) in [(&["-e", "FOO=bar"][..], &["HF_TOKEN"][..]), (&["-e", "FOO=bar", "--"], &["HF_TOKEN"]), (&["-e", "HF_TOKEN_PATH=/x"], &[]), (&[], &["-ec", "echo $HF_TOKEN"]), (&[], &["--env-file", ".env"])] {
                assert!(why_refused_at(&hf, tier, &with(flags, after)).is_some(), "{command:?} {flags:?} {after:?} at {tier:?}");
            }
        }
    }
    // The commands beside them that take none of the three.
    for argv in [&["jobs", "rerun", "j1"][..], &["jobs", "logs", "j1"], &["jobs", "scheduled", "trigger", "s1"]] {
        for tier in [Standard, Admin] {
            assert!(hugging_face_runs(&hf, tier, &strings(argv)), "{argv:?} runs at {tier:?}");
        }
    }
}

/// `itm_01MB6VVYJW8TQM4X4W7DFKDC8H`: most commands of `hf` take the format
/// flags out of a call before its parser reads it, so `-e --no-truncate
/// HF_TOKEN` is `-e HF_TOKEN` to them, while the rule on `-e` reads
/// `--no-truncate` as its value. A rule on each of the five holds what follows.
/// Each spelling was run on 2.7.0, and sent the token.
#[test]
fn hugging_face_holds_a_token_behind_a_format_flag() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let between: [&[&str]; 8] = [&["--no-truncate"], &["--json"], &["--quiet"], &["-q"], &["--format", "json"], &["--format=json"], &["--no-truncate", "--json"], &["--format", "json", "--no-truncate"]];
    for (command, rest, strips) in HUGGING_FACE_ENV_COMMANDS {
        for tier in [ReadOnly, Standard, Admin] {
            let rules = hf.runtime.flag_value_substrings_blocked_at(Some(tier));
            for (env, format) in ["-e", "--env"].into_iter().flat_map(|env| between.map(|format| (env, format))) {
                for passed in [[&[env], format, &["HF_TOKEN"]].concat(), [&[env, "FOO=bar", env], format, &["HF_TOKEN"]].concat()] {
                    for argv in [[command, &passed[..], rest].concat(), [command, rest, &passed[..]].concat()] {
                        let argv = strings(&argv);
                        let refused = check_blocked_flag_value_substrings(&hf, Some(tier), &argv).is_err();
                        // `sandbox exec` and `spawn` read the format flag as the value of `-e`.
                        assert_eq!(refused, strips, "{argv:?} at {tier:?}");
                        assert_eq!(pill_proto::integrations_exec::blocked_flag_value_substring(&rules, &[], &hf.runtime.args, &argv).is_some(), strips, "{argv:?} at {tier:?}, on the node");
                    }
                }
            }
        }
    }
}

/// `itm_01MB70ZEN3W2X76TG9C72J8QW6`: `hf` reads the value of `-e` line by line,
/// so a word that starts like a flag and names the token on a later line takes
/// it once `--format <x>` is out of the call. Every character its
/// `splitlines` breaks at is tried, on the five that take the flag out.
#[test]
fn hugging_face_holds_a_token_on_a_later_line_behind_a_format_flag() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let formats: [&[&str]; 6] = [&["--format", "json"], &["--format=json"], &["--json"], &["--no-truncate"], &["--quiet"], &["-q"]];
    for (command, rest, _) in HUGGING_FACE_ENV_COMMANDS.into_iter().filter(|(_, _, strips)| *strips) {
        for tier in [ReadOnly, Standard, Admin] {
            let rules = hf.runtime.flag_value_substrings_blocked_at(Some(tier));
            for cut in ["\n", "\r", "\u{b}", "\u{c}", "\u{1c}", "\u{1d}", "\u{1e}", "\u{85}", "\u{2028}", "\u{2029}"] {
                for value in ["--x=1", "--x", "-x=1", "-x"].map(|start| format!("{start}{cut}HF_TOKEN")) {
                    for passed in ["-e", "--env"].into_iter().flat_map(|env| formats.map(|format| [&[env], format, &[value.as_str()]].concat())) {
                        for argv in [[command, &passed[..], rest].concat(), [command, rest, &passed[..]].concat()] {
                            let argv = strings(&argv);
                            match check_blocked_flag_value_substrings(&hf, Some(tier), &argv) {
                                Err(RunnerError::BlockedFlagValueSubstring { rule, substring }) => assert_eq!((rule.subcommand.as_ref(), substring.as_str()), (Some(&strings(command)), "HF_TOKEN"), "{argv:?} at {tier:?}"),
                                other => panic!("{argv:?} at {tier:?}: {other:?}"),
                            }
                            assert!(pill_proto::integrations_exec::blocked_flag_value_substring(&rules, &[], &hf.runtime.args, &argv).is_some(), "{argv:?} at {tier:?}, on the node");
                            assert!(why_refused_at(&hf, tier, &argv).is_some(), "{argv:?} at {tier:?}");
                        }
                    }
                }
            }
        }
        // A value over several lines without the token runs.
        for tier in [Standard, Admin] {
            for format in formats {
                let argv = strings(&[command, &["-e", "A=1\nB=2"], format, rest].concat());
                assert!(hugging_face_runs(&hf, tier, &argv), "{argv:?} runs at {tier:?}");
            }
        }
    }
}

/// The seven keep their everyday calls at Standard and Admin, and what the
/// rules cost is what `AUDIT.md` says.
#[test]
fn hugging_face_env_commands_keep_their_everyday_calls() {
    use CapabilityTier::{Admin, Standard};
    let (hf, _) = load("huggingface");
    let runs: [&[&str]; 22] = [
        &["spaces", "variables", "add", "me/space", "-e", "DEBUG=1", "--env", "MODEL_ID=gpt2"],
        &["spaces", "variables", "add", "me/space", "-e", "DEBUG=1", "--json"],
        &["spaces", "variables", "delete", "me/space", "HF_TOKEN", "--yes"],
        &["spaces", "secrets", "add", "me/space", "-s", "HF_TOKEN"],
        &["spaces", "secrets", "add", "me/space", "--secrets-file", ".env.secrets"],
        &["repos", "create", "me/model", "--private", "--json"],
        &["repos", "create", "me/space", "--type", "space", "--sdk", "docker", "-e", "FOO=bar", "-s", "HF_TOKEN", "--json"],
        &["repos", "create", "me/space", "--type", "space", "--json", "-e", "FOO=bar", "-s", "HF_TOKEN"],
        &["repos", "duplicate", "org/space", "me/space", "--type", "space", "--flavor", "l4x4", "--secrets", "HF_TOKEN", "--private"],
        &["repos", "duplicate", "org/space", "--type", "space", "--secrets-file", ".env.secrets", "--quiet"],
        &["endpoints", "deploy", "ep", "--repo", "gpt2", "-e", "MAX_TOKENS=512", "--secrets", "HF_TOKEN", "--format", "json"],
        &["endpoints", "deploy", "ep", "--format", "json", "--repo", "gpt2", "--secrets=HF_TOKEN"],
        &["sandbox", "create", "ubuntu:24.04", "-s", "HF_TOKEN", "--no-truncate"],
        &["sandbox", "create", "--pool", "pool-1", "--env", "LOG_LEVEL=debug", "-q"],
        &["sandbox", "create", "--json", "--forward-hf-token"],
        &["sandbox", "exec", "-e", "FOO=bar", "sb1", "--", "python", "app.py"],
        &["sandbox", "exec", "sb1", "--", "sed", "-e", "s/foo/bar/", "notes.txt"],
        &["sandbox", "exec", "sb1", "--", "bash", "-ec", "ls"],
        &["sandbox", "exec", "sb1", "--", "bash", "-c", "echo $HF_TOKEN"],
        &["sandbox", "exec", "sb1", "--", "tool", "--json", "HF_TOKEN"],
        &["sandbox", "spawn", "-w", "/app", "-e", "PORT=8000", "sb1", "--", "uvicorn", "app:app"],
        &["sandbox", "spawn", "sb1", "--", "python", "-m", "http.server", "8000"],
    ];
    let cost: [&[&str]; 11] = [
        &["repos", "create", "me/space", "-e", "HF_TOKEN_PATH=/x"],
        &["repos", "create", "-e", "FOO=bar", "me/HF_TOKEN-demo"],
        &["repos", "create", "me/space", "-s", "--json", "HF_TOKEN"],
        &["repos", "create", "--json", "me/HF_TOKEN-demo"],
        &["repos", "create", "--format", "json", "me/HF_TOKEN-demo"],
        &["sandbox", "exec", "-e", "FOO=bar", "sb1", "--", "printenv", "HF_TOKEN"],
        &["sandbox", "exec", "sb1", "--", "grep", "-e", "HF_TOKEN", "notes.txt"],
        &["sandbox", "exec", "sb1", "--", "bash", "-ec", "echo $HF_TOKEN"],
        &["sandbox", "exec", "sb1", "--", "docker", "run", "--env-file", ".env", "img"],
        &["sandbox", "spawn", "sb1", "--", "grep", "-e", "HF_TOKEN", "notes.txt"],
        &["sandbox", "spawn", "sb1", "--", "docker", "run", "--env-file", ".env", "img"],
    ];
    for tier in [Standard, Admin] {
        for argv in runs {
            assert!(hugging_face_runs(&hf, tier, &strings(argv)), "{argv:?} runs at {tier:?}");
        }
        for argv in cost {
            assert!(hf.runtime.tier_allows(tier, &strings(argv)) && why_refused_at(&hf, tier, &strings(argv)).is_some(), "{argv:?} at {tier:?}");
        }
    }
}

/// `itm_01MB1ARZ1HT1D60ZJFGFKAG6RR`: `hf auth revoke` takes tokens as plain
/// arguments and signs nothing, so neither the `--token` rule nor the
/// profile's read token holds it, and `hf auth token` prints that token.
/// Subcommand blocks have no level: refused at Read-only and Standard alike.
#[test]
fn hugging_face_never_revokes_or_prints_a_token() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let blocked = &hf.runtime.blocked_subcommands;
    // The runner's own check, then the node's: neither is given a level.
    let paths = |argv: &[String]| [check_blocked_subcommands(&hf, argv).is_err(), pill_proto::integrations_exec::blocked_prefix(blocked, &[], &hf.runtime.args, argv).is_some()];
    for argv in [
        &["auth", "revoke", "hf_x"][..],
        &["auth", "revoke", "hf_x", "hf_y"],
        &["auth", "revoke", "--", "hf_x"],
        &["auth", "--format", "json", "revoke", "hf_x"],
        &["--format", "json", "auth", "revoke", "hf_x"],
        &["AUTH", "Revoke", "hf_x"],
        &["auth", "token"],
        &["auth", "token", "--quiet"],
        &["--", "auth", "token"],
    ] {
        let argv = strings(argv);
        assert_eq!(paths(&argv), [true; 2], "{argv:?} is refused at every level");
        // No level's flags name it. Read-only lists neither command. Above
        // it, `auth` is listed whole, so the block above is what refuses
        // these, and the list, read exactly, any other first word as well.
        for tier in [ReadOnly, Standard, Admin] {
            assert_eq!(hf.runtime.tier_allows(tier, &argv), tier != ReadOnly && argv[0] == "auth", "{argv:?} at {tier:?}");
            assert!(refused_at(&hf, tier, &argv).is_none(), "{argv:?} at {tier:?}");
        }
    }
    for argv in [
        &["auth", "whoami", "--format", "json"][..],
        &["auth", "list"],
        &["auth", "switch", "--token-name", "token"],
        &["models", "list", "--search", "token"],
        &["download", "me/revoke", "token"],
    ] {
        assert_eq!(paths(&strings(argv)), [false; 2], "{argv:?} runs");
    }
}

/// `itm_01MB25ENP0HYF3VE9292FC7A24`, `itm_01MB5XK5BKMTEVD01FPYJNV6YW`:
/// `hf <name>` runs the extension `<name>`, and `hf` also answers to its
/// group's registered name, `extensions | ext`, which no blocked word can
/// spell. So every level runs only what it lists, read exactly: Standard and
/// Admin `hf`'s own top-level commands (`cli/hf.py`, 2.7.0), Read-only the
/// commands that only read.
#[test]
fn hugging_face_runs_no_extension_at_any_level() {
    use CapabilityTier::{Admin, ReadOnly, Standard};
    const OWN: [&str; 27] = [
        "sync", "cp", "download", "upload", "env", "version", "lfs-enable-largefiles", "lfs-multipart-upload", "auth", "billing", "buckets", "cache", "collections", "datasets",
        "discussions", "jobs", "models", "papers", "repos", "resource-groups", "sandbox", "skills", "spaces", "webhooks", "endpoints", "extensions", "ext",
    ];
    let (hf, _) = load("huggingface");
    assert_eq!(hf.check(None, true), Ok(()));
    let levels = hf.runtime.tier_subcommands.as_ref().expect("a list for every level");
    let own: Vec<Vec<String>> = OWN.iter().map(|word| strings(&[word])).collect();
    assert_eq!(levels.given(Standard), Some(own.as_slice()));
    assert_eq!(levels.given(Admin), Some(own.as_slice()));
    assert!(!hf.runtime.allow_read_only_stdin(), "a Read-only call could answer a prompt");

    for argv in [
        // A planted or installed extension, by its own name.
        &["x", "-c", "id"][..],
        &["claude"],
        &["hf-claude", "--help"],
        &["agents", "run", "x"],
        &["--", "claude"],
        &["--format", "json", "claude"],
        // The group by its registered name, one word with spaces in it.
        &["extensions | ext", "install", "someone/hf-x"],
        &["extensions | ext", "exec", "x"],
        &["extensions | ext", "update"],
        &["extensions | ext", "list"],
        &["extensions|ext", "install", "someone/hf-x"],
        // `hf` reads its commands' names exactly: any other case is an extension's.
        &["Upload", "me/model"],
        &["Download", "me/model"],
        &[" download", "me/model"],
        &["downloads", "me/model"],
        &[],
    ] {
        let argv = strings(argv);
        for tier in [ReadOnly, Standard, Admin] {
            assert!(!hf.runtime.tier_allows(tier, &argv), "{argv:?} is refused at {tier:?}");
        }
    }
    // By name through the group: blocked at every level.
    for group in ["extensions", "ext"] {
        for sub in ["install", "update", "exec"] {
            for argv in [&[group, sub, "claude"][..], &[group, "--format", "json", sub, "claude"]] {
                assert!(check_blocked_subcommands(&hf, &strings(argv)).is_err(), "{argv:?} is refused at every level");
            }
            assert!(!hf.runtime.tier_allows(ReadOnly, &strings(&[group, sub, "claude"])), "{group} {sub} is no Read-only command");
        }
    }
    for argv in [
        &["download", "me/model", "config.json"][..],
        &["upload", "me/model", "/work/out", "."],
        &["auth", "whoami", "--format", "json"],
        &["jobs", "run", "python:3.12", "python", "train.py", "--token", "hf_x"],
        &["jobs", "ps", "--all", "--namespace", "me", "--limit", "100", "--format", "json"],
        &["sandbox", "exec", "id", "--", "claude"],
        &["repos", "create", "me/model"],
        &["models", "list", "--search", "claude"],
        &["ext", "list"],
        &["extensions", "remove", "claude"],
        &["version"],
    ] {
        let argv = strings(argv);
        for tier in [Standard, Admin] {
            assert!(hugging_face_runs(&hf, tier, &argv), "{argv:?} runs at {tier:?}");
        }
    }
}

/// Whether every rule the manifest gives `tier` lets `argv` run.
fn hugging_face_runs(hf: &IntegrationManifest, tier: CapabilityTier, argv: &[String]) -> bool {
    hf.runtime.tier_allows(tier, argv) && why_refused_at(hf, tier, argv).is_none()
}

/// A manifest's level as the hub's own rules name it.
fn wire_tier(tier: CapabilityTier) -> pill_proto::integrations::CapabilityTier {
    use pill_proto::integrations::CapabilityTier as Wire;
    match tier {
        CapabilityTier::ReadOnly => Wire::ReadOnly,
        CapabilityTier::Standard => Wire::Standard,
        CapabilityTier::Admin => Wire::Admin,
    }
}

/// `itm_01MB5XK5BKMTEVD01FPYJNV6YW`: Read-only runs the commands of `hf`
/// 2.7.0 that only read, whatever the profile's own token may do, and so a
/// Read-only grant may use a Standard or Admin profile for them.
#[test]
fn hugging_face_read_only_only_reads() {
    use pill_proto::integrations_exec::{tier_allows_offered, IntegrationTierRules};
    use CapabilityTier::{Admin, ReadOnly, Standard};
    let (hf, _) = load("huggingface");
    let levels = hf.runtime.tier_subcommands.clone().expect("a list for every level");
    let rules = IntegrationTierRules { read_only: levels.read_only, standard: levels.standard, admin: levels.admin };
    let offered: Vec<_> = hf.runtime.capability_tiers.iter().copied().map(wire_tier).collect();
    let granted = |grant: CapabilityTier, own: CapabilityTier, argv: &[String]| tier_allows_offered(&rules, &offered, wire_tier(grant), wire_tier(own), argv).is_ok();
    for argv in [
        &["auth", "whoami", "--format", "json"][..],
        &["jobs", "ps", "--all", "--namespace", "me", "--limit", "100", "--format", "json"],
        &["jobs", "scheduled", "ls"],
        &["download", "me/model", "config.json"],
        &["models", "list", "--search", "claude"],
        &["datasets", "ls", "me/data"],
        &["endpoints", "catalog", "ls"],
        &["repos", "tag", "list", "me/model"],
        &["spaces", "secrets", "ls", "me/space"],
        &["spaces", "zero-gpu", "quota"],
        &["webhooks", "ls"],
        &["ext", "list"],
        &["version"],
    ] {
        let argv = strings(argv);
        assert!(hugging_face_runs(&hf, ReadOnly, &argv), "{argv:?} runs at Read-only");
        for own in [ReadOnly, Standard, Admin] {
            assert!(granted(ReadOnly, own, &argv), "{argv:?} runs on a Read-only grant with a profile of {own:?}");
        }
    }
    for argv in [
        // Writes to the Hub or to a folder.
        &["upload", "me/model", "/work/out", "."][..],
        &["cp", "hf://me/model/a", "/work/a"],
        &["sync", "hf://buckets/me/b", "/work/b"],
        &["repos", "cp", "hf://me/model/a", "/work/a"],
        &["repos", "create", "me/model"],
        &["repos", "tag", "create", "me/model", "v1"],
        &["repos", "branch", "delete", "me/model", "dev"],
        &["buckets", "cp", "hf://buckets/me/b/a", "/work/a"],
        &["buckets", "sync", "hf://buckets/me/b", "/work/b"],
        &["discussions", "comment", "me/model", "5", "--body", "x"],
        &["spaces", "secrets", "add", "me/space", "-s", "A=b"],
        &["spaces", "restart", "me/space"],
        &["webhooks", "create"],
        // Paid compute, and commands run in it.
        &["jobs", "run", "python:3.12", "python"],
        &["jobs", "uv", "run", "x.py"],
        &["jobs", "scheduled", "trigger", "id"],
        &["endpoints", "deploy", "x"],
        &["endpoints", "catalog", "deploy", "--repo", "me/model"],
        &["sandbox", "create"],
        &["sandbox", "exec", "id", "--", "id"],
        &["billing", "credits", "purchase-link", "50"],
        // Kept tokens, the cache and extensions on the machine.
        &["auth", "login"],
        &["auth", "logout"],
        &["auth", "switch", "--token-name", "work"],
        &["cache", "rm", "model/me/model"],
        &["cache", "prune"],
        &["extensions", "remove", "x"],
        // Reads that run SQL, print secrets, or print a local file.
        &["datasets", "sql", "SELECT 1"],
        &["webhooks", "info", "id"],
        &["endpoints", "describe", "x"],
        &["models", "card", "/proc/self/environ"],
        &["datasets", "card", "me/data"],
        &["spaces", "card", "me/space"],
        // A group alone, and a flag between its words.
        &["models"],
        &["jobs", "--format", "json", "ps"],
    ] {
        let argv = strings(argv);
        assert!(!hf.runtime.tier_allows(ReadOnly, &argv), "{argv:?} is refused at Read-only");
        for own in [ReadOnly, Standard, Admin] {
            assert!(!granted(ReadOnly, own, &argv), "{argv:?} is refused on a Read-only grant with a profile of {own:?}");
        }
    }
}

/// These `AUDIT.md` files print their Read-only list, a line to a command
/// group, under a line with their number ("154 commands:"). Both say what the
/// manifest does: the same commands, each once, and the same count.
#[test]
fn the_audits_read_only_list_is_the_manifests() {
    for folder in ["aws", "azure", "huggingface"] {
        let audit = std::fs::read_to_string(integrations_dir().join(folder).join("AUDIT.md")).unwrap();
        let mut lines = audit.lines().skip_while(|line| !line.ends_with(" commands:"));
        let count: usize = lines.next().and_then(|line| line.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{folder}: AUDIT.md gives the number of Read-only commands"));
        let mut audited: Vec<Vec<String>> = Vec::new();
        for line in lines.skip_while(|line| line.is_empty()).take_while(|line| line.starts_with("- `")) {
            // Every other piece between backticks is a name: the group, then its commands.
            let names: Vec<Vec<String>> = line.split('`').skip(1).step_by(2).map(shell_words).collect();
            match names.split_first() {
                Some((alone, [])) => audited.push(alone.clone()),
                Some((group, commands)) => audited.extend(commands.iter().map(|command| [group.clone(), command.clone()].concat())),
                None => panic!("{folder}: {line:?}"),
            }
        }
        let (manifest, _) = load(folder);
        let mut listed = manifest.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.clone()).unwrap_or_default();
        assert_eq!(count, listed.len(), "{folder}: AUDIT.md's number of Read-only commands");
        listed.sort();
        audited.sort();
        let mut once = listed.clone();
        once.dedup();
        assert_eq!(once, listed, "{folder}: a command listed twice");
        assert_eq!(audited, listed, "{folder}: AUDIT.md's Read-only list");
    }
}

/// INT-7B Review 1 (CircleCI P1-1, Google Cloud P2-1/P2-2 and minors 1, 4,
/// 5, Argo CD P2-3/P2-4): each fix refuses what the review reached, and the
/// calls agents make every day still pass at Read-only.
#[test]
fn devops_built_ins_refuse_what_review_reached_and_keep_everyday_calls() {
    let refused = |folder: &str, manifest: &IntegrationManifest, argv: &[&str]| {
        let argv = strings(argv);
        let flag = check_blocked_flags_for_tier(manifest, CapabilityTier::ReadOnly, &argv).is_err();
        let sub = check_blocked_subcommands(manifest, &argv).is_err();
        assert!(flag || sub, "{folder}: {argv:?} is refused");
    };
    let passes = |folder: &str, manifest: &IntegrationManifest, argv: &[&str]| {
        let argv = strings(argv);
        assert!(check_blocked_flags_for_tier(manifest, CapabilityTier::ReadOnly, &argv).is_ok(), "{folder}: {argv:?} passes its flags");
        assert!(check_blocked_subcommands(manifest, &argv).is_ok(), "{folder}: {argv:?} passes its subcommands");
    };

    // CircleCI: --jq reads the environment (the kept CIRCLE_TOKEN), at every
    // level; env subst expands it; -o/--output write files at Read-only only.
    let (circleci, _) = load("circleci");
    for argv in [
        &["auth", "me", "--json", "--jq", "$ENV.CIRCLE_TOKEN|explode"][..],
        &["run", "list", "--jq=env.CIRCLE_TOKEN"],
        &["--JQ", ".", "project", "list"],
        &["my", "runs", "--", "--jq", "."],
        &["env", "subst", "${CIRCLE_TOKEN}"],
        &["--config", "/tmp/other.yml", "auth", "me"],
        &["-c", "/tmp/other.yml", "run", "list"],
        &["artifact", "5034460f", "-o", "/tmp/x"],
        &["job", "artifact", "5034460f", "--output=/tmp/x"],
    ] {
        refused("circleci", &circleci, argv);
    }
    for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
        assert!(check_blocked_flags_for_tier(&circleci, tier, &strings(&["run", "list", "--jq", "."])).is_err(), "--jq at {tier:?}");
        assert!(check_blocked_flags_for_tier(&circleci, tier, &strings(&["artifact", "5034460f", "-o", "out"])).is_ok(), "downloads at {tier:?}");
    }
    for argv in [&["auth", "me", "--json"][..], &["run", "list", "--project", "gh/org/repo", "--json"], &["run", "get", "1", "--failure-report"], &["artifact", "5034460f", "--json"], &["config", "validate", ".circleci/config.yml"]] {
        passes("circleci", &circleci, argv);
    }

    // Google Cloud: every get-credentials, TPU VM shell, credential minter,
    // developer and browser command, and impersonation.
    let (gcp, gcp_raw) = load("gcp");
    for argv in [
        &["container", "fleet", "memberships", "get-credentials", "m"][..],
        &["container", "hub", "memberships", "get-credentials", "m"],
        &["container", "aws", "clusters", "get-credentials", "c"],
        &["container", "azure", "clusters", "get-credentials", "c"],
        &["container", "attached", "clusters", "get-credentials", "c"],
        &["edge-cloud", "container", "clusters", "get-credentials", "c"],
        &["anthos", "auth", "login"],
        &["compute", "tpus", "tpu-vm", "ssh", "vm"],
        &["compute", "tpus", "tpu-vm", "scp", "a", "vm:b"],
        &["compute", "tpus", "queued-resources", "ssh", "q"],
        &["compute", "tpus", "queued-resources", "scp", "a", "q:b"],
        &["sql", "generate-login-token"],
        &["storage", "hmac", "create", "sa@p.iam.gserviceaccount.com"],
        &["iam", "service-accounts", "keys", "upload", "key.pem", "--iam-account", "sa"],
        &["iam", "service-accounts", "sign-jwt", "in.json", "out.jwt", "--iam-account", "sa"],
        &["iam", "service-accounts", "sign-blob", "in", "out", "--iam-account", "sa"],
        &["meta", "debug"],
        &["preview", "compute", "instances", "list"],
        &["app", "browse"],
        &["app", "open-console"],
        &["projects", "list", "--impersonate-service-account", "admin@p.iam.gserviceaccount.com"],
        &["--impersonate-service-account=admin@p.iam.gserviceaccount.com", "projects", "list"],
    ] {
        refused("gcp", &gcp, argv);
    }
    for argv in [&["projects", "list", "--format=json"][..], &["compute", "instances", "list", "--project", "p", "--format=json"], &["logging", "read", "severity>=ERROR", "--limit", "20"], &["container", "clusters", "list", "--project", "p"]] {
        passes("gcp", &gcp, argv);
    }
    let read_only = &gcp_raw["runtime"]["tier_subcommands"]["read_only"];
    assert!(!read_only.as_array().unwrap().iter().any(|p| p == &serde_json::json!(["container", "clusters", "describe"])), "container clusters describe (legacy masterAuth) is not Read-only");

    // Argo CD: cobra aliases, project role tokens, another context, and a
    // server field a run from another machine may reach.
    let (argocd, argocd_raw) = load("argocd");
    for argv in [
        &["ctx", "other"][..],
        &["project", "edit", "p"],
        &["proj", "role", "create-token", "p", "r"],
        &["proj", "role", "token-create", "p", "r"],
        &["project", "role", "create-token", "p", "r"],
        &["project", "role", "token-create", "p", "r"],
        &["--argocd-context", "other", "app", "list"],
        &["app", "list", "--argocd-context=other"],
    ] {
        refused("argocd", &argocd, argv);
    }
    for argv in [&["app", "list", "-o", "json"][..], &["app", "get", "my-app", "-o", "json"], &["proj", "role", "list", "p"], &["account", "get-user-info", "-o", "json"]] {
        passes("argocd", &argocd, argv);
    }
    let server = argocd_raw["auth"]["fields"].as_array().unwrap().iter().find(|f| f["name"] == "server").unwrap();
    assert_eq!(server["type"], "host", "the server is a host field, so a run from elsewhere may reach it");
}

/// INT-5A: Lighthouse's everyday audits pass every check, and its pinned
/// flags (`--chrome-flags=--headless=new`, `--no-enable-error-reporting`)
/// are the manifest's own: `blocked_flags`, `blocked_arg_substrings` and
/// `block_dotted_flags` read a caller's words only. A dotted form of a
/// blocked option (`--plugins.0`) is refused as yargs would nest it.
#[test]
fn lighthouse_pins_headless_and_no_error_reporting() {
    let (manifest, _) = load("lighthouse");
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.runtime.args, strings(&["--chrome-flags=--headless=new", "--no-enable-error-reporting"]));
    for argv in [
        &["https://example.com", "--output=json", "--output-path=./report.json", "--quiet"][..],
        &["https://example.com", "--only-categories=performance,seo", "--preset=desktop"],
        &["https://example.com", "--throttling-method=provided", "--form-factor=mobile"],
        &["--version"],
    ] {
        assert_eq!(refused_by(&manifest, &strings(argv)), None, "{argv:?} passes");
        assert!(check_blocked_arg_substrings(&manifest, &strings(argv)).is_ok(), "{argv:?} holds no blocked substring");
        assert!(check_blocked_dotted_flags(&manifest, &strings(argv)).is_ok(), "{argv:?} has no dotted flag");
    }
    for argv in [&["https://example.com", "--plugins.0=lighthouse-plugin-x"][..], &["https://example.com", "--chrome-flags.0=--remote-debugging-address=0.0.0.0"], &["https://example.com", "--screenEmulation.disabled"]] {
        assert!(matches!(check_blocked_dotted_flags(&manifest, &strings(argv)), Err(RunnerError::BlockedDottedFlag)), "{argv:?}");
    }
}

/// INT-5A Review 1 P1-1: yargs-parser camel-cases any hyphenated key a
/// caller writes and sets the declared option it matches (Lighthouse runs
/// it without `.strict()`), so `--config-path-`, `---config-path` and the
/// like all reach `configPath`, past exact-name `blocked_flags`. Every such
/// spelling keeps the option's own text after its leading dashes (or after
/// one `_` right after them, refused as `--_`), which
/// `runtime.blocked_arg_substrings` refuses in any case, anywhere in a word;
/// the negated `--no-chrome-flags` (which adds `false` to Chrome's flags)
/// and `--no-enable-error-reporting=false` are refused too. The
/// manifest's quick examples still pass every check.
#[test]
fn lighthouse_refuses_every_yargs_spelling_of_its_blocked_options() {
    let (manifest, value) = load("lighthouse");
    assert_eq!(
        manifest.runtime.blocked_arg_substrings,
        strings(&["--config", "--plugins", "--chrome", "--no-chrome", "--port", "--hostname", "--view", "--enable", "--no-enable", "--cli", "--_", "--no-_"])
    );
    let url = "https://example.com";
    for word in [
        "--config-path-=./evil.mjs",
        "--config--path=x",
        "--config-_path=x",
        "---config-path=x",
        "--CONFIG-PATH=x",
        "--configPath=x",
        "--chrome-flags-=--remote-debugging-port=9333",
        "--chrome_flags-=x",
        "--chromeFlags=x",
        "--no-chrome-flags",
        "--plugins-=lighthouse-plugin-x",
        "--port-=9222",
        "--hostname-=10.0.0.1",
        "--enable-error-reporting-=true",
        "--enable_error-reporting=true",
        "--enableErrorReporting",
        "--no-enable-error-reporting=false",
        "--view-",
        "--chrome-ignore-default-flags-",
        "--cli-flags-path-=./f.json",
        // Review 2 (#28723): yargs-parser 22 drops a `_` right after the
        // leading dashes without capitalizing what follows it.
        "--_config-path=./evil.mjs",
        "--_config_path-=x",
        "--_CONFIG-PATH=x",
        "--_chrome-flags=--remote-debugging-port=9333",
        "--_plugins-=lighthouse-plugin-x",
        "--_port-=9222",
        "--_hostname-=10.0.0.1",
        "--_enable-error-reporting=true",
        "--_view-",
        "--_chrome-ignore-default-flags",
        "--no-_chrome-flags",
    ] {
        for argv in [vec![url.to_owned(), word.to_owned()], vec![word.to_owned(), url.to_owned()]] {
            assert!(matches!(check_blocked_arg_substrings(&manifest, &argv), Err(RunnerError::BlockedArgSubstring { .. })), "{argv:?} is refused");
        }
    }
    // The two-word form: the option word alone is refused, its value never read.
    assert!(matches!(check_blocked_arg_substrings(&manifest, &strings(&[url, "--_config-path", "./evil.mjs"])), Err(RunnerError::BlockedArgSubstring { .. })));
    // The pinned args are the manifest's: they hold `--chrome` and
    // `--no-enable` and run, because only a caller's words are read.
    assert!(check_blocked_arg_substrings(&manifest, &strings(&[url])).is_ok());
    let examples: Vec<&str> = value["agent_hints"]["quick_examples"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
    assert!(!examples.is_empty());
    for example in examples {
        let words: Vec<String> = example.split_whitespace().skip(1).map(str::to_owned).collect();
        assert_eq!(refused_by(&manifest, &words), None, "{example}");
        assert!(check_blocked_arg_substrings(&manifest, &words).is_ok(), "{example}");
        assert!(check_blocked_dotted_flags(&manifest, &words).is_ok(), "{example}");
    }
}

/// A built-in, calls its Read-only list runs, and calls it refuses.
type ReadOnlyList = (&'static str, &'static [&'static [&'static str]], &'static [&'static [&'static str]]);

/// INT-6A (Review 1 #28741 P2-4): the quick examples that write files run at
/// Standard and are refused at Read-only; `-owts` and the media-copy and
/// license-key flags are refused at every level; the Read-only lists of
/// Auto-Editor and VHS hold; MediaInfo and Auto-Editor refuse URL inputs.
#[test]
fn int6a_quick_examples_run_at_standard_and_read_only_lists_hold() {
    let standard: &[(&str, &[&[&str]])] = &[
        ("whisper-cpp", &[&["-m", "models/ggml-base.en.bin", "-f", "talk.wav", "-osrt", "-of", "talk"], &["-m", "models/ggml-base.en.bin", "-f", "talk.wav", "-ml", "1", "-sow", "-oj", "-of", "talk_words"], &["-m", "models/ggml-small.bin", "-f", "interview.wav", "-l", "auto", "-ovtt", "-of", "interview"]]),
        ("opentimelineio", &[&["-i", "show.otio", "--video-only", "--flatten", "video", "--trim", "00:00:10:00", "00:01:00:00", "-o", "trimmed.otio"], &["-i", "show.otio", "--redact", "-o", "shareable.otio"]]),
        ("opencolorio", &[&["--iconfig", "show/config.ocio", "--oconfig", "show/config.tidy.ocio"]]),
    ];
    for (folder, calls) in standard {
        let (manifest, _) = load(folder);
        for call in *calls {
            let argv = strings(call);
            assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::Standard, &argv).is_ok(), "{folder}: {argv:?} runs at Standard");
            assert!(refused_by(&manifest, &argv).is_some(), "{folder}: {argv:?} writes, so Read-only refuses it");
        }
    }
    let every_level: &[(&str, &[&str])] = &[
        ("whisper-cpp", &["-f", "a.wav", "-owts"]),
        ("opentimelineio", &["-i", "a.otio", "--cop=d"]),
        ("auto-editor", &["--licence-key", "k", "in.mp4"]),
        ("mediainfo", &["--LogFile=x", "a.mov"]),
        ("vhs", &["demo.tape", "--publish"]),
    ];
    for (folder, call) in every_level {
        let (manifest, _) = load(folder);
        let argv = strings(call);
        assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::Standard, &argv).is_err(), "{folder}: {argv:?} is refused at Standard too");
    }
    let lists: &[ReadOnlyList] = &[
        ("auto-editor", &[&["info"], &["levels"], &["subdump"], &["desc"]], &[&["talk.mp4", "--no-open", "-o", "cut.mp4"], &["whisper", "a.wav", "m.bin"], &["cache", "clear"]]),
        ("vhs", &[&["validate"], &["themes"]], &[&["demo.tape"], &["new", "demo"]]),
    ];
    for (folder, allowed, refused) in lists {
        let (manifest, _) = load(folder);
        let read_only = manifest.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.clone()).unwrap_or_default();
        let want: Vec<Vec<String>> = allowed.iter().map(|words| strings(words)).collect();
        assert_eq!(read_only, want, "{folder}: its Read-only list");
        for words in *allowed {
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "{folder}: {words:?} at Read-only");
        }
        for words in *refused {
            assert!(!manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "{folder}: {words:?} is not on its Read-only list");
            assert!(manifest.runtime.tier_allows(CapabilityTier::Standard, &strings(words)), "{folder}: {words:?} runs at Standard");
        }
    }
    for (folder, inputs) in [("mediainfo", &["https://example.com/a.mp4", "sftp://host/a.mov", "file:///etc/passwd", "ftp://host/a"][..]), ("auto-editor", &["https://example.com/v", ":mic"][..])] {
        let (manifest, _) = load(folder);
        for input in inputs {
            assert!(check_blocked_arg_prefixes(&manifest, &strings(&[input])).is_err(), "{folder}: {input} is refused");
        }
        assert!(check_blocked_arg_prefixes(&manifest, &strings(&["local.mov"])).is_ok(), "{folder}: a local file runs");
    }
}

/// Firebase at Read-only (`itm_01MAFTE56ABRZE8T5AX5J95TVV`, Review 1 P1-1):
/// a Google account carries its owner's own roles, so the manifest's list is
/// all that holds it. No listed command may change, publish, delete, sign in
/// or out, turn an API on, or print or save a secret, whatever joins it later;
/// the flags that write a file, open a page or let the `crashes.new` trigger
/// poll are held there and run at Standard; and its MCP server, whose tools sign the owner out, runs nowhere.
#[test]
fn firebase_reads_alone_at_read_only() {
    let (firebase, _) = load("firebase");
    assert_eq!(firebase.check(None, true), Ok(()));
    let listed = firebase.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.clone()).expect("a Read-only list");
    let last_words = ["list", "get", "describe", "indexes", "locations", "usage", "log", "sdkconfig", "target", "help"];
    let never = ["hosting:", "apphosting:", "functions:secrets", "functions:config", "functions:lifecycle", "auth:", "login", "logout", "mcp", "appcheck:", "ext:list", "ext:info", "dataconnect:", "developerknowledge:", "remoteconfig:rollouts", "remoteconfig:experiments", "appdistribution:", "crashlytics:", "use", "open", "init"];
    for words in &listed {
        let [command] = words.as_slice() else { panic!("{words:?}: a command is one word") };
        assert!(last_words.contains(&command.rsplit(':').next().unwrap()), "{command} does not read by its name");
        assert!(!never.iter().any(|start| command.starts_with(start)), "{command} is left to Standard (AUDIT.md, Read-only)");
        assert!(check_blocked_subcommands(&firebase, words).is_ok(), "{command} is listed and blocked");
    }
    for call in [&["projects:list", "--json"][..], &["functions:list", "--project", "demo"], &["firestore:indexes"], &["database:get", "/"], &["help", "deploy"]] {
        assert!(firebase.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(call)), "{call:?} at Read-only");
        assert_eq!(refused_by(&firebase, &strings(call)), None, "{call:?} at Read-only");
    }
    for call in [&["deploy"][..], &["firestore:delete", "--all-collections"], &["firestore:databases:delete", "x"], &["functions:delete", "f"], &["database:set", "/"], &["remoteconfig:rollback"], &["target:apply", "hosting", "a", "b"], &["auth:export", "u.json"], &["functions:secrets:access", "K"], &["hosting:sites:list"], &["remoteconfig:rollouts:list"], &["appdistribution:testers:list"], &["appcheck:services:list"], &["appcheck:services:set", "firestore", "enforced"], &["crashlytics:reports:list"], &["crashlytics:events:list", "--issue-id", "a"], &["crashlytics:heapdumps:status"]] {
        assert!(!firebase.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(call)), "{call:?} is not on its Read-only list");
        assert!(firebase.runtime.tier_allows(CapabilityTier::Standard, &strings(call)), "{call:?} runs at Standard");
    }
    for call in [&["database:get", "/", "-o", "x.json"][..], &["database:get", "/", "-ox.json"], &["remoteconfig:get", "--output=x.json"], &["apps:sdkconfig", "WEB", "--out", "x.js"], &["functions:log", "--open"], &["crashlytics:events:list", "--app", "1:2:web:a", "--issue-id", "a"]] {
        assert!(check_blocked_flags_for_tier(&firebase, CapabilityTier::Standard, &strings(call)).is_ok(), "{call:?} runs at Standard");
        assert!(refused_by(&firebase, &strings(call)).is_some(), "{call:?} is refused at Read-only");
    }
    for call in [&["mcp"][..], &["experimental:mcp"], &["mcp", "--only", "core"], &["--json", "mcp"]] {
        assert!(check_blocked_subcommands(&firebase, &strings(call)).is_err(), "{call:?} runs nowhere");
    }
}

/// Trivy and `gh api` at Read-only
/// (`itm_01MAJW88CH5VBPMMSKSAY47ERQ`): the reads a reviewer needs run; what
/// writes, spends, prints a token or names an output file does not, and still
/// runs at Standard where nothing blocks it. `gh api` is a GET there: every
/// flag that names a method or a body is held, in a cluster (`-iXDELETE`) and
/// after the endpoint too. Trivy runs no Rego, checks bundle or database a
/// Read-only call names, by old names too: Rego there has `http.send`, and
/// what is downloaded stays cached for later runs.
#[test]
fn trivy_and_raw_api_calls_read_alone_at_read_only() {
    let lists: &[ReadOnlyList] = &[
        (
            "trivy",
            &[&["fs", "--scanners", "vuln,secret", "--format", "json", "."], &["image", "alpine:3.20"], &["config", "./infra"], &["repo", "https://github.com/o/r"], &["sbom", "bom.json"], &["convert", "--format", "sarif", "r.json"], &["version"]],
            &[&["kubernetes", "cluster"], &["k8s"], &["clean", "--all"], &["registry", "login", "ghcr.io"], &["vex", "repo", "init"], &["plugin", "list"], &["vm", "disk.img"], &["--output", "x", "fs", "."]],
        ),
        ("github", &[&["api", "user"], &["api", "repos/o/r/pulls?state=closed", "--paginate", "--jq", ".[].number"]], &[&["repo", "delete", "o/r"], &["pr", "merge", "1"], &["--method", "GET", "api", "user"]]),
    ];
    for (folder, reads, refused) in lists {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        for words in *reads {
            let argv = strings(words);
            assert!(manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "{folder}: {words:?} at Read-only");
            assert_eq!(refused_by(&manifest, &argv), None, "{folder}: {words:?} at Read-only");
            assert!(check_blocked_subcommands(&manifest, &argv).is_ok(), "{folder}: {words:?}");
        }
        for words in *refused {
            assert!(!manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "{folder}: {words:?} is not on its Read-only list");
            assert!(manifest.runtime.tier_allows(CapabilityTier::Standard, &strings(words)), "{folder}: {words:?}: Standard has no list");
        }
    }
    let held: &[(&str, &[&[&str]])] = &[
        ("trivy", &[&["fs", "-o", "r.json", "."], &["fs", "--output=r.json", "."], &["image", "--output", "plugin=x", "a"], &["fs", "-c", "/w/trivy.yaml", "/w"], &["fs", "--config", "/w/trivy.yaml", "/w"], &["config", "--config=/w/trivy.yaml", "/w"], &["fs", "--generate-default-config", "."], &["fs", "--cache-dir", "d", "."], &["fs", "--cache-backend", "redis://h", "."], &["fs", "--server", "http://h", "."], &["fs", "--module-dir", "m", "."], &["fs", "--enable-modules", "m", "."], &["fs", "--scanners", "secret", "--ignore-policy", "x.rego", "/w"], &["convert", "--ignore-policy=x.rego", "r.json"], &["config", "--config-check", "/w/checks", "--check-namespaces", "user", "/w"], &["config", "--config-policy", "/w/checks", "/w"], &["config", "--policy=/w/checks", "/w"], &["config", "--checks-bundle-repository", "h/x:1", "/w"], &["image", "--policy-bundle-repository=h/x:1", "a"], &["fs", "--db-repository", "h/db:2", "/w"], &["image", "--java-db-repository=h/db:1", "a"]]),
        ("github", &[&["api", "-X", "DELETE", "repos/o/r"], &["api", "user", "-iXDELETE"], &["api", "user", "-iX=DELETE"], &["api", "user", "--method", "PATCH"], &["api", "user", "-f", "a=b"], &["api", "user", "-Fa=b"], &["api", "user", "--raw-field=a=b"], &["api", "user", "--field", "a=b"], &["api", "graphql", "--input", "-"], &["api", "user", "-H", "X-HTTP-Method-Override: DELETE"], &["api", "user", "--header=X: y"]]),
    ];
    for (folder, calls) in held {
        let (manifest, _) = load(folder);
        for call in *calls {
            let argv = strings(call);
            assert!(refused_by(&manifest, &argv).is_some(), "{folder}: {call:?} at Read-only");
            assert_eq!(refused_at(&manifest, CapabilityTier::Standard, &argv), None, "{folder}: {call:?} at Standard");
        }
    }
    // Trivy pins nothing at either level: a run starts in an empty folder, so
    // no `./trivy.yaml` loads by itself, and Standard names its own.
    let (trivy, _) = load("trivy");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        assert!(trivy.runtime.tier_pins(Some(tier)).args.is_empty(), "{tier:?}");
    }
}

/// BioMCP 1.0 is a new command line: its two servers (`run` is the retired
/// Python client's name for `serve`), its key store and its installer into
/// other agents' folders run nowhere, nor does another config file, which
/// could name a proxy, a CA file or keys, nor its hidden testing options,
/// which write to a path the caller names or answer from one; a file is saved
/// above Read-only alone. Its archives hold two notices beside the program, so the program
/// is named on every platform.
#[test]
fn biomcp_1_0_serves_nothing_keeps_no_key_and_names_its_program() {
    use pill_plugin::installer::{build_manifest_install_plan, InstallPlan, PlatformTarget};
    let (biomcp, _) = load("biomcp");
    assert_eq!(biomcp.check(None, true), Ok(()));
    for call in [&["serve"][..], &["serve", "--http", "0.0.0.0:8080", "--allow-host", "x"], &["run"], &["run", "--mode", "stdio"], &["key", "list"], &["key", "set", "ncbi"], &["skill", "install", "."], &["--format", "json", "skill", "install", "."]] {
        assert!(check_blocked_subcommands(&biomcp, &strings(call)).is_err(), "{call:?} runs nowhere");
    }
    for call in [&["get", "gene", "BRAF", "--config", "c.json"][..], &["--config=c.json", "get", "gene", "BRAF"]] {
        assert!(check_blocked_flags_for_tier(&biomcp, CapabilityTier::Standard, &strings(call)).is_err(), "{call:?} reads another config");
    }
    for flag in ["--record", "--replay", "--observe", "--case-cache"] {
        for call in [vec!["search", "trial", "--condition", "melanoma", flag, "x"], vec![flag, "x", "get", "gene", "BRAF"]] {
            assert!(check_blocked_flags_for_tier(&biomcp, CapabilityTier::Standard, &strings(&call)).is_err(), "{call:?} runs nowhere");
        }
        assert!(check_blocked_flags_for_tier(&biomcp, CapabilityTier::ReadOnly, &strings(&["get", "gene", "BRAF", &format!("{flag}=x")])).is_err(), "{flag}=x runs nowhere");
    }
    let save = strings(&["article", "pdf", "41351423", "--save", "a.pdf"]);
    assert!(check_blocked_flags_for_tier(&biomcp, CapabilityTier::Standard, &save).is_ok());
    assert!(check_blocked_flags_for_tier(&biomcp, CapabilityTier::ReadOnly, &save).is_err(), "Read-only writes no file");
    for call in [&["get", "gene", "BRAF"][..], &["search", "trial", "--condition", "melanoma"], &["skill", "render"], &["help", "key"], &["mcp-config"], &["get", "trial", "NCT02987543", "results", "--record-type", "serious-event"]] {
        assert_eq!(refused_by(&biomcp, &strings(call)), None, "{call:?} runs");
    }
    for (target, program) in [(PlatformTarget::DarwinArm64, "biomcp"), (PlatformTarget::DarwinX86_64, "biomcp"), (PlatformTarget::LinuxArm64, "biomcp"), (PlatformTarget::LinuxX86_64, "biomcp"), (PlatformTarget::WindowsX86_64, "biomcp.exe")] {
        let InstallPlan::Download { version, asset_pattern, .. } = build_manifest_install_plan(&biomcp, target, Path::new("/install"), true).unwrap() else { panic!("{target:?}: a download") };
        assert_eq!((version.as_str(), asset_pattern.as_deref()), ("1.0.4", Some(program)), "{target:?}");
    }
}

/// Read-only output fences on the existing media and document CLIs
/// (`itm_01MA5XAV0K37KRPDV0TRXCZZJV`, from INT-6A Review 1 #28741).
/// FFmpeg, QPDF and ImageMagick name outputs positionally (and QPDF reads
/// `@argfile`s, ImageMagick's coders write or delete on read), so they offer
/// Standard alone. Pandoc writes to stdout unless told otherwise: its writing
/// switches are held at Read-only, in every spelling GetOpt takes, and a Lua
/// reader or writer at every level. Samtools' Read-only level runs the
/// subcommands that report, each one's output switch held there.
#[test]
fn read_only_output_fences_hold() {
    for folder in ["ffmpeg", "qpdf", "imagemagick"] {
        let (manifest, _) = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(manifest.runtime.capability_tiers, vec![CapabilityTier::Standard], "{folder} offers Standard alone");
    }

    let (pandoc, _) = load("pandoc");
    assert_eq!(pandoc.check(None, true), Ok(()));
    let tiered: Vec<&str> = pandoc.runtime.blocked_flags.iter().filter(|f| f.tier == Some(CapabilityTier::ReadOnly) && f.subcommand.is_none()).map(|f| f.flag.as_str()).collect();
    let mut want = vec!["-o".to_string()];
    want.extend((1..="output".len()).map(|n| format!("--{}", &"output"[..n])));
    want.extend((2..="extract-media".len()).map(|n| format!("--{}", &"extract-media"[..n])));
    want.push("--log".to_string());
    want.extend((2..="data-dir".len()).map(|n| format!("--{}", &"data-dir"[..n])));
    assert_eq!(tiered, want, "pandoc's Read-only entries");
    // `-d`/`--defaults` and the `--pdf-engine` family hold at every level now
    // (`pandoc_pins_pdflatex_at_every_level`).
    let writes: &[&[&str]] = &[&["notes.md", "-o", "notes.docx"], &["report.docx", "-t", "gfm", "-o", "report.md"], &["in.md", "--extract-media=media", "-t", "gfm"], &["in.md", "--log", "log.json"]];
    let data_dir: &[&[&str]] = &[&["--data-dir=d", "in.md", "-t", "gfm"], &["--da", "d", "in.md"]];
    let writes: Vec<&[&str]> = writes.iter().chain(data_dir).copied().collect();
    for call in &writes {
        let argv = strings(call);
        assert!(check_blocked_flags_for_tier(&pandoc, CapabilityTier::Standard, &argv).is_ok(), "pandoc: {argv:?} runs at Standard");
        assert!(refused_by(&pandoc, &argv).is_some(), "pandoc: {argv:?} writes, so Read-only refuses it");
    }
    // Ambiguous or other options GetOpt never reads as a fenced one.
    // `--pdf-engin` is ambiguous with `--pdf-engine-opt` and `--d` with `--data-dir`, `--defaults`, `--dpi`.
    for call in [&["in.md", "--lof"][..], &["in.md", "--lot"], &["in.md", "--default-image-extension=png"], &["in.md", "-t", "pdf"], &["in.md", "--pdf-engin=groff", "-t", "pdf"], &["in.md", "--d=x"], &["in.md", "--dpi=300"], &["in.md", "--e=x"], &["--print-default-data-file=templates/default.html5"]] {
        assert_eq!(refused_by(&pandoc, &strings(call)), None, "pandoc: {call:?} runs at Read-only");
    }
    for call in [&["in.md", "-t", "writer.lua"][..], &["--from=reader.LUA", "in.txt"], &["in.md", "-twriter.lua"], &["in.md", "--to", "./w.lua+smart"]] {
        assert!(matches!(check_blocked_arg_substrings(&pandoc, &strings(call)), Err(RunnerError::BlockedArgSubstring { .. })), "pandoc: {call:?} runs Lua");
    }
    for call in [&["notes.md", "-o", "notes.docx"][..], &["paper.md", "--citeproc", "--bibliography", "refs.bib"]] {
        assert!(check_blocked_arg_substrings(&pandoc, &strings(call)).is_ok(), "pandoc: {call:?}");
    }
    // Closed (Review 1 P2-1, `itm_01MABZ0QYBR4G024SWNRX0GKG9`): pandoc runs a writer as Lua when
    // the `-t`/`--to` name ends in `lua`, dot or not (`OutputSettings.hs`). `.lua` cannot see
    // these; `runtime.blocked_flag_value_suffixes` refuses them at every level, in every writer
    // spelling pandoc 3.15 takes (`-t`, `-w`, `--to`, `--wri`, `--writ`, `--write`).
    for call in [&["in.md", "-t", "./wlua"][..], &["in.md", "-t", "wlua+smart"], &["in.md", "--to=w.mylua"]] {
        let argv = strings(call);
        assert!(check_blocked_arg_substrings(&pandoc, &argv).is_ok(), "pandoc: {call:?} holds no .lua");
        assert_eq!(value_suffix_refused(&pandoc, &argv).map(|(_, suffix)| suffix), Some("lua".to_string()), "pandoc: {call:?} runs a no-dot Lua writer");
    }
    // `--t`, `--w` and `--wr` are ambiguous in pandoc 3.15 (rc=6); `--writer` is unknown.
    let writer_flags: Vec<&str> = pandoc.runtime.blocked_flag_value_suffixes.iter().map(|rule| rule.flag.as_str()).collect();
    assert_eq!(writer_flags, ["-t", "-w", "--to", "--wri", "--writ", "--write"], "pandoc's writer spellings");
    for rule in &pandoc.runtime.blocked_flag_value_suffixes {
        assert_eq!((rule.suffix.as_str(), rule.strip_after.clone()), ("lua", strings(&["+", "-"])), "pandoc: {rule:?}");
    }
    let no_dot: &[&[&str]] = &[
        &["in.md", "-w", "./wlua"],
        &["in.md", "-sw./wlua"],
        &["in.md", "-twlua"],
        &["in.md", "-st", "./wlua"],
        &["in.md", "-st./wlua"],
        &["in.md", "-t", "./WLUA"],
        &["in.md", "-t", "./my-wlua"],
        &["in.md", "-t", "/tmp/mydir/wlua+smart-raw_html"],
        &["in.md", "-t", "wlua-smart"],
        &["in.md", "-t", "w.mylua+ext1-ext2"],
        &["in.md", "--to", "./wlua"],
        &["in.md", "--write=/tmp/xlua"],
        &["in.md", "--wri", "./wlua"],
        &["in.md", "--writ=wlua+smart"],
        &["in.md", "--WRITE", "./wlua"],
        &["in.md", "--", "-t", "./wlua"],
        // Fail-safe: a cluster holding `t` or `w` reads the rest as its value.
        &["in.md", "-Vtitle=wlua", "-t", "gfm"],
    ];
    for call in no_dot {
        let argv = strings(call);
        assert!(value_suffix_refused(&pandoc, &argv).is_some(), "pandoc: {call:?} runs a no-dot Lua writer");
    }
    let benign: &[&[&str]] = &[
        &["in.md", "-t", "gfm"],
        &["in.md", "-t", "html5+smart"],
        &["in.md", "-t", "markdown-smart+tex_math_dollars"],
        &["in.md", "-t", "pdf"],
        &["in.md", "-t", "latex"],
        &["in.md", "-t", "lualatex"],
        &["in.md", "-w", "commonmark_x"],
        &["evaluation.md", "--to=docx", "-o", "out.docx"],
        &["lualatex.tex", "-t", "gfm"],
        &["in.md", "-V", "title=wlua", "-t", "gfm"],
        &["in.md", "-M", "author=alua"],
        &["in.md", "-f", "markdown", "--write", "html"],
    ];
    for call in benign {
        let argv = strings(call);
        assert_eq!(value_suffix_refused(&pandoc, &argv), None, "pandoc: {call:?} runs");
    }
    // `.lua` refuses any word holding it, fail-safe.
    for call in [&["https://www.lua.org/manual/5.4/", "-t", "gfm"][..], &["notes.lua.md"]] {
        assert!(check_blocked_arg_substrings(&pandoc, &strings(call)).is_err(), "pandoc: {call:?} holds .lua");
    }
    // `-D`/`--print-default-template FMT` loads FMT as a custom Lua writer whenever it has an
    // extension (`CommandLineOptions.hs:157-164`), so any readable file ran as Lua: refused at
    // every level, in every spelling GetOpt takes (`--p`..`--print-default-` are ambiguous).
    let print_template: Vec<String> = std::iter::once("-D".to_string()).chain((1..="template".len()).map(|n| format!("--print-default-{}", &"template"[..n]))).collect();
    for flag in &print_template {
        let entry = pandoc.runtime.blocked_flags.iter().find(|entry| &entry.flag == flag && entry.subcommand.is_none());
        assert_eq!(entry.map(|entry| entry.tier), Some(None), "pandoc: {flag} holds at every level");
    }
    let runs_lua: &[&[&str]] = &[&["-D", "notes.md"], &["-Dx.txt"], &["-sDx.txt"], &["--print-default-template=x.md"], &["--print-default-t", "x.md"], &["--print-default-template", "notes.md"], &["--PRINT-DEFAULT-TEMPLAT=x.md"], &["in.md", "-VDate=x"]];
    for call in runs_lua {
        let argv = strings(call);
        for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
            match refused_at(&pandoc, tier, &argv) {
                Some(entry) => assert_eq!(entry.tier, None, "pandoc: {argv:?} at {tier:?} is refused by an entry of every level, not {entry:?}"),
                None => panic!("pandoc: {argv:?} runs at {tier:?}"),
            }
        }
    }
    for call in [&["--print-default-data-file=templates/default.html5"][..], &["--print-default-data-file", "templates/default.latex"], &["in.md", "-V", "date=x"], &["--list-extensions=markdown"]] {
        let argv = strings(call);
        assert_eq!(refused_at(&pandoc, CapabilityTier::Standard, &argv), None, "pandoc: {argv:?} runs at Standard");
        assert_eq!(refused_by(&pandoc, &argv), None, "pandoc: {argv:?} runs at Read-only");
    }

    let (samtools, _) = load("samtools");
    assert_eq!(samtools.check(None, true), Ok(()));
    let read_only = samtools.runtime.tier_subcommands.as_ref().and_then(|levels| levels.read_only.clone()).unwrap_or_default();
    let allowed = ["flagstat", "idxstats", "stats", "view", "head", "depth", "coverage", "bedcov", "quickcheck", "samples", "flags"];
    assert_eq!(read_only, allowed.iter().map(|w| strings(&[*w])).collect::<Vec<_>>(), "samtools' Read-only list");
    for words in [&["sort", "-o", "x.bam", "in.bam"][..], &["index", "in.bam"], &["merge", "out.bam", "a.bam", "b.bam"], &["reheader", "--in-place", "h.sam", "in.bam"], &["faidx", "ref.fa"], &["flagstats", "in.bam"], &["--version"]] {
        assert!(!samtools.runtime.tier_allows(CapabilityTier::ReadOnly, &strings(words)), "samtools: {words:?} is not on its Read-only list");
        assert!(samtools.runtime.tier_allows(CapabilityTier::Standard, &strings(words)), "samtools: {words:?} runs at Standard");
    }
    let examples: &[&[&str]] = &[&["flagstat", "-O", "json", "sample.bam"], &["view", "-c", "-q", "30", "sample.sorted.bam", "chr1:100000-200000"], &["coverage", "sample.sorted.bam"], &["view", "-h", "-O", "sam", "in.bam"], &["stats", "-d", "in.bam"], &["depth", "-a", "in.bam"], &["samples", "-h", "in.bam"], &["view", "--output-fmt", "sam", "in.bam"]];
    for call in examples {
        let argv = strings(call);
        assert!(samtools.runtime.tier_allows(CapabilityTier::ReadOnly, &argv), "samtools: {argv:?} at Read-only");
        assert_eq!(refused_by(&samtools, &argv), None, "samtools: {argv:?} runs at Read-only");
    }
    for call in [&["sort", "-o", "s.bam", "in.bam"][..], &["view", "-b", "-o", "out.bam", "in.bam"], &["depth", "-o", "d.tsv", "in.bam"], &["stats", "-S", "RG", "in.bam"]] {
        assert!(check_blocked_flags_for_tier(&samtools, CapabilityTier::Standard, &strings(call)).is_ok(), "samtools: {call:?} runs at Standard");
    }
}

/// `itm_01MABZ0QAAR826WVX4A6KE93TA` (`waves/active` #42867): at Standard,
/// `-o x.pdf` picks an engine from the output format (`-t ms` groff, `-t
/// html` wkhtmltopdf/weasyprint, `-t context` ConTeXt, `-t typst` Typst),
/// and groff, LuaLaTeX, latexmk, an engine path and `-shell-escape` each
/// run a command from argv; a `-d` defaults file after the pin overrode it
/// (to groff, lualatex) and passed `-shell-escape` (pandoc 3.14 probes
/// `job_01MABZQNCHF27ZN096WE502WK4`, `job_01MABZT4Y7YREPQ7N1KT69GJMV`).
/// So `runtime.args` pins `--pdf-engine=pdflatex` (an implicit engine then
/// fails closed, `rc=4`) and every level refuses the switches that move it.
///
/// `--RTS` comes first: pandoc-cli links with GHC's `-rtsopts`, so a
/// caller's `+RTS -S<file>` (or `-s<file>`, `-t<file>`) had the runtime
/// write a stats file anywhere, at Read-only too. `--RTS` ends runtime
/// options, so a later `+RTS` reaches pandoc as a plain word and fails
/// (`rc=6`, nothing written), checked on the 3.14 release binary.
#[test]
fn pandoc_pins_pdflatex_at_every_level() {
    let (pandoc, _) = load("pandoc");
    assert_eq!(pandoc.check(None, true), Ok(()));
    assert_eq!(pandoc.runtime.args, strings(&["--RTS", "--pdf-engine=pdflatex"]), "pandoc ends GHC runtime options, then pins pdflatex");
    assert_eq!(pandoc.runtime.args.first().map(String::as_str), Some("--RTS"), "pandoc: --RTS is the first word, ahead of anything a caller passes");
    assert_eq!(pandoc.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard]);
    let mut every_level = vec!["-d".to_string(), "--defaults".to_string(), "--pdf-engine".to_string()];
    every_level.extend(("pdf-engine-".len()..="pdf-engine-opt".len()).map(|n| format!("--{}", &"pdf-engine-opt"[..n])));
    every_level.push("-D".to_string());
    every_level.extend((1..="template".len()).map(|n| format!("--print-default-{}", &"template"[..n])));
    for flag in &every_level {
        let entry = pandoc.runtime.blocked_flags.iter().find(|entry| &entry.flag == flag && entry.subcommand.is_none());
        assert_eq!(entry.map(|entry| entry.tier), Some(None), "pandoc: {flag} holds at every level");
    }
    let refused: &[&[&str]] = &[
        // An engine by name or path, in every spelling GetOpt takes.
        &["in.md", "-o", "x.pdf", "--pdf-engine=groff", "-V", "header-includes=.PDFPIC n.pdf"],
        &["in.md", "-t", "pdf", "--pdf-engine", "lualatex"],
        &["in.md", "-o", "x.pdf", "--pdf-engine=latexmk"],
        &["in.md", "-o", "x.pdf", "--pdf-engine=./bin/pdflatex"],
        &["in.md", "-t", "typst", "-o", "x.pdf", "--pdf-engine=typst"],
        &["in.md", "-t", "html", "-o", "x.pdf", "--pdf-engine=weasyprint"],
        &["in.md", "--PDF-ENGINE=xelatex", "-o", "x.pdf"],
        &["in.md", "-o", "x.pdf", "--pdf-engine=pdflatex"],
        // Options into pdflatex: `-shell-escape`, `--enable-write18`, `-output-directory`.
        &["in.md", "-o", "x.pdf", "--pdf-engine-opt=-shell-escape"],
        &["in.md", "-o", "x.pdf", "--pdf-engine-opt", "--enable-write18"],
        &["in.md", "-o", "x.pdf", "--pdf-engine-op=-output-directory=/tmp"],
        &["in.md", "-o", "x.pdf", "--pdf-engine-o", "-shell-escape"],
        &["in.md", "-o", "x.pdf", "--pdf-engine-=-shell-escape"],
        // A defaults file: engine, engine options, filters, Lua writers.
        &["-d", "pdf.yaml", "in.md", "-o", "x.pdf"],
        &["in.md", "-o", "x.pdf", "-dpdf.yaml"],
        &["in.md", "-sd", "pdf.yaml"],
        &["in.md", "--defaults=pdf.yaml"],
        &["in.md", "--DEFAULTS", "pdf.yaml"],
        &["in.md", "-o", "x.pdf", "--", "--defaults=pdf.yaml"],
    ];
    for call in refused {
        let argv = strings(call);
        match refused_at(&pandoc, CapabilityTier::Standard, &argv) {
            Some(entry) => assert_eq!(entry.tier, None, "pandoc: {argv:?} is refused at Standard by an entry of every level, not {entry:?}"),
            None => panic!("pandoc: {argv:?} runs at Standard"),
        }
        assert!(refused_by(&pandoc, &argv).is_some(), "pandoc: {argv:?} runs at Read-only");
    }
    // Every conversion but PDF runs as before at Standard, and PDF through the pinned
    // pdflatex (LaTeX, Beamer); an implicit engine fails closed in pandoc itself (`rc=4`).
    // `--pdf-engin` and `--d`..`--default` are ambiguous in GetOpt (`rc=6`). `-D` is
    // `--print-default-template`, refused at every level (`read_only_output_fences_hold`);
    // a built-in template is read with `--print-default-data-file`.
    let standard: &[&[&str]] = &[
        &["notes.md", "-o", "notes.docx"],
        &["book.md", "-o", "book.epub"],
        &["in.md", "-t", "ms", "-o", "out.ms"],
        &["in.md", "-t", "context", "-o", "out.tex"],
        &["in.md", "-t", "typst", "-o", "out.typ"],
        &["paper.md", "--citeproc", "--bibliography", "refs.bib", "-o", "paper.pdf"],
        &["slides.md", "-t", "beamer", "-o", "slides.pdf"],
        &["in.md", "-t", "ms", "-o", "out.pdf"],
        &["in.md", "-t", "pdf"],
        &["--version"],
        &["--list-input-formats"],
        &["--print-default-data-file=templates/default.latex"],
        &["in.md", "--default-image-extension=png", "-o", "out.html"],
        &["in.md", "--pdf-engin=groff", "-o", "x.pdf"],
        &["in.md", "--d=x"],
        &["in.md", "--default=x"],
        &["in.md", "-V", "documentclass=article", "-o", "x.pdf"],
    ];
    for call in standard {
        let argv = strings(call);
        assert_eq!(refused_at(&pandoc, CapabilityTier::Standard, &argv), None, "pandoc: {argv:?} runs at Standard");
        assert!(check_blocked_arg_substrings(&pandoc, &argv).is_ok(), "pandoc: {argv:?}");
    }
    // A one-letter `-d` matches inside a cluster at every level now: write `-V documentclass=...`.
    assert!(refused_at(&pandoc, CapabilityTier::Standard, &strings(&["in.md", "-Vdocumentclass=article"])).is_some());
    // The pin is the manifest's own: the shared matcher the runner, hub and node run sees
    // only a caller's words, so the pinned `--pdf-engine=pdflatex` never refuses itself.
    for flag in &every_level {
        let rule = [pill_proto::integrations_exec::BlockedFlagRule { subcommand: None, flag: flag.clone() }];
        assert!(pill_proto::integrations_exec::blocked_flag(&rule, &[], &pandoc.runtime.args, &strings(&["in.md", "-o", "x.docx"])).is_none(), "pandoc: the pin passes {flag}");
        let caller = vec!["in.md".to_string(), format!("{flag}=x")];
        assert!(pill_proto::integrations_exec::blocked_flag(&rule, &[], &pandoc.runtime.args, &caller).is_some(), "pandoc: a caller's {flag} is refused behind the pin");
    }
    // The pin never reaches the blocked subcommands as a subcommand word.
    for words in [&["server"][..], &["lua", "-e", "os.execute('id')"]] {
        assert!(matches!(check_blocked_subcommands(&pandoc, &strings(words)), Err(RunnerError::Blocked { .. })), "pandoc: {words:?} is refused behind the pin");
    }
    // GHC runtime options: a caller's `+RTS ... -RTS` always lands behind the pinned
    // `--RTS` (the argv is the pins, then the caller's words), where the runtime no
    // longer reads it; pandoc refuses the stray word itself. Every pinned word passes
    // the shared matcher, and a caller's blocked flag is still refused behind both.
    let rules: Vec<pill_proto::integrations_exec::BlockedFlagRule> =
        pandoc.runtime.blocked_flags.iter().filter(|entry| entry.tier.is_none()).map(|entry| pill_proto::integrations_exec::BlockedFlagRule { subcommand: entry.subcommand.clone(), flag: entry.flag.clone() }).collect();
    for call in [&["+RTS", "-S/tmp/x", "-RTS", "in.md"][..], &["in.md", "+RTS", "-s/tmp/x"], &["in.md", "--RTS", "+RTS", "-t/tmp/x", "-RTS"]] {
        let caller = strings(call);
        let argv: Vec<String> = pandoc.runtime.args.iter().chain(&caller).cloned().collect();
        let rts_end = argv.iter().position(|word| word == "--RTS");
        let rts_start = argv.iter().position(|word| word == "+RTS");
        assert_eq!(rts_end, Some(0), "pandoc: {argv:?} ends runtime options first");
        assert!(rts_start.is_some_and(|at| at > 0), "pandoc: {argv:?} puts the caller's +RTS behind --RTS");
        assert!(pill_proto::integrations_exec::blocked_flag(&rules, &[], &pandoc.runtime.args, &caller).is_none(), "pandoc: {caller:?} holds no blocked flag");
        assert!(check_blocked_subcommands(&pandoc, &caller).is_ok(), "pandoc: {caller:?}");
    }
    assert!(pill_proto::integrations_exec::blocked_flag(&rules, &[], &pandoc.runtime.args, &strings(&["in.md", "-o", "x.docx"])).is_none(), "pandoc: both pinned words pass");
    for call in [&["in.md", "+RTS", "-S/tmp/x", "-RTS", "--defaults=x.yaml"][..], &["--lua-filter=f.lua", "+RTS", "-s/tmp/x"], &["+RTS", "-RTS", "in.md", "--pdf-engine=lualatex"]] {
        let caller = strings(call);
        assert!(pill_proto::integrations_exec::blocked_flag(&rules, &[], &pandoc.runtime.args, &caller).is_some(), "pandoc: {caller:?} is refused behind the pins");
    }
}

/// Quarto offers no Read-only level: on the 1.11.9 linux-amd64 release
/// (sha256-verified) `render --no-execute` still ran a `_quarto.yml`
/// `project.pre-render` shell command and the bundled pandoc, `inspect`
/// wrote its positional output, `check` wrote `--output`, and a global
/// `--log <file>` wrote on every subcommand. Standard runs nine listed
/// subcommands, less the tool-lifecycle forms under `tools` and `remove`
/// (blocked at every level); `publish` (accounts kept on the hosting
/// machine) is Admin alone, and a call from another machine or a sandbox is
/// held to Standard.
#[test]
fn quarto_drops_read_only_and_holds_publish_to_local_admin() {
    let (quarto, _) = load("quarto");
    assert_eq!(quarto.check(None, true), Ok(()));
    assert_eq!(quarto.runtime.capability_tiers, vec![CapabilityTier::Standard, CapabilityTier::Admin]);
    assert_eq!(quarto.runtime.proxy_max_tier, Some(CapabilityTier::Standard));
    assert_eq!(quarto.runtime.proxy_tier(CapabilityTier::Admin, true), CapabilityTier::Standard, "quarto: a proxied Admin grant runs at Standard");
    assert_eq!(quarto.runtime.proxy_tier(CapabilityTier::Admin, false), CapabilityTier::Admin, "quarto: Admin on the hosting machine keeps Admin");
    assert_eq!(quarto.runtime.proxy_tier(CapabilityTier::Standard, true), CapabilityTier::Standard);
    let runs = |tier: CapabilityTier, argv: &[String]| quarto.runtime.tier_allows(tier, argv) && check_blocked_subcommands(&quarto, argv).is_ok() && check_blocked_flags_for_tier(&quarto, tier, argv).is_ok();
    for call in [&["publish"][..], &["publish", "quarto-pub"], &["publish", "--token", "x", "doc.qmd"], &["publish", "gh-pages", "--no-prompt"]] {
        let argv = strings(call);
        assert!(!quarto.runtime.tier_allows(CapabilityTier::Standard, &argv), "quarto: {argv:?} is refused at Standard");
        assert!(!quarto.runtime.tier_allows(quarto.runtime.proxy_tier(CapabilityTier::Admin, true), &argv), "quarto: {argv:?} from elsewhere is refused under an Admin grant");
        assert!(runs(CapabilityTier::Admin, &argv), "quarto: {argv:?} runs at Admin on the hosting machine");
    }
    let everyday: &[&[&str]] = &[
        &["render", "doc.qmd"],
        &["render", "report.qmd", "--to", "html"],
        &["convert", "analysis.ipynb"],
        &["create", "project", "default", "site", "--no-open"],
        &["remove", "ext"],
        &["inspect", "doc.qmd"],
        &["check", "install"],
        &["list", "extensions"],
        &["tools"],
        &["tools", "--help"],
        &["remove", "some-ext"],
        &["remove", "--no-prompt", "quarto-ext/fontawesome"],
        &["help"],
    ];
    for call in everyday {
        let argv = strings(call);
        assert!(runs(CapabilityTier::Standard, &argv), "quarto: {argv:?} runs at Standard");
        assert!(runs(CapabilityTier::Admin, &argv), "quarto: {argv:?} runs at Admin");
    }
    // Leading with a flag (a global `--log x`) is refused at Standard: the allowlist reads the first word.
    assert!(!quarto.runtime.tier_allows(CapabilityTier::Standard, &strings(&["--log", "x.log", "render", "doc.qmd"])));
    let open = strings(&["create", "project", "default", "site", "--open"]);
    for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
        assert!(matches!(check_blocked_flags_for_tier(&quarto, tier, &open), Err(RunnerError::BlockedFlag { .. })), "quarto: {open:?} is refused at {tier:?}");
        for sub in ["pandoc", "typst", "run", "preview", "serve", "install", "uninstall", "update", "add", "use", "call"] {
            let argv = strings(&[sub, "x"]);
            assert!(matches!(check_blocked_subcommands(&quarto, &argv), Err(RunnerError::Blocked { .. })), "quarto: {argv:?} is refused");
            assert!(!runs(tier, &argv), "quarto: {argv:?} never runs at {tier:?}");
        }
        // Tool lifecycle under words Standard allows: `tools install|update|uninstall` and
        // `remove tool|tinytex|...` download or delete global tools. Blocked subcommands
        // match in any ASCII case and behind flags, as the shared matcher reads them.
        let lifecycle: &[&[&str]] = &[
            &["tools", "install", "tinytex", "--no-prompt"],
            &["tools", "update", "chromium"],
            &["tools", "uninstall", "verapdf"],
            &["remove", "tool", "tinytex"],
            &["remove", "tinytex", "--no-prompt"],
            &["remove", "chromium"],
            &["remove", "chrome-headless-shell"],
            &["remove", "verapdf"],
            &["remove", "TinyTeX"],
            &["TOOLS", "Install", "tinytex"],
            &["remove", "--no-prompt", "tinytex"],
            &["tools", "--quiet", "install", "tinytex"],
        ];
        for call in lifecycle {
            let argv = strings(call);
            assert!(matches!(check_blocked_subcommands(&quarto, &argv), Err(RunnerError::Blocked { .. })), "quarto: {argv:?} is refused");
            assert!(!runs(tier, &argv), "quarto: {argv:?} never runs at {tier:?}");
        }
    }
    let lifecycle: Vec<Vec<String>> = [&["tools", "install"][..], &["tools", "update"], &["tools", "uninstall"], &["remove", "tool"], &["remove", "tinytex"], &["remove", "chromium"], &["remove", "chrome-headless-shell"], &["remove", "verapdf"]].iter().map(|words| strings(words)).collect();
    for words in &lifecycle {
        assert!(quarto.runtime.blocked_subcommands.contains(words), "quarto: blocked_subcommands holds {words:?}");
    }
}
