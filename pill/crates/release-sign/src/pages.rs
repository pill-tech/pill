//! The pages. Each is whole without its script but for the buttons, which
//! need a security key and so the script anyway.

use pill_release::root::ReleaseKey;

use crate::App;

pub const JS: &str = include_str!("../static/app.js");
pub const CSS: &str = include_str!("../static/app.css");

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Pill's own icons (client/app/src/design/sprite.svg), drawn by [`icon`].
const ICONS: &str = r#"<svg width="0" height="0" hidden>
<symbol id="i-back" viewBox="0 0 24 24"><path d="M14.5 5.5 8 12l6.5 6.5"/></symbol>
<symbol id="i-check" viewBox="0 0 24 24"><path d="m5.5 12.5 4.25 4.25L18.5 8" stroke-width="2.5"/></symbol>
<symbol id="i-copy" viewBox="0 0 24 24"><path d="M16 8V6a3 3 0 0 0-3-3H6a3 3 0 0 0-3 3v7a3 3 0 0 0 3 3h2"/><rect x="8" y="8" width="13" height="13" rx="3.5"/><rect fill="currentColor" stroke="none" x="10.5" y="12.5" width="8" height="4" rx="2"/></symbol>
<symbol id="i-down" viewBox="0 0 24 24"><path d="m6.5 9.5 5.5 5.5 5.5-5.5"/></symbol>
<symbol id="i-fault" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.75"/><path d="M12 17.25h.01" stroke-width="2.5"/><rect fill="currentColor" stroke="none" x="10" y="6" width="4" height="8" rx="2"/></symbol>
</svg>"#;

fn icon(name: &str) -> String {
    format!(r##"<svg class="i i-{name}" aria-hidden="true"><use href="#i-{name}"/></svg>"##)
}

/// A hash: whole in the page, cut in its middle where it does not fit. The
/// script fills an empty one (`hash`) the same way.
fn hash(id: &str, text: &str) -> String {
    let (head, tail) = text.split_at_checked(text.len().saturating_sub(8)).unwrap_or(("", text));
    let id = if id.is_empty() { String::new() } else { format!(r#" id="{id}""#) };
    format!(r#"<code class="hash"{id}><span>{}</span>{}</code>"#, escape(head), escape(tail))
}

/// Copies the hash it stands beside.
fn copy(what: &str) -> String {
    format!(r#"<button type="button" class="icon" data-copy aria-label="Copy {}">{}{}</button>"#, escape(what), icon("copy"), icon("check"))
}

/// One step of a page: its number, its name and how it went, what it asks
/// for, and what it shows. The first is the one whose turn it is; the script
/// moves it on (`turn`).
fn step(id: &str, number: u8, name: &str, state: &str, actions: &str, body: &str) -> String {
    let (now, waiting) = if number == 1 { (r#" aria-current="step""#, "") } else { ("", " hidden") };
    let actions = if actions.is_empty() { String::new() } else { format!("<div class=\"actions\"{waiting}>{actions}</div>\n") };
    format!(
        r#"<li class="panel step" id="{id}"{now}>
<span class="mark" aria-hidden="true"><b>{number}</b>{}</span>
<div class="head"><h2>{name}</h2>{state}</div>
{actions}{body}</li>"#,
        icon("check")
    )
}

fn fault() -> String {
    format!(r#"<p class="fault" id="fault" role="alert" hidden>{}<span></span></p>"#, icon("fault"))
}

fn page(title: &str, kind: &str, data: &str, body: &str) -> String {
    let top = if kind == "home" { "<b>Pill releases</b>".to_owned() } else { format!(r#"<a href="/">{}Pill releases</a>"#, icon("back")) };
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="color-scheme" content="dark light">
<meta name="theme-color" content="#121311" media="(prefers-color-scheme: dark)">
<meta name="theme-color" content="#f4f4f1" media="(prefers-color-scheme: light)">
<title>{title}</title>
<link rel="stylesheet" href="/static/app.css">
<script src="/static/app.js" defer></script>
</head>
<body>
{ICONS}
<header>{top}</header>
<main data-page="{kind}"{data}>
{body}
</main>
</body>
</html>
"##
    )
}

pub fn home(app: &App) -> String {
    let root = &app.config.root;
    let mut keys = String::new();
    for key in &root.keys {
        let Ok(read) = ReleaseKey::parse(&key.key) else { continue };
        let print = read.fingerprint();
        let kind = match &read {
            ReleaseKey::WebAuthn(web) if web.rp_id == app.config.rp_id => "Signs here",
            ReleaseKey::WebAuthn(_) => "Another site",
            ReleaseKey::OpenSsh(_) => "Command line",
        };
        let kind = if root.revoked.contains(&print) { "Revoked" } else { kind };
        keys.push_str(&format!(r#"<li><div><b>{}</b>{}</div><span class="chip">{kind}</span>{}</li>"#, escape(&key.id), hash("", &print), copy(&format!("the fingerprint of {}", key.id))));
    }
    let body = format!(
        r#"<h1>Sign a release</h1>
<form class="panel ask" action="/r" method="get">
<label for="version">Version</label>
<div class="field"><input id="version" name="version" placeholder="1.2.3" title="1.2.3" pattern="\s*v?[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.\-]+)?\s*" autocomplete="off" autocapitalize="off" spellcheck="false" enterkeyhint="go" required><button class="pri">Open</button></div>
</form>
<div class="section"><h2>Release keys</h2><a class="button" href="/enroll">Add a YubiKey</a></div>
<ul class="panel keys">{keys}</ul>"#
    );
    page("Pill releases", "home", "", &body)
}

pub fn enroll(_app: &App) -> String {
    let steps = [
        step(
            "new",
            1,
            "Register",
            r#"<span class="chip" hidden></span>"#,
            "",
            r#"<div class="body ask"><label for="id">Name</label>
<div class="field"><input id="id" value="yubikey-web-primary" autocomplete="off" autocapitalize="off" spellcheck="false" maxlength="64"><button class="pri" id="register" disabled>Register</button></div></div>"#,
        ),
        step("try", 2, "Test", "", r#"<button class="pri" id="test" disabled>Test YubiKey</button>"#, ""),
        step(
            "add",
            3,
            "Add to root.json",
            r#"<span class="chip" hidden>Not trusted yet</span>"#,
            r#"<button class="pri" id="copy">Copy entry</button>"#,
            &format!(
                r#"<div class="body" id="done" hidden>
<dl><div><dt>Fingerprint</dt><dd>{}{}</dd></div></dl>
<pre id="entry" tabindex="0"></pre>
<p>Raise <code>root_version</code> and sign with a current key.</p>
</div>"#,
                hash("fingerprint", ""),
                copy("the fingerprint")
            ),
        ),
    ]
    .concat();
    page("Add a YubiKey", "enroll", "", &format!("<h1>Add a YubiKey</h1>\n<ol class=\"steps\" role=\"list\">\n{steps}\n</ol>\n{}", fault()))
}

pub fn release(app: &App, version: &str) -> String {
    let version = escape(version);
    let signed = r#"<span class="chip" hidden></span>"#;
    let facts = format!(
        r#"<div class="body" id="facts" hidden>
<dl>
<div><dt>Repository</dt><dd>{}</dd></div>
<div><dt>Commit</dt><dd>{}{}</dd></div>
<div><dt>Channel</dt><dd>Stable</dd></div>
<div><dt>Sequence</dt><dd id="seq"></dd></div>
<div><dt>Protocol</dt><dd id="protocol"></dd></div>
<div><dt>Oldest app</dt><dd id="oldest-app"></dd></div>
<div><dt>Expires</dt><dd id="expires"></dd></div>
<div><dt>Attestations</dt><dd>SLSA, every file</dd></div>
</dl>
<details id="files"><summary><span>Assets</span><b></b>{down}</summary><ul></ul></details>
<details id="notes"><summary><span>What's New</span><b></b>{down}</summary><div class="notes"></div></details>
</div>"#,
        escape(&app.config.repo),
        hash("commit", ""),
        copy("the commit"),
        down = icon("down"),
    );
    let steps = [
        step("check", 1, "Check", r#"<p id="step" role="status" hidden></p>"#, r#"<button class="pri" id="prepare">Check release</button>"#, &facts),
        step("manifest", 2, "Manifest", signed, r#"<button class="pri" id="sign-manifest" disabled>Sign with YubiKey</button>"#, ""),
        step("whats-new", 3, "What's New", signed, r#"<button class="pri" id="sign-whats-new" disabled>Sign with YubiKey</button>"#, ""),
        step(
            "publish",
            4,
            "Publish",
            "",
            &format!(r#"<button id="dry" disabled>Dry run</button><button class="pri" id="go" disabled>Publish v{version}</button>"#),
            r#"<pre class="body" id="plan" tabindex="0" hidden></pre>"#,
        ),
    ]
    .concat();
    let body = format!(
        r#"<div class="title"><h1>v{version}</h1><span class="chip" id="stage" role="status">Not checked</span></div>
<ol class="steps" role="list">
{steps}
</ol>
{}"#,
        fault()
    );
    page(&format!("Pill v{version}"), "release", &format!(r#" data-version="{version}""#), &body)
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_in_a_page_is_text() {
        assert_eq!(super::escape(r#"<a href="x">&'"#), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;");
    }

    #[test]
    fn a_hash_is_whole_in_the_page() {
        assert_eq!(super::hash("", "SHA256:abcdefgh12345678"), r#"<code class="hash"><span>SHA256:abcdefgh</span>12345678</code>"#);
        assert_eq!(super::hash("a", "<b>"), r#"<code class="hash" id="a"><span></span>&lt;b&gt;</code>"#);
    }

    #[test]
    fn the_pages_hold_no_script_or_style_of_their_own() {
        let source = include_str!("pages.rs");
        for inline in [concat!("<scr", "ipt>"), concat!("<sty", "le>"), concat!(" sty", "le="), concat!(" oncl", "ick=")] {
            assert!(!source.contains(inline), "{inline}");
        }
        for never in [".innerHTML", "eval(", "insertAdjacentHTML", "document.write"] {
            assert!(!super::JS.contains(never), "{never}");
        }
    }
}
