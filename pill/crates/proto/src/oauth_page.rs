//! The page a browser is left on once a sign-in's return came back to Pill:
//! one look and one wording, whichever part of Pill answered (the hub's own
//! callback, a node's loopback catcher). The desktop app's catcher
//! (`desktop/src/oauth_capture.rs`), its own workspace, has the same page;
//! a test here holds the two to one text. So has the static page
//! `https://app.pill.link/oauth/callback` (`client/app/public/oauth/callback.html`).
//!
//! It loads nothing and says nothing it was sent. Who serves it sends its
//! own headers beside it: a policy that pins [`PAGE_STYLE`] (and its script,
//! where it has one) and nothing else, never cached, no referrer.

use crate::wire::oauth_percent_decode;

/// The page's look: Pill's ground, text and second text (`unified.css`), Light
/// then Dark, in the system's typeface, as nothing may be loaded.
pub const PAGE_STYLE: &str = ":root{color-scheme:light dark;--ground:#f4f4f1;--text:#121311;--text-2:#5a5c54}\
    @media(prefers-color-scheme:dark){:root{--ground:#121311;--text:#f4f4f1;--text-2:#9fa197}}\
    body{margin:0;min-height:100vh;min-height:100svh;display:grid;place-items:center;background:var(--ground);color:var(--text);\
    font:400 15px/24px ui-sans-serif,system-ui,sans-serif;-webkit-text-size-adjust:100%}\
    main{padding:24px 24px 12vh;text-align:center;text-wrap:balance}\
    svg{display:block;width:88px;height:auto;margin:0 auto 32px}\
    h1{margin:0;font-size:22px;line-height:28px;font-weight:600;letter-spacing:-.01em}\
    p{margin:6px 0 0;color:var(--text-2)}";

/// [`PAGE_STYLE`]'s SHA-256, in base64, as a policy pins it.
pub const PAGE_STYLE_SHA256: &str = "+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc=";

/// The brand's wordmark, as drawn in `client/app/src/usage/pill-dev-wordmark-on-*.svg`
/// (the two differ in the text's colour alone, taken from the page here).
pub const WORDMARK: &str = r##"<svg viewBox="0 4 679.71 252" role="img" aria-label="pill.dev"><circle cx="56" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="14" y1="102" x2="14" y2="200" stroke="currentColor" stroke-width="28"/><circle cx="14" cy="102" r="14" fill="currentColor"/><line x1="14" y1="200" x2="14" y2="242" stroke="#FF4019" stroke-width="28"/><circle cx="14" cy="242" r="14" fill="#FF4019"/><line x1="140.01" y1="102" x2="140.01" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="140.01" cy="56.64" r="14" fill="currentColor"/><line x1="185.97" y1="18" x2="185.97" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="231.93" y1="18" x2="231.93" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="279.33" cy="186" r="14" fill="currentColor"/><circle cx="371.78" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="413.78" y1="18" x2="413.78" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><path d="M541.58 144 A42 42 0 1 0 524.27 177.98" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="457.58" y1="144" x2="541.58" y2="144" stroke="currentColor" stroke-width="28" stroke-linecap="butt"/><polyline points="583.95,102 624.83,186 665.71,102" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;

/// How a sign-in's return reads. The code is only received here: the hub has
/// yet to trade it, so none of these says "signed in".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Returned {
    /// A code, and no error.
    Received,
    /// `error=access_denied`: the person said no.
    Cancelled,
    /// Any other `error`, or no code at all.
    Failed,
}

impl Returned {
    /// What a return's query says.
    pub fn of(query: &str) -> Returned {
        let (mut code, mut error, mut denied) = (false, false, false);
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match oauth_percent_decode(key).as_str() {
                "code" => code |= !value.is_empty(),
                "error" => {
                    error |= !value.is_empty();
                    denied |= oauth_percent_decode(value) == "access_denied";
                }
                _ => {}
            }
        }
        match (denied, error, code) {
            (true, ..) => Returned::Cancelled,
            (false, false, true) => Returned::Received,
            _ => Returned::Failed,
        }
    }

    /// The page's title and heading, and the line under it.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Returned::Received => ("Sign-in received", "You can close this tab and return to Pill."),
            Returned::Cancelled => ("Sign-in cancelled", "You can close this tab and return to Pill."),
            Returned::Failed => ("Sign-in failed", "You can close this tab and try again in Pill."),
        }
    }

    /// The page. `script` is what its server runs there, pinned by its hash
    /// in the policy sent with it: the hub's callback alone has one.
    pub fn page(self, script: Option<&str>) -> String {
        let (title, line) = self.words();
        let script = script.map(|script| format!("<script>{script}</script>")).unwrap_or_default();
        format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title>\
             <style>{PAGE_STYLE}</style></head><body><main>{WORDMARK}<h1>{title}</h1><p>{line}</p></main>{script}</body></html>"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_return_reads_as_the_desktop_apps_does() {
        for (query, wanted) in [
            ("code=c&state=s", Returned::Received),
            ("code=1&error=", Returned::Received),
            ("c%6Fde=1", Returned::Received),
            ("error=access_denied&state=s", Returned::Cancelled),
            ("code=1&error=access%5Fdenied", Returned::Cancelled),
            ("error=x&code=1", Returned::Failed),
            ("code=1&err%6Fr=x", Returned::Failed),
            ("error=x&code=", Returned::Failed),
            ("code=", Returned::Failed),
            ("state=s", Returned::Failed),
            ("", Returned::Failed),
        ] {
            assert_eq!(Returned::of(query), wanted, "{query}");
        }
    }

    #[test]
    fn the_page_has_the_wordmark_and_its_words_and_loads_nothing() {
        for (returned, title, line) in [
            (Returned::Received, "Sign-in received", "You can close this tab and return to Pill."),
            (Returned::Cancelled, "Sign-in cancelled", "You can close this tab and return to Pill."),
            (Returned::Failed, "Sign-in failed", "You can close this tab and try again in Pill."),
        ] {
            let page = returned.page(None);
            assert!(page.contains(&format!("<title>{title}</title>")) && page.contains(&format!("{WORDMARK}<h1>{title}</h1><p>{line}</p>")), "{page}");
            assert!(page.contains(&format!("<style>{PAGE_STYLE}</style>")) && PAGE_STYLE.contains("svg{display:block;width:88px;"));
            for loads in ["http", "src=", "href", "url(", "<script", "@import", "style="] {
                assert!(!page.contains(loads), "{loads}");
            }
            assert!(returned.page(Some("run()")).contains("</main><script>run()</script></body>"));
        }
    }

    /// The static page a browser comes back to at `app.pill.link` is this
    /// one, byte for byte, with a script of its own: as served it says the
    /// sign-in failed, which is so where that script never runs.
    #[test]
    fn the_static_callback_page_is_this_one() {
        let page = include_str!("../../../client/app/public/oauth/callback.html");
        let (_, script) = page.split_once("<script>").unwrap();
        let (script, _) = script.split_once("</script>").unwrap();
        assert_eq!(page.trim_end_matches('\n'), Returned::Failed.page(Some(script)));
        for returned in [Returned::Received, Returned::Cancelled, Returned::Failed] {
            let (title, line) = returned.words();
            assert!(page.contains(title) && page.contains(line), "{title}");
        }
        assert!(!page.contains("Signed in"));
        for banned in ["console.", "localStorage", "sessionStorage", "fetch(", "XMLHttpRequest", "innerHTML", "\"*\"", "error_description"] {
            assert!(!script.contains(banned), "{banned}");
        }
    }

    /// The desktop app is a workspace of its own and shares no code with this
    /// one: its page (the look the owner approved) and this are one text.
    #[test]
    fn the_desktop_apps_page_is_this_one() {
        let (here, desktop) = (include_str!("oauth_page.rs"), include_str!("../../../desktop/src/oauth_capture.rs"));
        let written = |source: &str, name: &str| {
            let from = source.find(&format!("const {name}: &str = ")).unwrap_or_else(|| panic!("{name}"));
            let text = &source[from..];
            text[..text.find(";\n").unwrap()].to_owned()
        };
        use sha2::Digest as _;
        assert_eq!(PAGE_STYLE_SHA256, crate::sandbox_tunnel::b64_encode(&sha2::Sha256::digest(PAGE_STYLE.as_bytes())), "the style changed: pin it anew, here and there");
        for name in ["PAGE_STYLE", "PAGE_STYLE_SHA256", "WORDMARK"] {
            assert_eq!(written(here, name), written(desktop, name), "{name}");
        }
        for returned in [Returned::Received, Returned::Cancelled, Returned::Failed] {
            let (title, line) = returned.words();
            assert!(desktop.contains(&format!("(\"{title}\", \"{line}\")")), "{title}");
        }
        assert!(desktop.contains("<style>{PAGE_STYLE}</style></head><body><main>{WORDMARK}<h1>{title}</h1><p>{line}</p></main></body></html>"));
    }
}
