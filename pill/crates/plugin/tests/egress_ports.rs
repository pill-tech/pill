//! `runtime.egress_ports` (`itm_01MAPVQ1ET4HP627CGQB02WC3P`, Step 0 spec
//! `waves/active` #71921): the ports a call from elsewhere may tunnel to
//! besides 443, each held to TLS (Email's IMAP on 993, its SMTP on 587).
//!
//! Checked here: the validator's rules for the field (a `cli` alone, at
//! most eight, each once, a port no run may name refused, a `port_field`
//! some `host` field's), what a profile's own values make of it, and the
//! built-ins that declare ports, as shipped.

use std::collections::BTreeMap;
use std::path::Path;

use pill_plugin::integration::{IntegrationManifest, RuntimeMode};
use pill_proto::integrations_exec::{egress_ports_check, EgressPort, EgressPortSecurity};
use serde_json::{json, Value};
use EgressPortSecurity::{SmtpStarttls, Tls};

fn mail(ports: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.mail",
        "name": "Mail",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Reads mail",
        "category": "everyday_personal",
        "tier": "custom",
        "license": "MIT",
        "runtime": {
            "mode": "cli",
            "command": "mail-cli",
            "egress_ports": ports,
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": {
            "flow": "api_key_guided",
            "fields": [
                { "name": "server", "label": "Server", "type": "host", "port": { "name": "server_port", "default": 993 } },
                { "name": "region", "label": "Region" }
            ],
            "secrets": [{ "name": "password", "env": "MAIL_PASSWORD", "label": "Password" }]
        },
        "agent_hints": { "summary_line": "Reads mail.", "capability_tags": ["mail"], "quick_examples": [], "safety_notes": [] },
        "permissions": { "network": ["imap.example.com"] }
    })
}

fn problems(raw: Value) -> Vec<String> {
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    manifest.check(None, false).err().unwrap_or_default().into_iter().filter(|p| p.contains("egress_ports")).collect()
}

fn port(port: u16, security: EgressPortSecurity) -> EgressPort {
    EgressPort { port, security }
}

#[test]
fn a_cli_declares_ports_held_to_tls_and_left_out_is_none() {
    for ports in [
        json!([]),
        json!([{ "port": 993, "security": "tls" }, { "port": 587, "security": "smtp_starttls" }]),
        json!([{ "port": 465, "security": "tls" }, { "port": 995, "security": "tls" }, { "port": 1024, "security": "tls" }, { "port": 65535, "security": "smtp_starttls" }]),
        json!([{ "port": 993, "security": "tls" }, { "port_field": "server_port", "security": "tls" }]),
    ] {
        assert_eq!(problems(mail(ports.clone())), Vec::<String>::new(), "{ports}");
    }
    let mut raw = mail(json!([]));
    raw["runtime"].as_object_mut().unwrap().remove("egress_ports");
    let left_out = IntegrationManifest::from_value(raw).unwrap();
    assert!(left_out.runtime.egress_ports.is_empty() && left_out.egress_ports(None, &BTreeMap::new()).is_empty());
    assert!(!serde_json::to_string(&left_out.runtime).unwrap().contains("egress_ports"), "never written when none");
    // How a port is held is always said, and nothing else is read.
    for bad in [json!([{ "port": 993 }]), json!([{ "port": 993, "security": "none" }]), json!([{ "port": 993, "security": "tls", "host": "x" }]), json!([{ "port": 70000, "security": "tls" }]), json!([993]), json!(993)] {
        assert!(IntegrationManifest::from_value(mail(bad.clone())).is_err(), "{bad}");
    }
}

#[test]
fn a_port_no_call_may_name_or_one_named_oddly_is_refused() {
    for bad in [0, 22, 25, 80, 143, 443, 1023] {
        for security in ["tls", "smtp_starttls"] {
            let found = problems(mail(json!([{ "port": bad, "security": security }])));
            assert!(found.iter().any(|p| p.starts_with("runtime.egress_ports[0]: port ")), "{bad}: {found:?}");
        }
    }
    for (ports, why) in [
        (json!([{ "security": "tls" }]), "either port or port_field"),
        (json!([{ "port": 993, "port_field": "server_port", "security": "tls" }]), "either port or port_field"),
        (json!([{ "port_field": "server", "security": "tls" }]), "is not a host field's port"),
        (json!([{ "port_field": "region", "security": "tls" }]), "is not a host field's port"),
        (json!([{ "port": 993, "security": "tls" }, { "port": 993, "security": "tls" }]), "named twice"),
        (json!([{ "port": 993, "security": "tls" }, { "port": 993, "security": "smtp_starttls" }]), "named twice"),
        (json!([{ "port": 993, "security": "smtp_starttls" }, { "port_field": "server_port", "security": "tls" }]), "one way"),
        (json!((0..9).map(|n| json!({ "port": 2000 + n, "security": "tls" })).collect::<Vec<_>>()), "at most 8"),
    ] {
        let found = problems(mail(ports.clone()));
        assert!(found.iter().any(|p| p.contains(why)), "{ports}: {found:?}");
    }
    // A default a profile would be refused for is the manifest's fault.
    let mut raw = mail(json!([{ "port_field": "server_port", "security": "tls" }]));
    raw["auth"]["fields"][0]["port"]["default"] = json!(143);
    assert!(problems(raw).iter().any(|p| p.contains("starts with: port 143")));
    let mut stdio = mail(json!([{ "port": 993, "security": "tls" }]));
    stdio["runtime"]["mode"] = json!("stdio_mcp");
    assert!(problems(stdio).iter().any(|p| p.contains("runtime.egress_ports is for runtime.mode cli alone")));
}

/// A profile's own port is what a call from elsewhere names, given or by
/// default; 443 over TLS is reached already, and one no call may name is
/// left for the check where one is sent, never quietly dropped.
#[test]
fn a_profiles_own_port_is_named_as_it_gives_it() {
    let manifest = IntegrationManifest::from_value(mail(json!([{ "port": 587, "security": "smtp_starttls" }, { "port_field": "server_port", "security": "tls" }]))).unwrap();
    let named = |given: Option<&str>| manifest.egress_ports(None, &given.map(|port| BTreeMap::from([("server_port".to_owned(), port.to_owned())])).unwrap_or_default());
    assert_eq!(named(None), [port(587, SmtpStarttls), port(993, Tls)]);
    assert_eq!(named(Some("8993")), [port(587, SmtpStarttls), port(8993, Tls)]);
    assert_eq!(named(Some("443")), [port(587, SmtpStarttls)]);
    assert!(egress_ports_check(&named(Some("143"))).unwrap_err().contains("port 143"));
    assert!(egress_ports_check(&named(Some("587"))).unwrap_err().contains("one way"));
    // SMTP that turns to TLS never stands in for 443's own rule.
    let smtp = IntegrationManifest::from_value(mail(json!([{ "port_field": "server_port", "security": "smtp_starttls" }]))).unwrap();
    assert!(egress_ports_check(&smtp.egress_ports(None, &BTreeMap::from([("server_port".to_owned(), "443".to_owned())]))).is_err());
}

/// As shipped: Email alone declares ports, its known providers' and those a
/// member's own server gives; every way's are ones a call may name.
#[test]
fn the_built_ins_that_declare_ports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let mut declaring = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("pill-plugin.json")) else { continue };
        let Ok(manifest) = IntegrationManifest::from_value(serde_json::from_str(&text).unwrap()) else { continue };
        if !manifest.runtime.egress_ports.is_empty() {
            assert_eq!(manifest.runtime.mode, RuntimeMode::Cli);
            declaring.push((entry.file_name().to_string_lossy().into_owned(), manifest));
        }
    }
    let [(name, email)] = declaring.as_slice() else { panic!("a new one is looked at here: {:?}", declaring.iter().map(|(name, _)| name).collect::<Vec<_>>()) };
    assert_eq!(name, "emails");
    let known = [port(993, Tls), port(587, SmtpStarttls)];
    for way in &email.auth.providers {
        assert_eq!(email.egress_ports(Some(&way.id), &BTreeMap::new()), known, "{}", way.id);
    }
    let own = BTreeMap::from([("imap_port", "1993"), ("smtp_port", "2525")].map(|(name, port)| (name.to_owned(), port.to_owned())));
    assert_eq!(email.egress_ports(Some("custom"), &own), [port(993, Tls), port(587, SmtpStarttls), port(1993, Tls), port(2525, SmtpStarttls)]);
    // The config each way renders reaches only the ports named for it.
    let fields = BTreeMap::from([("email", "me@example.com"), ("imap_host", "mail.example.com"), ("smtp_host", "mail.example.com"), ("imap_port", "1993"), ("smtp_port", "2525")].map(|(name, value)| (name.to_owned(), value.to_owned())));
    let seeds = email.render_seed_files(Some("custom"), &fields, "work").unwrap();
    let config = seeds[0].render_with("/srv/pill/profiles/dev.pill.emails/work", Some("/opt/pill/bin/pill-printenv")).unwrap();
    assert!(config.contains("imap.server = \"imaps://mail.example.com:1993\"") && config.contains("smtp.server = \"smtp://mail.example.com:2525\"\nsmtp.starttls = true"), "{config}");
}
