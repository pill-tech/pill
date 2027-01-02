//! A Sidebar Page's bundle smoke checked before it is published (S2b): run
//! at 390px and 1280px in a headless Chromium inside a cloud sandbox, never
//! on the hub's own machine.
//!
//! - **Only in an isolated sandbox.** [`SandboxSmoke`] makes one sandbox per
//!   check on the workspace's heavy-job providers that can isolate one from
//!   their account, in their order (Home Sandbox first, boat.dev next), and
//!   destroys it however the check ends: answered, failed, timed out, or
//!   its future dropped ([`Lease`]). Its `create` is never cut short (only
//!   the wait for it is, [`CREATE_WAIT`]: past it the next provider is
//!   tried, and a sandbox made later is destroyed at once), and a sandbox
//!   made is noted until it is destroyed ([`Ledger`]): one whose destroy
//!   failed is tried again every few minutes, and every one left at the
//!   hub's next start.
//! - **Two runs: infra falls back, the page fails closed.** A preflight with
//!   none of the page (does `node` run, does Chromium start) is the only
//!   part that may fail as infra, and a provider whose preflight fails
//!   gives way to the next. Past the last, no isolated provider, a sandbox
//!   that cannot be made or reached, no `node` or no Chromium are `Err`, and
//!   [`crate::sidebar_page_actions::smoke_check`] lets the publish through
//!   on the static check and says why. Once the page is sent, every way out
//!   is a verdict: what it threw, an unhandled rejection, no `pill.ready()`
//!   within 5 s, a second document, a crash, a hang, a report missing or
//!   not the driver's own, the provider failing or the run not finishing in
//!   time all refuse it. What the page does can never turn into a fallback.
//! - **The page as S3 frames it.** The frame's document is built as S3's
//!   `assemble` builds it: our doctype, `<html>` and `<head>` first, with
//!   both of S3's policies, no DNS prefetch and the nonce'd bootstrap, then
//!   the page (its BOM and leading doctype dropped, its inline scripts
//!   stamped with the 128-bit nonce, `<script src>` left unstamped). It runs
//!   in an `<iframe sandbox="allow-scripts allow-forms" srcdoc>` (an opaque
//!   origin), speaking to the harness over a `MessageChannel` handed over
//!   with a one-time 128-bit token, with a `window.pill` shaped as S3's:
//!   the kit's checks and answers, calls that answer empty; `<html>` marked
//!   as S3 marks it (`data-kit`, `data-mode`, and `data-frame` and
//!   `data-pointer` for the width); and S5a's in-memory `localStorage` and
//!   `sessionStorage` (`frame.ts`), so a page that keeps state passes as it
//!   runs in the app.
//! - **Nothing goes out.** Chromium is driven over `--remote-debugging-pipe`
//!   (no TCP port at all) and, where the sandbox allows it, started in a
//!   network namespace of its own (`unshare -rn`: no interface but a
//!   loopback that is down). Besides, every name resolves to nothing, every
//!   request is sent to a proxy that is not there (loopback included), its
//!   profile closes WebRTC to UDP (`webrtc.ip_handling_policy`, which
//!   Chromium still reads; the switch that once forced it is gone), and CDP
//!   blocks `http`, `https`, `ws`, `wss` and `file` URLs. Only full Chrome
//!   reads that policy, so a sandbox with no namespace whose browser is
//!   `chrome-headless-shell` fails its preflight ([`udp_shut`]) and the next
//!   provider is tried.
//! - **A report the page cannot write.** Errors are read from V8 itself
//!   (`Runtime.exceptionThrown`, in every frame) as well as the frame's own
//!   `error` and `unhandledrejection`; the driver's report is fenced by a
//!   128-bit sentinel the page is never given. A provider's own error is
//!   told apart from what ran in the sandbox: the driver prints nothing but
//!   its fenced report.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use pill_proto::{Reaching, SandboxProvider, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};

use crate::keys::Keys;
use crate::record::Record;
use crate::sandboxes::{Ledger, Leased, Sandboxes, ThreadSandbox};
use crate::sidebar_page_actions::{BoxFut, SmokeCheck, SmokeView};
use crate::sidebar_page_lint::{attributes, comment_end, end_tag, tag_end, tag_name_end};

/// How long a bundle has at each width to call `pill.ready()`.
pub const PER_WIDTH: Duration = Duration::from_secs(5);
/// How long after `pill.ready()` a throw, a navigation or a hang still counts.
pub const SETTLE: Duration = Duration::from_millis(500);
/// The driver's hard limit, from the moment it starts (reading its stdin
/// included): past it, it reports what it saw and ends. It leaves a run with
/// the page both widths after its browser's slowest start ([`RELAUNCH_MS`]).
pub const DRIVER_WITHIN: Duration = Duration::from_secs(24);
/// How long each run in the sandbox may take: well past the driver's own
/// limit, so the provider's transport never races it.
pub const EXEC_WITHIN: Duration = Duration::from_secs(50);
/// How long a check waits for a provider to make its sandbox before it
/// tries the next one. Only the wait is bounded: the `create` itself is
/// never cut short, and a sandbox it makes later is destroyed at once.
pub const CREATE_WAIT: Duration = Duration::from_secs(75);
const _: () = assert!(
    CREATE_WAIT.as_secs() >= 60 && CREATE_WAIT.as_secs() <= 90 && CREATE_WAIT.as_secs() < crate::sandboxes::THREAD_CREATE_WITHIN.as_secs(),
    "a provider is given up on well before its plugin's own create time"
);
const _: () = assert!(DRIVER_WITHIN.as_secs() * 2 < EXEC_WITHIN.as_secs(), "the driver ends well before its run is given up on");
/// How long a check has before the page is sent, reading which providers to
/// try included, across every provider: the first has its whole wait and
/// preflight whenever that read takes no longer than the slack past
/// `ONE_PROVIDER_MOST` (70 s; a read of the record takes milliseconds),
/// the next what is left, and past it the check falls back (never `N`
/// providers' worth). A create still under way is never cut short (its
/// sandbox is destroyed once made), nor is the run with the page, which has
/// its own.
pub const FAILOVER_WITHIN: Duration = Duration::from_secs(200);
/// The longest one provider can take before the page is sent: its wait for
/// a sandbox and its preflight with the grace after it.
const ONE_PROVIDER_MOST: Duration = Duration::from_secs(CREATE_WAIT.as_secs() + EXEC_WITHIN.as_secs() + ANSWER_GRACE.as_secs());
const _: () = assert!(
    FAILOVER_WITHIN.as_secs() >= ONE_PROVIDER_MOST.as_secs() && FAILOVER_WITHIN.as_secs() < 2 * ONE_PROVIDER_MOST.as_secs(),
    "the first provider has its whole chance once the providers are read, and the failover never lasts two"
);
const _: () = assert!(FAILOVER_WITHIN.as_secs() + EXEC_WITHIN.as_secs() + ANSWER_GRACE.as_secs() <= 300, "a publish never waits more than five minutes on its smoke check");
/// How long one Chromium start may take in the preflight, and all of them
/// together; and the one start of the browser it found, for the page. A cold
/// start on a loaded sandbox takes several seconds, so the page's start has
/// as long as each of the preflight's: one try, failing closed, never less.
pub const LAUNCH_MS: u64 = 10_000;
const LAUNCH_BUDGET_MS: u64 = 14_000;
pub const RELAUNCH_MS: u64 = 10_000;
const _: () = assert!(RELAUNCH_MS >= LAUNCH_MS, "the page's one start has as long as each of the preflight's");
const _: () = assert!(
    LAUNCH_BUDGET_MS + LAUNCH_MS <= DRIVER_WITHIN.as_secs() * 1000,
    "the preflight's last start ends before the driver's own limit"
);
/// The slack a run with the page keeps before its limit when it starts a
/// width (the driver's `TOTAL - PER - 2500`).
const WIDTH_SLACK_MS: u64 = 2_500;
const _: () = assert!(
    RELAUNCH_MS + 2 * (PER_WIDTH.as_millis() as u64 + SETTLE.as_millis() as u64) + WIDTH_SLACK_MS <= DRIVER_WITHIN.as_millis() as u64,
    "after the browser's slowest start, both widths have their whole wait and settle"
);
/// What the driver's command exits with when the sandbox cannot run it
/// (no `node`, no temporary folder).
pub const SETUP_FAILED: i32 = 86;
/// How long a check's sandbox lives at most, where its provider takes a
/// time to live: one the hub lost track of ends by itself.
const SANDBOX_TTL_S: u64 = 600;
/// What a check's sandbox is labelled with (`create --thread`).
pub const SMOKE_LABEL: &str = "sidebar-page-smoke";
/// The most errors kept per width, and of each the most characters.
const ERRORS_MOST: usize = 20;
const ERROR_CHARS_MOST: usize = 500;
/// The URLs CDP blocks, beside the resolver and the proxy.
pub const BLOCKED_URLS: [&str; 5] = ["http://*", "https://*", "ws://*", "wss://*", "file://*"];
/// The most a run's stdin may hold: boat.dev's `exec` takes 5 MiB.
pub const STDIN_MOST: usize = 5 * 1024 * 1024;
/// How often sandboxes whose destroy failed are tried again.
const SWEEP_EVERY: Duration = Duration::from_secs(5 * 60);

/// Why a page that was sent to the browser is refused when no verdict came
/// back: each says to publish again, none blames the page for it.
pub const DID_NOT_FINISH: &str = "the smoke check did not finish in time: publish again";
pub const REPORT_MISSING: &str = "the smoke check ended before it said how the page ran: publish again";
pub const REPORT_TAMPERED: &str = "the smoke check's report was not the driver's own";

/// The first policy every Page runs under (S3's `cspFor`).
pub fn csp_for(nonce: &str) -> String {
    format!("default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none';")
}

/// The newest kit a check's frame runs (S3's `KIT_VERSION`): the record's
/// own, so the two never drift apart. A page is checked under the kit it
/// needs, its `<html data-kit>` and its `pill.kit` alike.
pub const KIT: u32 = pill_proto::SIDEBAR_PAGE_KIT_VERSION;

/// The second policy (S3's `CSP_INLINE_ONLY`): with the first, a script
/// runs only if it is inline and nonce'd.
pub const CSP_INLINE_ONLY: &str = "script-src 'unsafe-inline';";

/// 128 random bits from the system's CSPRNG, as hex.
pub fn mint() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| format!("no random bytes: {err}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// ------------------------------------------------------------ the bundle

/// The elements whose text the HTML parser never reads as tags.
const RAW: [&str; 9] = ["style", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext"];

/// The bundle with its inline scripts stamped with `nonce`, as S3's
/// `stampScripts` does: every `<script>` start tag without a `src` gets it
/// (any nonce it had is dropped); one with a `src` gets none and is left to
/// the policy to refuse. Comments, script bodies and raw-text elements are
/// passed over as the parser passes over them. Where a tag's name, the tag
/// itself, a comment and a body end is the lint's own reading, so no page
/// passes it and is then left with a script that never runs, nor has one
/// stamped that the lint read as something else.
pub fn stamp_scripts(html: &str, nonce: &str) -> String {
    // ASCII lowercase keeps every byte where it was.
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() + 64);
    let mut i = 0;
    while i < html.len() {
        let Some(lt) = html[i..].find('<').map(|at| i + at) else {
            out.push_str(&html[i..]);
            break;
        };
        out.push_str(&html[i..lt]);
        if html[lt..].starts_with("<!--") {
            let stop = comment_end(html, lt + 4);
            out.push_str(&html[lt..stop]);
            i = stop;
            continue;
        }
        if !html.as_bytes().get(lt + 1).is_some_and(u8::is_ascii_alphabetic) {
            out.push('<');
            i = lt + 1;
            continue;
        }
        let tag = &lower[lt + 1..tag_name_end(html.as_bytes(), lt)];
        let close = tag_end(html, lt);
        let open = &html[lt..close];
        if tag == "script" {
            out.push_str(&stamp_tag(open, nonce));
            let stop = end_tag(html, "</script", close).unwrap_or(html.len());
            out.push_str(&html[close..stop]);
            i = stop;
            continue;
        }
        out.push_str(open);
        i = close;
        // An SVG's `<title/>` holds nothing, and what follows it is markup.
        if RAW.contains(&tag) && !(matches!(tag, "title" | "textarea") && open.ends_with("/>")) {
            let stop = end_tag(html, &format!("</{tag}"), close).unwrap_or(html.len());
            out.push_str(&html[close..stop]);
            i = stop;
        }
    }
    out
}

/// One `<script …>` tag stamped: its attributes as the lint reads them
/// ([`attributes`]: a `=` where a name starts is part of it, so `=src` is no
/// `src`), each as written, and written so that the parser reads them the
/// same again. A tag the page never ends is left as it is: the parser drops
/// it. S3's `stampTag`.
fn stamp_tag(open: &str, nonce: &str) -> String {
    let Some(inner) = open.strip_suffix('>').and_then(|open| open.get("<script".len()..)) else {
        return open.to_owned();
    };
    let mut out = String::from("<script");
    // Whether the last one written has no value: a `=` after it, spaces or
    // none between, would give it one.
    let mut bare = false;
    let mut src = false;
    for (name, value, at) in attributes(inner, 0) {
        // Where it ends, its value's quotes too. An `a=` with no value is
        // written `a`, or it would take the nonce for one.
        let mut end = at + name.len();
        let mut valued = false;
        if let Some(value) = value {
            let from = value.as_ptr() as usize - inner.as_ptr() as usize;
            let quoted = matches!(inner.as_bytes()[from - 1], b'"' | b'\'');
            if quoted && from + value.len() == inner.len() {
                return open.to_owned();
            }
            if quoted || !value.is_empty() {
                (end, valued) = (from + value.len() + usize::from(quoted), true);
            }
        }
        if name.eq_ignore_ascii_case("nonce") {
            continue;
        }
        src |= name.eq_ignore_ascii_case("src");
        out.push(if bare && name.starts_with('=') { '/' } else { ' ' });
        out.push_str(&inner[at..end]);
        bare = !valued;
    }
    if !src {
        out.push_str(&format!(" nonce=\"{nonce}\""));
    }
    out.push('>');
    out
}

/// S3's `/^\uFEFF?\s*<!doctype[^>]*>/i`, the BOM always dropped: the page
/// without what would open its document, which is ours.
fn strip_doctype(html: &str) -> &str {
    let page = html.strip_prefix('\u{feff}').unwrap_or(html);
    let rest = page.trim_start_matches(char::is_whitespace);
    match rest.get(..9) {
        Some(opens) if opens.eq_ignore_ascii_case("<!doctype") => rest.find('>').map_or(page, |end| &rest[end + 1..]),
        _ => page,
    }
}

/// The document a check's frame is given, built as S3's `assemble` builds
/// it: our doctype, `<html>` (S3's `data-kit`, the kit the page is stamped with, and
/// `data-mode` light; the bootstrap adds `data-frame` and `data-pointer` for
/// the width it runs at) and `<head>` first (the charset, both
/// policies, no DNS prefetch, no referrer, the viewport, and the nonce'd
/// bootstrap knowing the hello token), then the page with its inline
/// scripts stamped. Not one byte of the page comes before the policies or
/// the bootstrap, however it is written, and the frame always runs in
/// standards mode.
pub fn assemble(html: &str, kit: u32, nonce: &str, hello: &str) -> String {
    let page = stamp_scripts(strip_doctype(html), nonce);
    format!(
        "<!doctype html><html lang=\"en\" data-kit=\"{kit}\" data-mode=\"light\"><head><meta charset=\"utf-8\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{CSP_INLINE_ONLY}\">\
<meta http-equiv=\"x-dns-prefetch-control\" content=\"off\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\
<title>Page</title><script nonce=\"{nonce}\">{boot}</script></head>{page}",
        csp = csp_for(nonce),
        boot = boot(hello, kit),
    )
}

/// The bootstrap for a frame whose hello token is `hello`, with what `kit`
/// has and no more: a page stamped 2 opens in an app that has kit 2 alone, so
/// a helper or an icon of kit 3's it reaches only as it runs
/// (`pill.ui[name]`, `ICON[state]`) fails here, not there.
fn boot(hello: &str, kit: u32) -> String {
    let collections = serde_json::to_string(&crate::sidebar_page_bridge::allowed_record_collection_names()).unwrap_or_else(|_| "[]".into());
    BOOT.replace("%HELLO%", hello)
        .replace("%KIT%", &kit.min(KIT).to_string())
        .replace("%ICONS%", &pill_proto::SIDEBAR_PAGE_ICONS.len().to_string())
        .replace("%COLLECTIONS%", &collections)
}

/// The bootstrap, first in the frame (S3's `bootFrame`, shaped for a check):
/// it removes its own element (the token is in its text), takes and binds
/// the built-ins it uses before the page can replace them, hands the
/// harness one end of a `MessageChannel` with the token in a single
/// `hello`, tells it every `error`, `unhandledrejection` and the page
/// leaving for another document (`pagehide`, `beforeunload`, in capture),
/// and gives the page S3's `window.pill`: the kit's `ui` and `charts` with
/// their checks, handles and answers (nothing drawn), the 81 icons and
/// `<pill-icon>`, and calls that answer as an empty page would be answered
/// (`actions.cached` a dataset that never ran, `store.get` a key not set,
/// `clipboard.write` copied). Every call's arguments are checked as S3's
/// bridge (`bridge.ts` `route`) checks them, its forgiving forms included
/// (`menu({ items })`, `confirm({ confirmLabel })`, `export.csv` rows as
/// objects; a menu's `"-"`, and an element as its `anchor`, sent as its box
/// as `frame.ts` `anchored` sends it, for a page of kit 3 alone, since no
/// older app takes either; a badge's `icon` one of the 27 a View's row
/// takes), and arguments the frame's port cannot clone (a function, a node
/// anywhere else) are refused first, in `frame.ts`'s words (`takes plain
/// data`): a call it would refuse is a rejection here too, so a page that
/// leaves one unhandled is refused. Each call looks only at the arguments
/// `frame.ts` forwards (`pill.menu(items, cb)` sends `items` alone), and
/// `pill.data` reads only the collections the app's host does (`viewHost.ts`
/// `COLLECTIONS`, the hub's `ALLOWED_RECORD_COLLECTIONS`, written in as
/// `%COLLECTIONS%`). Every `subscribe` throws `frame.ts`'s `TypeError`
/// without a callback (`store.subscribe(key, cb)` takes one key's changes,
/// `data.subscribe(collection, cb)` the empty query), and its arguments the
/// port cannot clone throw as `frame.ts`'s `send` throws them. A feed the
/// bridge would refuse is told to its callback as the bridge tells it
/// (`{ error: { code, message } }`, later; a `contract`'s listener hears a
/// `reset`, as `frame.ts` has it), and one whose arguments are malformed (the
/// bridge's own refusal, wrong in every app) fails the check too: a `data`
/// collection the host does not read is `bad_args` as well, and does not. No
/// refused feed holds one of the page's places. A `route` feed takes nothing
/// to refuse.
/// `auth`, `contract`, `clipboard` and `badge` are all there.
/// `client/app/test/sidebar-views-sdk-parity.test.mjs` runs this stub and
/// the app's own frame and bridge on the same calls.
/// Before any of the page runs it also marks `<html>` with the frame's
/// `data-frame` (`phone` at 600px or less, as the app shell's
/// `(max-width: 600px)` reads it, else `desk`) and `data-pointer`
/// (`coarse` or `fine`, as the browser reads `(pointer: coarse)`), as S3
/// does, and defines S5a's `window.localStorage` and `window.sessionStorage`
/// as `frame.ts` does (each a `Proxy` over a `Map` with the built-ins it uses
/// taken first, the same key rule, quotas and throws), both starting empty
/// and sending nothing: the frame's origin is opaque, so the browser's own
/// would throw `SecurityError` on any touch.
const BOOT: &str = r#"(function(){"use strict";
var me=document.currentScript;if(me&&me.parentNode)me.parentNode.removeChild(me);
var win=window,doc=document,freeze=Object.freeze,define=Object.defineProperty,keys=Object.keys,isArr=Array.isArray,from=Array.from,Prom=Promise,Err=Error,Str=String,Num=Number,M=Math,fin=Number.isFinite,blank=Object.create,clock=Date.now,parseDate=Date.parse;
var KIT=%KIT%;
var ch=new MessageChannel(),port=ch.port1;
var post=MessagePort.prototype.postMessage.bind(port);
var make=doc.createElement.bind(doc);
var send=function(m){try{post(m);}catch(e){}};
var later=win.setTimeout.bind(win);
var listen=function(on,type,fn,opts){on.addEventListener(type,fn,opts);};
win.parent.postMessage({pill:"%HELLO%",t:"hello"},"*",[ch.port2]);
var cut=function(v){var s;try{s=(v&&typeof v==="object"&&typeof v.message==="string")?((typeof v.name==="string"?v.name:"Error")+": "+v.message):Str(v);}catch(e){s="(an error that could not be read)";}return s.length>500?s.slice(0,500):s;};
listen(win,"error",function(ev){send({t:"error",kind:"error",message:cut(ev&&ev.error!==undefined&&ev.error!==null?ev.error:(ev&&ev.message)||"Script error")});});
listen(win,"unhandledrejection",function(ev){send({t:"error",kind:"rejection",message:cut(ev&&ev.reason)});});
var leave=function(){send({t:"leave"});};
listen(win,"pagehide",leave,true);
listen(win,"beforeunload",leave,true);
var root=doc.documentElement;
root.setAttribute("data-frame",win.innerWidth<=600?"phone":"desk");
root.setAttribute("data-pointer",typeof win.matchMedia==="function"&&win.matchMedia("(pointer: coarse)").matches?"coarse":"fine");
var R=Reflect,rapply=R.apply,rget=R.get,rset=R.set,rhas=R.has,rown=R.ownKeys,rdesc=R.getOwnPropertyDescriptor,rdel=R.deleteProperty;
var ObjProto=Object.prototype,hasOwn=ObjProto.hasOwnProperty,stringify=JSON.stringify,TypeErr=TypeError,Prox=Proxy,Table=Map,MP=Map.prototype,tag=Symbol.toStringTag;
var charAt=Str.prototype.charCodeAt,code=function(s,i){return rapply(charAt,s,[i]);};
var mGet=MP.get,mSet=MP.set,mHas=MP.has,mDel=MP["delete"],mClear=MP.clear,mKeys=MP.keys,mSize=rdesc(MP,"size").get;
var itNext=Object.getPrototypeOf(rapply(mKeys,new Table(),[])).next;
var DomErr=typeof win.DOMException==="function"?win.DOMException:null;
var add=function(list,value){define(list,list.length,{__proto__:null,value:value,writable:true,enumerable:true,configurable:true});};
var mapKeys=function(m){var out=[],it=rapply(mKeys,m,[]);for(;;){var r=rapply(itNext,it,[]);if(r.done)return out;add(out,r.value);}};
var utf8=function(s){var n=0;for(var i=0;i<s.length;i++){var c=code(s,i);if(c<0x80)n+=1;else if(c<0x800)n+=2;else if(c>=0xd800&&c<=0xdbff&&i+1<s.length&&(code(s,i+1)&0xfc00)===0xdc00){n+=4;i++;}else n+=3;}return n;};
var cost=function(k,v){return utf8("__ls__:"+k)+utf8(stringify(v));};
var okKey=function(k){if(k.length<1||k.length>120)return false;for(var i=0;i<k.length;i++){var c=code(k,i);if(c<0x20||(c>=0x7f&&c<=0x9f))return false;}return true;};
var quota=function(why){if(DomErr)return new DomErr(why,"QuotaExceededError");var e=new Err(why);define(e,"name",{__proto__:null,value:"QuotaExceededError"});return e;};
var makeStorage=function(data){
var used=0;
var api=blank(ObjProto);
var method=function(name,value){define(api,name,{__proto__:null,value:value,writable:true,configurable:true});};
var setItem=function(key,value){var k=Str(key);var v=Str(value);
if(!okKey(k))throw new TypeErr("pill: a localStorage key is 1 to 120 characters, none a control character");
var had=rapply(mHas,data,[k])?rapply(mGet,data,[k]):null;if(had===v)return;var c=cost(k,v);
if(utf8(stringify(v))>65536)throw quota("pill: one localStorage value holds at most 64 KiB");
if(had===null&&rapply(mSize,data,[])>=500)throw quota("pill: localStorage holds at most 500 keys");
if(used-(had===null?0:cost(k,had))+c>262144)throw quota("pill: localStorage holds at most 256 KiB, keys and values together");
used+=c-(had===null?0:cost(k,had));rapply(mSet,data,[k,v]);};
var removeItem=function(key){var k=Str(key);if(!rapply(mHas,data,[k]))return;used-=cost(k,rapply(mGet,data,[k]));rapply(mDel,data,[k]);};
method("getItem",function(key){var k=Str(key);return rapply(mHas,data,[k])?rapply(mGet,data,[k]):null;});
method("setItem",setItem);
method("removeItem",removeItem);
method("clear",function(){if(!rapply(mSize,data,[]))return;rapply(mClear,data,[]);used=0;});
method("key",function(n){var i=+n>>>0;var all=mapKeys(data);return i<all.length?all[i]:null;});
define(api,"length",{__proto__:null,get:function(){return rapply(mSize,data,[]);},configurable:true});
define(api,tag,{__proto__:null,value:"Storage",configurable:true});
var target=blank(api);
var seen=function(p){return typeof p==="string"&&!rhas(target,p)&&rapply(mHas,data,[p]);};
var isData=function(d){return rapply(hasOwn,d,["value"])&&!rapply(hasOwn,d,["get"])&&!rapply(hasOwn,d,["set"]);};
return new Prox(target,{__proto__:null,
get:function(t,p,r){return seen(p)?rapply(mGet,data,[p]):rget(t,p,r);},
set:function(t,p,v,r){if(typeof p!=="string")return rset(t,p,v,r);setItem(p,v);return true;},
has:function(t,p){return rhas(t,p)||(typeof p==="string"&&rapply(mHas,data,[p]));},
deleteProperty:function(t,p){if(!seen(p))return rdel(t,p);removeItem(p);return true;},
ownKeys:function(t){var out=mapKeys(data);var more=rown(t);for(var i=0;i<more.length;i++)add(out,more[i]);return out;},
getOwnPropertyDescriptor:function(t,p){return seen(p)?{__proto__:null,value:rapply(mGet,data,[p]),writable:true,enumerable:true,configurable:true}:rdesc(t,p);},
defineProperty:function(_t,p,d){if(typeof p!=="string"||!isData(d)||d.configurable===false)return false;setItem(p,d.value);return true;},
setPrototypeOf:function(){return false;},
preventExtensions:function(){return false;}});};
var areas=[["localStorage",makeStorage(new Table())],["sessionStorage",makeStorage(new Table())]];
for(var ai=0;ai<areas.length;ai++){try{define(win,areas[ai][0],{__proto__:null,value:areas[ai][1],writable:false,configurable:false,enumerable:true});}catch(e){}}
var MINUS="−",DASH="–";
var none=function(v){return v===undefined||v===null;};
var uiFail=function(w){throw new Err("pill.ui: "+w);};
var num=function(v,o){o=o||{};if(none(v)||!fin(v))return DASH;var d=typeof o.decimals==="number"?M.max(0,M.min(6,M.floor(o.decimals))):Num.isInteger(v)?0:2;var s=M.abs(v).toLocaleString("en-US",{minimumFractionDigits:d,maximumFractionDigits:d});var zero=s.replace(/[0.,]/g,"")==="";var lead=v<0&&!zero?MINUS:o.sign&&v>0&&!zero?"+":"";return lead+s+(none(o.unit)?"":o.unit);};
var windowOf=function(scrollTop,viewH,rowH,count,overscan){if(overscan===undefined)overscan=8;var h=M.max(1,rowH);var total=M.max(0,count)*h;var first=M.floor(M.max(0,scrollTop)/h);var last=M.ceil((M.max(0,scrollTop)+M.max(0,viewH))/h);var start=M.max(0,M.min(count,first-overscan));var end=M.max(start,M.min(count,last+overscan));return {start:start,end:end,top:start*h,total:total};};
var shownColumns=function(cols,width,phone){return cols.filter(function(c){var p=none(c.prio)?1:c.prio;if(phone)return p<=1;if(width<=720)return p<=1;if(width<=960)return p<=2;return true;});};
var virtualTable=function(el,o){if(!el||!o||!isArr(o.columns)||!o.columns.length)uiFail("virtualTable(element, { columns, rows })");el.setAttribute("aria-rowcount",Str((isArr(o.rows)?o.rows.length:0)+1));return {update:function(){},scrollTo:function(){},range:function(){return [0,0];},destroy:function(){}};};
var kanban=function(root){root.querySelectorAll(".u-kcard[data-id]");return {show:function(){},moveTo:function(){return Prom.resolve(null);},destroy:function(){}};};
var k2=function(name,needs,more){return function(el,o){if(!el||!o||typeof o.label!=="string"||!o.label||(needs&&!isArr(o[needs])))uiFail(name+"(element, { label"+(needs?", "+needs:"")+" })");var h={update:function(){},focus:function(){},destroy:function(){}};if(more)more(h);return h;};};
var filterBar=k2("filterBar",null),dataGrid=k2("dataGrid","columns"),timeline=k2("timeline","events");
var splitPane=k2("splitPane",null,function(h){h.show=function(){};});
var diffViewer=function(el,o){if(!o||!o.before||!o.after)uiFail("diffViewer(element, { label, before, after })");return k2("diffViewer",null,function(h){h.changes=function(){return 0;};})(el,o);};
var groupedList=k2("groupedList","groups"),tabs=k2("tabs","tabs"),checksLedger=k2("checksLedger","checks"),agentActivity=k2("agentActivity",null),splitButton=k2("splitButton",null);
var patchViewer=k2("patchViewer","files",function(h){h.goTo=function(){};});
var ago=function(at,now){if(now===undefined)now=clock();var t=typeof at==="number"?at:parseDate(at);if(!fin(t)||typeof now!=="number"||!fin(now))return DASH;var s=M.max(0,(now-t)/1000);return s<60?"now":s<3600?M.floor(s/60)+"m":s<86400?M.floor(s/3600)+"h":s<604800?M.floor(s/86400)+"d":s<31536000?M.floor(s/604800)+"w":M.floor(s/31536000)+"y";};
var ui={num:num,windowOf:windowOf,shownColumns:shownColumns,virtualTable:virtualTable,kanban:kanban,filterBar:filterBar,dataGrid:dataGrid,splitPane:splitPane,diffViewer:diffViewer,timeline:timeline};
if(KIT>=3){ui.groupedList=groupedList;ui.tabs=tabs;ui.splitButton=splitButton;ui.checksLedger=checksLedger;ui.agentActivity=agentActivity;ui.patchViewer=patchViewer;ui.ago=ago;}
freeze(ui);
var cFail=function(w){throw new Err("pill.charts: "+w);};
var MAX_SERIES=3,TYPES=["bar","stacked-bar","line","sparkline"],ROUND=/^(pie|donut|doughnut|gauge|area|radar|polar|radial|ring|funnel|treemap|sunburst)/i;
var COLOUR_KEYS=["color","colors","colour","colours","fill","fills","stroke","strokes","palette","theme","background","backgroundColor","borderColor","style","gradient"];
var format=function(v,decimals){if(none(v)||!fin(v))return DASH;var auto=none(decimals);var d=auto?(M.abs(v)>=100||Num.isInteger(v)?0:M.abs(v)>=1?2:3):decimals;var s=M.abs(v).toLocaleString("en-US",{minimumFractionDigits:auto?0:d,maximumFractionDigits:d});return v<0&&s.replace(/[0.,]/g,"")!==""?MINUS+s:s;};
var banned=function(o,at){if(!o||typeof o!=="object")return;if(isArr(o)){o.forEach(function(x,i){banned(x,at+"["+i+"]");});return;}keys(o).forEach(function(k){if(COLOUR_KEYS.indexOf(k)>=0)cFail("charts take no colour (`"+at+(at?".":"")+k+"`). Use `emphasis: 'primary' | 'muted'`; tone and dash are the kit's");if(k!=="values"&&k!=="labels")banned(o[k],at+(at?".":"")+k);});};
var check=function(spec){
if(!spec||typeof spec!=="object")cFail("a chart needs a spec: { type, labels, series }");
banned(spec,"");
var type=none(spec.type)?"bar":spec.type;
if(ROUND.test(type))cFail("no `"+type+"` charts: use `bar` or `stacked-bar` for parts of a whole, `line` for change over time");
if(TYPES.indexOf(type)<0)cFail("`type` is one of "+TYPES.join(", "));
var series=spec.series;
if(!isArr(series)||series.length===0)cFail("a chart needs at least one series");
if(series.length>MAX_SERIES)cFail("at most "+MAX_SERIES+" series (this one has "+series.length+"): split it into more charts, or sum the rest into one");
if(type==="sparkline"&&series.length!==1)cFail("a sparkline draws one series");
var len=series[0]&&isArr(series[0].values)?series[0].values.length:0;
var labels=spec.labels===undefined?from({length:len},function(_,i){return Str(i+1);}):spec.labels;
if(!isArr(labels))cFail("`labels` is a list of strings");
var out=series.map(function(s,i){
if(!s||typeof s!=="object")cFail("series "+(i+1)+" is { name, values }");
if(typeof s.name!=="string"||!s.name.trim())cFail("series "+(i+1)+" needs a `name` (it is written where the series ends)");
if(!isArr(s.values))cFail("series `"+s.name+"` needs `values`");
if(s.values.length!==labels.length)cFail("series `"+s.name+"` has "+s.values.length+" values for "+labels.length+" labels");
s.values.forEach(function(v){if(v!==null&&(typeof v!=="number"||!fin(v)))cFail("series `"+s.name+"` has a value that is not a number or null");});
if(s.emphasis!==undefined&&s.emphasis!=="primary"&&s.emphasis!=="muted")cFail("`emphasis` is 'primary' or 'muted'");
return {name:s.name.trim().slice(0,40),values:s.values.slice()};});
var r=none(spec.renderer)?"svg":spec.renderer;
if(r!=="svg"&&r!=="canvas")cFail("`renderer` is 'svg' or 'canvas'");
var h=none(spec.height)?(type==="sparkline"?32:200):spec.height;
if(typeof h!=="number"||!fin(h)||h<16||h>1200)cFail("`height` is a number of px from 16 to 1200");
var base=spec.from,part=spec.partialFrom;
if(!none(base)&&(typeof base!=="number"||!fin(base)))cFail("`from` is a number the value axis always reaches (like 0)");
if(!none(part)&&(typeof part!=="number"||!Num.isInteger(part)||part<0||part>=labels.length))cFail("`partialFrom` is the index of the first period still in progress, counted from 0 (this chart has "+labels.length+" labels)");
return {type:type,labels:labels.map(function(l){return Str(l).slice(0,60);}),series:out,unit:typeof spec.unit==="string"?spec.unit.slice(0,12):"",decimals:typeof spec.decimals==="number"&&spec.decimals>=0&&spec.decimals<=6?M.floor(spec.decimals):null};};
var readout=function(n,at){var L=n.labels.length;var i=at===null||at<0||at>=L?L-1:at;return {label:none(n.labels[i])?"":n.labels[i],items:n.series.map(function(s){var v=s.values[i];return {name:s.name,value:format(v,n.decimals)+(none(v)?"":n.unit)};})};};
var mount=function(el,spec,force){
if(!el||typeof el.append!=="function")cFail("draw a chart into an element: pill.charts.bar(element, spec)");
if(force&&spec&&spec.type!==undefined&&spec.type!==force){check(spec);cFail("this is the `"+force+"` chart; the spec says `"+spec.type+"`");}
var typed=function(s){if(!force)return s;var c={};if(s&&typeof s==="object")keys(s).forEach(function(k){c[k]=s[k];});c.type=force;return c;};
check(typed(spec));
return {update:function(next){check(typed(next));},select:function(){},destroy:function(){}};};
var charts=freeze({
bar:function(el,s){return mount(el,s,"bar");},
stackedBar:function(el,s){return mount(el,s,"stacked-bar");},
line:function(el,s){return mount(el,s,"line");},
sparkline:function(el,s){return mount(el,s,"sparkline");},
render:function(el,s){return mount(el,s);},
readout:function(s,at){return readout(check(s),typeof at==="number"&&Num.isInteger(at)?at:null);},
format:function(v,d){return format(typeof v==="number"?v:null,typeof d==="number"&&d>=0&&d<=6?M.floor(d):null);},
MAX_SERIES:MAX_SERIES});
var ICONS=["layout-dashboard","bar-chart","table","kanban","inbox","bug","git-pull-request","wallet","calendar","check-square","terminal","activity","database","layers","sliders","compass","file-text","clock","tag","bookmark","search","folder","globe","users","book-open","shield","message","git-merge","git-pr-draft","git-pr-closed","git-branch","git-commit","git-fork","diff","check","check-circle","alert-circle","alert-triangle","minus-circle","info","loader","skip","pause","stop","x","plus","minus","more","chevron-down","chevron-up","chevron-right","chevron-left","arrow-up","arrow-down","arrow-right","external-link","expand","collapse","refresh","filter","edit","copy","link","pin","trash","download","upload","send","reply","play","eye","lock","star","user","agent","bell","bolt","flag","code","server","box"];
var known=blank(null),newer=blank(null);
var ROW=ICONS.slice(0,%ICONS%);
if(KIT<3)ICONS.splice(ROW.length).forEach(function(n){newer[n]=true;});
ICONS.forEach(function(n){known[n]=true;});
var ce=win.customElements,Base=win.HTMLElement;
if(ce&&Base&&!ce.get("pill-icon")){
var warned=blank(null);
var draw=function(el){var name=el.getAttribute("name")||"";el.setAttribute("aria-hidden",el.hasAttribute("label")?"false":"true");if(el.hasAttribute("label")){el.setAttribute("role","img");el.setAttribute("aria-label",el.getAttribute("label")||"");}if(!known[name]){el.textContent="";if(!warned[name]){warned[name]=true;if(newer[name])send({t:"error",kind:"error",message:"pill-icon: kit 2 has no icon named \""+name+"\", and nothing in the page is read as needing a newer kit: name the icon where it is drawn, as <pill-icon name=\""+name+"\"> or icon(\""+name+"\"), or use one of `icons` in sidebar_page_guide"});console.warn("pill-icon: no icon named \""+name+"\". Icons: "+ICONS.join(", "));}return;}el.innerHTML="<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" focusable=\"false\"></svg>";};
class PillIcon extends Base{static get observedAttributes(){return ["name","label"];}connectedCallback(){draw(this);}attributeChangedCallback(){if(this.isConnected)draw(this);}}
ce.define("pill-icon",PillIcon);}
var gives=function(f){return function(){return Prom.resolve(f.apply(null,arguments));};};
var readied=false;
var hasOwn2=function(o,k){return rapply(hasOwn,o,[k]);};
var clone=typeof win.structuredClone==="function"?win.structuredClone.bind(win):null;
var plain=function(e){var t;try{t=e&&typeof e==="object"&&typeof e.message==="string"?(typeof e.name==="string"?e.name:"Error")+": "+e.message:Str(e);}catch(x){t="(an error that could not be read)";}return t.length>200?t.slice(0,200)+"…":t;};
var isStr=function(v,most){return typeof v==="string"&&v.length>0&&v.length<=(most||512);};
var isObj=function(v){return !!v&&typeof v==="object"&&!isArr(v);};
var badOf=function(m){return function(what){var e=new Err("pill."+m+": expected "+what);define(e,"code",{__proto__:null,value:"bad_args",enumerable:true});throw e;};};
var checked=function(m,n,f){return function(){var a=from(arguments);if(a.length>n)a.length=n;return new Prom(function(ok){if(clone){try{clone(a);}catch(e){throw new Err("pill: "+m+" takes plain data ("+plain(e)+")");}}ok(f(a,badOf(m)));});};};
var refused=function(m,f){var bad=badOf(m),wrong=false;try{f(function(what){wrong=true;bad(what);});return null;}catch(e){return {code:Str(e&&typeof e.code==="string"?e.code:"failed"),message:Str(e&&e.message),wrong:wrong};}};
var objOr=function(v,bad){return v===undefined?{}:isObj(v)?v:bad("an object");};
var str=function(v,what,most,bad){return isStr(v,most)?v:bad(what);};
var only=function(o,allowed,what,bad){keys(o).forEach(function(k){if(allowed.indexOf(k)<0)bad(what+" with only "+allowed.map(function(x){return "`"+x+"`";}).join(", ")+" (not `"+k+"`)");});};
var scopeOf=function(o,bad){var s=o.scope;return s===undefined||s==="page"||s==="member"?s:bad("`scope` as \"page\" or \"member\"");};
var authScope=function(o,bad){var s=o.scope;return s===undefined?"page":s==="page"||s==="workspace"?s:bad("`scope` as \"page\" or \"workspace\"");};
var PROVIDER=/^[a-z0-9][a-z0-9_-]{0,63}$/,SLOT=/^[a-z][a-z0-9_]{0,31}$/,AUTH_KINDS=["api_key","bearer","oauth","cookies"];
var scoped=function(v,bad){var o=objOr(v,bad);only(o,["scope"],"options",bad);return scopeOf(o,bad);};
var provider=function(v,bad){return typeof v==="string"&&PROVIDER.test(v)?v:bad("a provider (1 to 64 of a-z, 0-9, `_` and `-`)");};
var signIn=function(a,bad){var p=provider(a[0],bad);var o=objOr(a[1],bad);only(o,["scope"],"options",bad);return status(p,authScope(o,bad));};
var status=function(p,scope){return {connected:false,provider:p,scope:scope,expired:false};};
var query=function(v,bad){var q=objOr(v,bad);only(q,["filter","sort","limit","fields"],"options",bad);
if(q.limit!==undefined&&!(typeof q.limit==="number"&&Num.isInteger(q.limit)&&q.limit>0&&q.limit<=10000))bad("`limit` from 1 to 10000");
if(q.sort!==undefined&&!(typeof q.sort==="string"||(isArr(q.sort)&&q.sort.every(function(s){return typeof s==="string";}))))bad("`sort` as a field or fields");
if(q.filter!==undefined&&!isObj(q.filter))bad("`filter` as an object");
if(q.fields!==undefined&&!(isArr(q.fields)&&q.fields.length>0&&q.fields.length<=64&&q.fields.every(function(f){return isStr(f,64)&&f.trim()===f;})))bad("`fields` as 1 to 64 keys of a row");};
var https=function(v,bad){if(typeof v!=="string"||v.length>2000)bad("`loginUrl` as an https:// address");var u;try{u=new win.URL(v);}catch(e){bad("`loginUrl` as an https:// address");}if(u.protocol!=="https:"||!u.hostname||u.username||u.password)bad("`loginUrl` as an https:// address");};
var linkUrl=function(v,bad){var what="`id` as an https:// address of at most 2000 characters, with no space, name or password in it";if(typeof v!=="string"||v.length>2000||/[\s\\\p{C}]/u.test(v)||!/^https:\/\/[^\/?#]/i.test(v)||/^https:\/\/[^\/?#]*@/i.test(v))bad(what);var u;try{u=new win.URL(v);}catch(e){bad(what);}if(u.protocol!=="https:"||!u.hostname||u.username||u.password||u.href.length>2000)bad(what);};
var csvRows=function(v){if(!isArr(v)||v.length>200000)return null;if(v.every(isArr))return v;if(!v.every(isObj))return null;var head=[];v.forEach(function(r){keys(r).forEach(function(k){if(head.indexOf(k)<0)head.push(k);});});return head.length?[head].concat(v.map(function(r){return head.map(function(k){return hasOwn2(r,k)?r[k]:null;});})):null;};
var token=function(v){var t=typeof v==="number"&&Num.isSafeInteger(v)&&v>=0?Str(v):v;return typeof t==="string"&&t.length>=1&&t.length<=128&&!/[\u0000-\u001f\u007f-\u009f]/.test(t)?t:null;};
var contractOk=function(slot,op,input,o){if(clone){try{clone([slot,op,input===undefined?{}:input,o===undefined?{}:o]);}catch(e){return false;}}if(typeof slot!=="string"||!SLOT.test(slot)||typeof op!=="string"||!SLOT.test(op))return false;
var i=input===undefined||input===null?{}:isObj(input)?input:null;if(!i)return false;var text;try{text=stringify(i);}catch(e){return false;}if(typeof text!=="string"||utf8(text)>65536)return false;
var opts=o===undefined?{}:isObj(o)?o:null;if(!opts||keys(opts).some(function(k){return k!=="key"&&k!=="expectedRev";}))return false;
var key=opts.key===undefined?undefined:token(opts.key),rev=opts.expectedRev===undefined?undefined:token(opts.expectedRev);if(key===null||rev===null)return false;
return op!=="list"?key!==undefined&&rev!==undefined:key===undefined&&rev===undefined;};
var MAX_FEEDS=64,CONTRACT_FEEDS_MOST=8,feeds=0,slots=0;
var follow=function(m,a,cb,why){if(typeof cb!=="function")throw new TypeErr("pill: "+m+".subscribe needs a callback");if(clone)clone(a);var on=true,slot=m==="contract"?1:0;
if(feeds>=MAX_FEEDS)why={code:"too_many_feeds",message:"a page holds at most "+MAX_FEEDS+" subscriptions",wrong:true};
else if(slot&&slots>=CONTRACT_FEEDS_MOST)why={code:"too_many_feeds",message:"a page follows at most "+CONTRACT_FEEDS_MOST+" contract slots",wrong:true};
var held=!why;if(held){feeds++;slots+=slot;}var free=function(){if(held){held=false;feeds--;slots-=slot;}};
if(why){if(why.wrong)send({t:"error",kind:"rejection",message:cut(new Err(why.message))});later(function(){if(on)cb({error:{code:why.code,message:why.message}});},0);}return function(){on=false;free();};};
var COLLECTIONS=%COLLECTIONS%;
var dataOf=function(a,bad){str(a[0],"a collection name",128,bad);query(none(a[1])?{}:a[1],bad);if(COLLECTIONS.indexOf(a[0])<0){var e=new Err("pill.data reads "+COLLECTIONS.join(", "));define(e,"code",{__proto__:null,value:"bad_args",enumerable:true});throw e;}};
var toast=checked("toast",2,function(a,bad){str(a[0],"a message",200,bad);if(a[1]!==undefined){if(!isObj(a[1]))bad("an action as { label }");str(a[1].label,"an action label",40,bad);}return null;});
var Elem=typeof win.Element==="function"?win.Element:null,boxOf=Elem&&Elem.prototype.getBoundingClientRect;
var anchored=function(given){if(KIT<3||!Elem||!boxOf||!given||typeof given!=="object"||isArr(given))return given;var {anchor,...rest}=given;if(!(anchor instanceof Elem))return given;var r=rapply(boxOf,anchor,[]);return r.width>0&&r.height>0?{...rest,anchor:{x:r.left,y:r.top,w:r.width,h:r.height}}:rest;};
var menu=checked("menu",1,function(a,bad){var given=a[0];if(isObj(given)){only(given,["items","anchor"],"{ items }",bad);given=given.items;}
if(!(isArr(given)&&given.length>0&&given.length<=40))bad("a list of 1 to 40 menu items");var some=false;given.forEach(function(it){if(KIT>=3&&it==="-")return;var i=isObj(it)?it:bad("menu items as { id, label }");str(i.id,"a menu item id",80,bad);str(i.label,"a menu item label",80,bad);some=true;});if(!some)bad("a menu with an item to choose");return null;});
var datasetOf=function(a,bad){return {name:str(a[0],"an action name",128,bad),state:"never-ran"};};
var pill=freeze({kit:KIT,
ready:function(){if(readied)return;readied=true;send({t:"ready"});},
dirty:function(){},saved:function(){},
call:checked("call",2,function(a,bad){var t=str(a[0],"a tool name",64,bad);if(!/^[a-z][a-z0-9_.]*$/.test(t))bad("a tool name (letters, digits, `_` and `.`)");objOr(none(a[1])?{}:a[1],bad);return null;}),
data:freeze({list:checked("data.list",2,function(a,bad){dataOf(a,bad);return [];}),
subscribe:function(collection,q,cb){var a=[collection,typeof q==="function"||none(q)?{}:q];return follow("data",a,typeof q==="function"?q:cb,refused("data.subscribe",function(bad){dataOf(a,bad);}));}}),
files:freeze({list:checked("files.list",2,function(a,bad){str(a[0],"a node",128,bad);str(a[1],"a path",4096,bad);return [];}),
read:checked("files.read",2,function(a,bad){str(a[0],"a node",128,bad);str(a[1],"a path",4096,bad);return null;}),
pick:checked("files.pick",1,function(a,bad){var o=objOr(none(a[0])?{}:a[0],bad);only(o,["accept","multiple"],"options",bad);if(o.accept!==undefined&&!(isArr(o.accept)&&o.accept.every(function(x){return isStr(x,128);})))bad("`accept` as a list of types");return [];})}),
actions:freeze({cached:checked("actions.cached",1,datasetOf),
run:checked("actions.run",2,function(a,bad){datasetOf(a,bad);objOr(none(a[1])?{}:a[1],bad);return {state:"ran",data:null,ms:0};}),
subscribe:function(name,cb){return follow("actions",[name],cb,refused("actions.subscribe",function(bad){datasetOf([name],bad);}));}}),
store:freeze({get:checked("store.get",2,function(a,bad){var key=str(a[0],"a key",256,bad);scoped(a[1],bad);return {key:key,value:null,entry_rev:0,rev:0};}),
set:checked("store.set",3,function(a,bad){var key=str(a[0],"a key",256,bad);var o=objOr(none(a[2])?{}:a[2],bad);only(o,["expectedRev","scope"],"options",bad);if(o.expectedRev!==undefined&&!(typeof o.expectedRev==="number"&&Num.isInteger(o.expectedRev)&&o.expectedRev>=0))bad("`expectedRev` as a revision number");var scope=scopeOf(o,bad);return {kind:"sidebar_page_store",page:"spg_smoke",key:key,entry_rev:1,scope:scope||"page"};}),
"delete":checked("store.delete",2,function(a,bad){str(a[0],"a key",256,bad);scoped(a[1],bad);return null;}),
subscribe:function(a,b,c){var keyed=typeof a==="string"&&a.length>0&&typeof b==="function";var opts=keyed?c:b;return follow("store",opts===undefined?[]:[opts],keyed?b:a,refused("store.subscribe",function(bad){scoped(opts,bad);}));}}),
auth:freeze({status:checked("auth.status",2,function(a,bad){return signIn(a,bad);}),
connect:checked("auth.connect",2,function(a,bad){var p=provider(a[0],bad);var o=none(a[1])?{}:a[1];if(!isObj(o))bad("{ kind, scope?, label?, loginUrl?, hint? }");only(o,["kind","scope","label","loginUrl","hint"],"options",bad);
if(AUTH_KINDS.indexOf(o.kind)<0)bad("`kind` as \"api_key\", \"bearer\", \"oauth\" or \"cookies\"");var scope=authScope(o,bad);
if(o.label!==undefined)str(o.label,"`label` as 1 to 60 characters",60,bad);if(o.loginUrl!==undefined)https(o.loginUrl,bad);if(o.hint!==undefined)str(o.hint,"`hint` as 1 to 200 characters",200,bad);return status(p,scope);}),
disconnect:checked("auth.disconnect",2,function(a,bad){return signIn(a,bad);}),
subscribe:function(p,opts,cb){var given=typeof opts==="function",a=given||opts===undefined?[p]:[p,opts];return follow("auth",a,given?opts:cb,refused("auth.subscribe",function(bad){signIn(a,bad);}));}}),
contract:freeze({call:function(slot,op,input,opts){return Prom.resolve(freeze(contractOk(slot,op,input,opts)?{ok:false,code:"unavailable"}:{ok:false,code:"invalid"}));},
subscribe:function(slot,listener){if(typeof listener!=="function")throw new TypeErr("pill: contract.subscribe needs a callback");return follow("contract",[slot],function(){listener(freeze({seq:0,kind:"reset"}));},refused("contract.subscribe",function(bad){if(typeof slot!=="string"||!SLOT.test(slot))bad("a slot's name");}));}}),
"export":freeze({csv:checked("export.csv",1,function(a,bad){var o=isObj(a[0])?a[0]:bad("{ filename, rows }");only(o,["filename","rows"],"{ filename, rows }",bad);str(o.filename,"a filename",200,bad);if(!csvRows(o.rows))bad("`rows` as a list of at most 200000 lists, or of objects naming their columns");return null;})}),
clipboard:freeze({write:checked("clipboard.write",1,function(a,bad){var t=a[0];if(!(typeof t==="string"&&t.length>0&&t.length<=262144&&utf8(t)<=262144))bad("text of 1 byte to 256 KiB");return true;})}),
route:freeze({get:gives(function(){return {};}),
set:checked("route.set",1,function(a,bad){var p=isObj(a[0])?a[0]:bad("route params as an object");var names=keys(p);if(names.length>32)bad("at most 32 route keys (not "+names.length+")");names.forEach(function(k){var v=p[k];if(!/^[A-Za-z0-9_-]{1,40}$/.test(k))bad("route keys of letters, digits, `_` and `-`");if(typeof v!=="string"&&typeof v!=="number"&&typeof v!=="boolean")bad("route values as strings");});return null;}),
subscribe:function(cb){return follow("route",[],cb);}}),
open:checked("open",1,function(a,bad){var t=isObj(a[0])?a[0]:bad("{ kind, id }");str(t.kind,"a kind",40,bad);if(t.kind==="url"){linkUrl(t.id,bad);bad("a tap or a key press in the View behind each web page it opens");}str(t.id,"an id",200,bad);return null;}),
menu:function(items){return menu(anchored(items));},
confirm:checked("confirm",1,function(a,bad){var o=isObj(a[0])?a[0]:bad("{ title, body?, confirm?, danger? }");var label=o.confirm===undefined?o.confirmLabel:o.confirm;str(o.title,"a title",120,bad);if(o.body!==undefined)str(o.body,"a body",1000,bad);if(label!==undefined)str(label,"a confirm label",40,bad);return false;}),
select:checked("select",1,function(a,bad){var o=isObj(a[0])?a[0]:bad("{ options }");var options=isArr(o.options)&&o.options.length>0&&o.options.length<=500?o.options:bad("1 to 500 options");if(o.title!==undefined)str(o.title,"a title",120,bad);options.forEach(function(x){var i=isObj(x)?x:bad("options as { id, label }");str(i.id,"an option id",200,bad);str(i.label,"an option label",200,bad);});return null;}),
toast:function(message,action){return action===undefined?toast(Str(message)):toast(Str(message),action);},
badge:freeze({set:checked("badge.set",1,function(a,bad){var o=isObj(a[0])?a[0]:bad("a badge as { count?, tone?, icon?, label? }");only(o,["count","tone","icon","label"],"a badge",bad);
if(o.count!==undefined&&!(typeof o.count==="number"&&Num.isInteger(o.count)&&o.count>=0&&o.count<=999999))bad("`count` as a whole number from 0 to 999999");if(o.tone!==undefined&&o.tone!=="attention"&&o.tone!=="neutral")bad("`tone` as \"attention\" or \"neutral\"");
if(o.icon!==undefined){if(o.tone==="neutral")bad("no `icon` in a neutral badge");str(o.icon,"`icon` as one of pill.icons",40,bad);if(ROW.indexOf(o.icon)<0)bad("`icon` as one of the "+ROW.length+" sidebar icons ("+ROW.join(", ")+")");}if(o.label!==undefined)str(o.label,"`label` as 1 to 80 characters",80,bad);return null;}),
clear:checked("badge.clear",0,function(a,bad){return null;})}),
discuss:checked("discuss",1,function(a,bad){var words=function(v,what,most,bad){str(v,what,most,bad);if(!String(v).replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g,"").trim())bad(what);};var o=isObj(a[0])?a[0]:bad("a brief as { title, subject?, kind?, facts?, instruction?, prompt?, context? }");only(o,["title","subject","kind","facts","instruction","prompt","context"],"a brief",bad);
words(o.title,"`title` as 1 to 120 characters",120,bad);if(o.subject!==undefined)words(o.subject,"`subject` as 1 to 120 characters",120,bad);if(o.kind!==undefined)words(o.kind,"`kind` as 1 to 40 characters",40,bad);
if(o.facts!==undefined){if(!(isArr(o.facts)&&o.facts.length<=12))bad("`facts` as at most 12 [label, value] pairs");o.facts.forEach(function(p){if(!(isArr(p)&&p.length===2))bad("each fact as a [label, value] pair");words(p[0],"fact labels and values of 1 to 160 characters",160,bad);words(p[1],"fact labels and values of 1 to 160 characters",160,bad);});}
if(o.instruction!==undefined)words(o.instruction,"`instruction` as 1 to 1000 characters",1000,bad);if(o.prompt!==undefined)words(o.prompt,"`prompt` as 1 to 200 characters",200,bad);if(o.context!==undefined)words(o.context,"`context` as 1 to 8000 characters",8000,bad);return null;}),
charts:charts,ui:ui,icons:freeze(ICONS.slice())});
define(win,"pill",{value:pill,writable:false,configurable:false,enumerable:true});
})();"#;

// ------------------------------------------------------------ the driver

/// The driver: zero-dependency Node that starts Chromium over
/// `--remote-debugging-pipe`. As a preflight (`mode: "preflight"`) it only
/// finds a browser that starts and says which; for the page (`"check"`) it
/// starts that one, mounts the page in the harness at each width in turn,
/// and prints one report fenced by the sentinel it is given on stdin. Its
/// deadline runs from its own start, reading stdin included.
///
/// The frame is kept in the harness's own renderer (no site isolation: the
/// browser lives for one check, in a sandbox with no network), so a page
/// that hangs the browser after `pill.ready()` stops the harness too and is
/// caught; and it is given an empty document first, so the page's first
/// script already reads the width it is checked at. A width is disarmed
/// before it is torn down: what the page throws or says then is not its.
pub const DRIVER: &str = r###""use strict";
const cp = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const started = Date.now();
let input;
try {
  input = JSON.parse(fs.readFileSync(0, "utf8"));
} catch (e) {
  process.stderr.write("pill-smoke: the driver was given no input\n");
  process.exit(86);
}
const MODE = input.mode === "preflight" ? "preflight" : "check";
const SENT = String(input.sentinel);
const HELLO = String(input.hello || "");
const DOC = MODE === "check" ? Buffer.from(String(input.doc_b64 || ""), "base64").toString("utf8") : "";
const PER = Number(input.per_width_ms);
const SETTLE = Number(input.settle_ms);
const LOOK = 50;
const TOTAL = Number(input.total_ms);
const LAUNCH = Number(input.launch_ms);
const LAUNCH_BUDGET = Number(input.launch_budget_ms);
const BLOCKED = input.blocked;
const ERRORS_MOST = 20;
const CLIP = 500;

const views = (input.widths || []).map((w) => ({ width: w.width, height: w.height, mobile: !!w.mobile, ready: false, errors: [], cdp: [], done: false }));
let done = false;
let launched = false;
let browser = null;
let dataDir = null;
let cur = null;
let crashed = false;

const clip = (s) => {
  s = String(s);
  return s.length > CLIP ? s.slice(0, CLIP) + "..." : s;
};
const msg = (e) => clip(e && e.message ? e.message : e);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function within(p, ms, what) {
  let t;
  const late = new Promise((_, no) => {
    t = setTimeout(() => no(new Error(what + " did not answer within " + ms + " ms")), ms);
  });
  return Promise.race([p, late]).finally(() => clearTimeout(t));
}
const alive = (child) => child && child.exitCode === null && child.signalCode === null;
function kill(child) {
  if (!alive(child)) return;
  try {
    process.kill(-child.pid, "SIGKILL");
  } catch (e) {
    try {
      child.kill("SIGKILL");
    } catch (e2) {}
  }
}
function gone(child, ms) {
  if (!alive(child)) return Promise.resolve();
  return new Promise((r) => {
    child.once("exit", r);
    setTimeout(r, ms);
  });
}
function rm(dir) {
  if (!dir) return;
  try {
    fs.rmSync(dir, { recursive: true, force: true });
  } catch (e) {}
}

async function finish(report) {
  if (done) return;
  done = true;
  clearTimeout(deadline);
  kill(browser);
  await gone(browser, 1500);
  rm(dataDir);
  const out = "\n<<<PILL_SMOKE:" + SENT + "\n" + JSON.stringify(report) + "\n" + SENT + ":PILL_SMOKE>>>\n";
  setTimeout(() => process.exit(0), 3000);
  process.stdout.write(out, () => process.exit(0));
}
function infra(why) {
  return finish({ infra: clip(why) });
}
function closed(why) {
  for (const v of views) if (!v.done) v.errors.push(why);
  return finish({ views: views.map((v) => ({ width: v.width, ready: v.ready, errors: v.errors.slice(0, ERRORS_MOST) })) });
}
function failed(e) {
  return launched ? closed("the smoke check failed: " + msg(e)) : infra("the smoke driver failed before the page ran: " + msg(e));
}
process.on("uncaughtException", failed);
process.on("unhandledRejection", failed);
// The deadline runs from the driver's own start, reading its stdin included.
const deadline = setTimeout(() => (launched ? closed("the smoke check ran out of time") : infra("Chromium did not start in time")), Math.max(0, TOTAL - (Date.now() - started)));

function runnable(p) {
  try {
    fs.accessSync(p, fs.constants.X_OK);
    return fs.statSync(p).isFile();
  } catch (e) {
    return false;
  }
}
function onPath(name) {
  for (const dir of (process.env.PATH || "").split(path.delimiter)) {
    if (dir && runnable(path.join(dir, name))) return path.join(dir, name);
  }
  return null;
}
function fromPlaywright() {
  const found = [];
  const roots = [process.env.PLAYWRIGHT_BROWSERS_PATH, path.join(os.homedir(), ".cache", "ms-playwright")].filter(Boolean);
  for (const root of roots) {
    let names = [];
    try {
      names = fs.readdirSync(root).sort().reverse();
    } catch (e) {
      continue;
    }
    for (const kind of ["chromium-", "chromium_headless_shell-"])
      for (const n of names)
        if (n.startsWith(kind))
          for (const rel of ["chrome-linux/chrome", "chrome-linux64/chrome", "chrome-headless-shell-linux64/chrome-headless-shell", "chrome-linux/headless_shell"]) {
            const p = path.join(root, n, rel);
            if (runnable(p)) found.push(p);
          }
  }
  return found;
}
function candidates() {
  const all = [];
  const own = process.env.PILL_SMOKE_CHROMIUM;
  if (own && runnable(own)) all.push(own);
  for (const n of ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable"]) {
    const p = onPath(n);
    if (p) all.push(p);
  }
  all.push(...fromPlaywright());
  const seen = new Set();
  return all.filter((p) => {
    let real = p;
    try {
      real = fs.realpathSync(p);
    } catch (e) {}
    if (seen.has(real)) return false;
    seen.add(real);
    return true;
  });
}

class Cdp {
  constructor(w, r) {
    this.w = w;
    this.id = 0;
    this.pending = new Map();
    this.handlers = [];
    this.closed = false;
    let buf = Buffer.alloc(0);
    r.on("data", (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      let at;
      while ((at = buf.indexOf(0)) >= 0) {
        const text = buf.subarray(0, at).toString("utf8");
        buf = buf.subarray(at + 1);
        let m;
        try {
          m = JSON.parse(text);
        } catch (e) {
          continue;
        }
        this.take(m);
      }
    });
    const end = () => {
      this.closed = true;
      for (const p of this.pending.values()) p.no(new Error("the browser closed its pipe"));
      this.pending.clear();
    };
    r.on("close", end);
    r.on("error", end);
    w.on("error", end);
  }
  take(m) {
    if (m.id !== undefined) {
      const p = this.pending.get(m.id);
      if (!p) return;
      this.pending.delete(m.id);
      if (m.error) p.no(new Error(m.error.message || "the browser refused " + p.method));
      else p.ok(m.result || {});
    } else if (m.method) {
      for (const h of this.handlers) {
        try {
          h(m.method, m.params || {}, m.sessionId);
        } catch (e) {}
      }
    }
  }
  send(method, params, sessionId) {
    if (this.closed) return Promise.reject(new Error("the browser is gone"));
    const id = ++this.id;
    const m = { id, method, params: params || {} };
    if (sessionId) m.sessionId = sessionId;
    return new Promise((ok, no) => {
      this.pending.set(id, { ok, no, method });
      try {
        this.w.write(JSON.stringify(m) + "\0");
      } catch (e) {
        this.pending.delete(id);
        no(e);
      }
    });
  }
}

// Whether Chromium can be started with no network at all: an unprivileged
// user and network namespace (`unshare -rn`), where the sandbox allows it.
// The run with the page does as its preflight did (`input.netns`), never
// probing again: where `unshare` then fails, Chromium does not start and
// the page is refused, never run outside the namespace it was let by for.
const NETNS = MODE === "check" ? input.netns === true : (() => {
  if (process.env.PILL_SMOKE_NETNS === "0") return false;
  try {
    return cp.spawnSync("unshare", ["-rn", "true"], { stdio: "ignore", timeout: 3000 }).status === 0;
  } catch (e) {
    return false;
  }
})();

const FLAGS = [
  "--remote-debugging-pipe",
  "--no-sandbox",
  "--disable-gpu",
  "--disable-dev-shm-usage",
  "--disable-background-networking",
  "--disable-sync",
  "--disable-extensions",
  "--disable-component-update",
  "--disable-default-apps",
  "--disable-domain-reliability",
  "--disable-breakpad",
  "--no-first-run",
  "--no-default-browser-check",
  "--no-pings",
  "--mute-audio",
  "--host-resolver-rules=MAP * ~NOTFOUND",
  "--proxy-server=http://0.0.0.0:1",
  "--proxy-bypass-list=<-loopback>",
  "--disable-site-isolation-trials",
  "--disable-features=IsolateSandboxedIframes,site-per-process,IsolateOrigins",
];

// What the browser is started with: the driver's own environment, but with
// no accessibility bridge (`NO_AT_BRIDGE`) and no D-Bus bus to reach. A
// headless browser has no use for either, and in a sandbox with no session
// bus (or in its own network namespace, where an abstract socket is out of
// reach) GTK's AT-SPI bridge waits on a bus that never answers and Chromium
// logs `dbind-WARNING` and `dbus/bus.cc` errors as it starts. A path that
// is no socket fails at once, so Chromium's own D-Bus clients neither probe
// for a bus nor stall on one. That is all it is for: it is no security
// boundary. Under `--no-sandbox` a compromised renderer could still open
// any bus socket the sandbox has by its path, whatever these say.
const NO_BUS = "unix:path=/dev/null";
const BROWSER_ENV = Object.assign({}, process.env, { NO_AT_BRIDGE: "1", DBUS_SESSION_BUS_ADDRESS: NO_BUS, DBUS_SYSTEM_BUS_ADDRESS: NO_BUS });

function launch(bin, mode, ms) {
  return new Promise((resolve) => {
    let dir;
    try {
      dir = fs.mkdtempSync(path.join(os.tmpdir(), "pill-smoke-"));
    } catch (e) {
      return resolve({ error: "no temporary folder: " + msg(e) });
    }
    // WebRTC over UDP is closed in the profile itself: Chromium dropped the
    // switch that once forced it (`--force-webrtc-ip-handling-policy`, inert
    // by Chrome 151, so it is not passed), but still reads the policy from
    // the prefs. The real-Chromium test proves it: no UDP candidate is
    // gathered and nothing reaches a live UDP listener, with or without the
    // network namespace.
    try {
      fs.mkdirSync(path.join(dir, "Default"));
      fs.writeFileSync(path.join(dir, "Default", "Preferences"), JSON.stringify({ webrtc: { ip_handling_policy: "disable_non_proxied_udp", multiple_routes_enabled: false, nonproxied_udp_enabled: false } }));
    } catch (e) {
      rm(dir);
      return resolve({ error: "the browser's profile could not be written: " + msg(e) });
    }
    const args = [mode, ...FLAGS, "--user-data-dir=" + dir, "about:blank"];
    let child;
    try {
      // In a network namespace of its own where the sandbox allows one: no
      // interface but a loopback that is down, so nothing leaves, whatever
      // the browser does.
      const how = { stdio: ["ignore", "ignore", "pipe", "pipe", "pipe"], detached: true, env: BROWSER_ENV };
      child = NETNS ? cp.spawn("unshare", ["-rn", bin, ...args], how) : cp.spawn(bin, args, how);
    } catch (e) {
      rm(dir);
      return resolve({ error: msg(e) });
    }
    let said = "";
    child.stderr.on("data", (d) => {
      said = (said + d).slice(-600);
    });
    child.stderr.on("error", () => {});
    const cdp = new Cdp(child.stdio[3], child.stdio[4]);
    let settled = false;
    const fail = (why) => {
      if (settled) return;
      settled = true;
      kill(child);
      gone(child, 1500).then(() => {
        rm(dir);
        const tail = said.trim().split("\n").slice(-2).join(" ");
        resolve({ error: why + (tail ? " (" + clip(tail) + ")" : "") });
      });
    };
    child.on("error", (e) => fail(msg(e)));
    child.on("exit", (code, sig) => fail("it exited (" + (code !== null ? code : sig) + ")"));
    setTimeout(() => fail("it did not answer within " + ms + " ms"), ms);
    cdp.send("Browser.getVersion").then(
      () => {
        if (settled) return;
        settled = true;
        resolve({ child, cdp, dir, bin, mode });
      },
      (e) => fail(msg(e)),
    );
  });
}

function harness(HELLO) {
  const meta = document.createElement("meta");
  meta.name = "viewport";
  meta.content = "width=device-width, initial-scale=1";
  (document.head || document.documentElement).appendChild(meta);
  if (!document.body) document.documentElement.appendChild(document.createElement("body"));
  const fill = "margin:0;padding:0;width:100%;height:100%;overflow:hidden";
  document.documentElement.style.cssText = fill;
  document.body.style.cssText = fill;
  let st = null;
  let frame = null;
  window.addEventListener("message", (e) => {
    const mine = st;
    if (!mine || !frame || mine.hello || e.source !== frame.contentWindow) return;
    const d = e.data;
    if (!d || typeof d !== "object" || d.pill !== HELLO || d.t !== "hello" || !e.ports || e.ports.length !== 1) return;
    mine.hello = true;
    e.ports[0].onmessage = (m) => {
      const x = m.data;
      if (mine !== st || mine.closed || !x || typeof x !== "object") return;
      if (x.t === "leave") mine.nav = true;
      else if (x.t === "ready") mine.ready = true;
      else if (x.t === "error" && mine.errors.length < 20) mine.errors.push(String(x.message).slice(0, 500));
    };
  });
  const drop = () => {
    if (frame) {
      frame.srcdoc = "";
      frame.remove();
      frame = null;
    }
    st = null;
  };
  window.__pillSmoke = {
    mount(doc) {
      drop();
      const mine = { hello: false, ready: false, errors: [], loads: 0, nav: false, closed: false };
      st = mine;
      const f = document.createElement("iframe");
      f.setAttribute("sandbox", "allow-scripts allow-forms");
      f.setAttribute("referrerpolicy", "no-referrer");
      f.setAttribute("allow", "");
      f.style.cssText = "position:fixed;left:0;top:0;width:100%;height:100%;border:0;margin:0;padding:0;display:block";
      let primed = false;
      f.addEventListener("load", () => {
        if (!primed) {
          primed = true;
          f.srcdoc = doc;
          return;
        }
        if (mine.closed) return;
        mine.loads += 1;
        if (mine.loads > 1) mine.nav = true;
      });
      f.srcdoc = "<!doctype html><title></title>";
      frame = f;
      document.body.appendChild(f);
      return true;
    },
    look() {
      return JSON.stringify(st);
    },
    unmount() {
      if (st) st.closed = true;
      drop();
      return true;
    },
  };
  return true;
}

function block(cdp, sid) {
  return cdp.send("Network.enable", {}, sid).then(() => cdp.send("Network.setBlockedURLs", { urls: BLOCKED }, sid));
}
function child(cdp, sid) {
  Promise.all([
    cdp.send("Runtime.enable", {}, sid).catch(() => {}),
    cdp.send("Inspector.enable", {}, sid).catch(() => {}),
    block(cdp, sid).catch(() => {}),
    cdp.send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, sid).catch(() => {}),
  ]).then(() => cdp.send("Runtime.runIfWaitingForDebugger", {}, sid).catch(() => {}));
}
// Values only: Chromium is never asked to await a promise of the page's. It
// holds one weakly, so a pending one may be collected, and one that never
// settles would keep its answer back.
async function evaluate(cdp, page, expression, ms) {
  const r = await within(cdp.send("Runtime.evaluate", { expression, returnByValue: true }, page), ms, "the page");
  if (r.exceptionDetails) throw new Error("the harness failed: " + clip(r.exceptionDetails.text || ""));
  return r.result ? r.result.value : undefined;
}

// How the page stands once it is ready or has left, or after `ms`: looked at
// every LOOK ms. All the looks share one deadline, a little past `ms`, so a
// page that stops answering is told of by then.
async function settled(cdp, page, ms) {
  const from = Date.now();
  for (;;) {
    const st = JSON.parse(await evaluate(cdp, page, "window.__pillSmoke.look()", Math.max(1, from + ms + 1500 - Date.now())));
    const left = from + ms - Date.now();
    if (!st || st.ready || st.nav || left <= 0) return st;
    await sleep(Math.min(LOOK, left));
  }
}

async function main() {
  let got = null;
  if (MODE === "check") {
    // The browser the preflight started, started again: no other is tried.
    const bin = String(input.bin || "");
    const mode = input.headless === "--headless" ? "--headless" : "--headless=new";
    if (!runnable(bin)) return infra("the browser the preflight found is not there");
    got = await launch(bin, mode, LAUNCH);
    if (!got.child) return infra("Chromium did not start again: " + got.error);
  } else {
    const bins = candidates();
    if (!bins.length) return infra("no Chromium in the sandbox (chromium, chromium-browser, google-chrome, google-chrome-stable, or Playwright's)");
    const whys = [];
    outer: for (const bin of bins.slice(0, 4)) {
      for (const mode of ["--headless=new", "--headless"]) {
        if (Date.now() - started > LAUNCH_BUDGET) break outer;
        const tried = await launch(bin, mode, LAUNCH);
        if (tried.child) {
          got = tried;
          break outer;
        }
        whys.push(path.basename(bin) + " " + mode + ": " + tried.error);
      }
    }
    if (!got) return infra("Chromium did not start: " + (whys.join("; ") || "no time left to start it"));
  }
  browser = got.child;
  dataDir = got.dir;
  const cdp = got.cdp;
  if (MODE === "preflight") {
    // No page runs in a preflight: it says which browser starts, and how.
    const version = await within(cdp.send("Browser.getVersion"), 3000, "Chromium").catch(() => ({}));
    return finish({ ok: true, bin: got.bin, headless: got.mode, netns: NETNS, product: clip(version.product || "") });
  }
  browser.on("exit", () => {
    crashed = true;
  });
  let page = null;
  const owners = new Map();
  cdp.handlers.push((method, p, sid) => {
    if (method === "Runtime.executionContextCreated") {
      // Each context belongs to the width it was made under: what it throws
      // later (a removed frame's unload handlers) is that width's, never
      // the next one's.
      if (cur && p.context) owners.set(sid + ":" + p.context.id, cur);
    } else if (method === "Runtime.exceptionThrown") {
      // Only what the page threw in a context made under the width being
      // checked counts: a frame torn down earlier, or the harness's own
      // page, never does.
      const d = p.exceptionDetails || {};
      const owner = owners.get(sid + ":" + d.executionContextId);
      if (!owner || owner !== cur || owner.closing || owner.done) return;
      const ex = d.exception || {};
      const what = typeof ex.description === "string" ? ex.description.split("\n")[0] : ex.value !== undefined ? JSON.stringify(ex.value) : "";
      if (owner.cdp.length < ERRORS_MOST) owner.cdp.push({ id: sid + ":" + d.exceptionId, text: clip(((d.text || "Uncaught") + (what ? " " + what : "")).trim()) });
    } else if (method === "Runtime.exceptionRevoked") {
      for (const v of views) v.cdp = v.cdp.filter((e) => e.id !== sid + ":" + p.exceptionId);
    } else if (method === "Inspector.targetCrashed") {
      crashed = true;
    } else if (method === "Target.attachedToTarget") {
      child(cdp, p.sessionId);
    } else if (method === "Target.detachedFromTarget" && page && p.sessionId === page) {
      crashed = true;
    }
  });
  const { targetId } = await within(cdp.send("Target.createTarget", { url: "about:blank" }), 5000, "Chromium");
  page = (await within(cdp.send("Target.attachToTarget", { targetId, flatten: true }), 5000, "Chromium")).sessionId;
  await within(
    Promise.all([
      cdp.send("Page.enable", {}, page),
      cdp.send("Runtime.enable", {}, page),
      cdp.send("Inspector.enable", {}, page).catch(() => {}),
      block(cdp, page),
      cdp.send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, page),
    ]),
    5000,
    "Chromium",
  );
  if ((await evaluate(cdp, page, "(" + harness.toString() + ")(" + JSON.stringify(HELLO) + ")", 5000)) !== true) throw new Error("the harness did not start");

  launched = true;
  for (const v of views) {
    if (done) return;
    if (Date.now() - started > TOTAL - PER - 2500) break;
    cur = v;
    let st = null;
    let hung = false;
    try {
      await within(cdp.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 1, mobile: v.mobile }, page), 3000, "Chromium");
      await within(cdp.send("Emulation.setTouchEmulationEnabled", { enabled: v.mobile, maxTouchPoints: v.mobile ? 5 : 1 }, page), 3000, "Chromium").catch(() => {});
      if ((await evaluate(cdp, page, "window.__pillSmoke.mount(" + JSON.stringify(DOC) + ")", 3000)) !== true) throw new Error("the harness could not mount the page");
      st = await settled(cdp, page, PER);
      if (st && st.ready && !st.nav) {
        await sleep(SETTLE);
        st = JSON.parse(await evaluate(cdp, page, "window.__pillSmoke.look()", 2000));
      }
      // Disarmed first: what the page throws or says as it is torn down is
      // not this width's.
      v.closing = true;
      await evaluate(cdp, page, "window.__pillSmoke.unmount()", 2000);
    } catch (e) {
      hung = true;
    }
    const own = v.cdp.length ? v.cdp.map((e) => e.text) : st && st.errors ? st.errors.map((m) => "Uncaught " + m) : [];
    const more = [];
    if (st && st.nav) more.push("the page loaded another document (a link, a reload, `location` or a form)");
    if (crashed) more.push("the page crashed the browser at " + v.width + "px");
    else if (hung) more.push("the page stopped answering at " + v.width + "px");
    v.errors = own.concat(more);
    v.ready = !!(st && st.ready);
    v.done = true;
    cur = null;
    if (crashed || hung) {
      for (const o of views)
        if (!o.done) {
          o.errors.push("not checked: the page " + (crashed ? "crashed the browser" : "stopped answering") + " at " + v.width + "px");
          o.done = true;
        }
      break;
    }
  }
  return closed("the smoke check ran out of time");
}

main().catch(failed);
"###;

/// The command the driver runs as, in both runs: a POSIX shell that checks
/// for `node`, writes the driver (sent in base64, so no plugin's quoting
/// can change it) to a temporary folder, runs it with the shell's stdin,
/// and removes the folder. Anything before `node` starts exits
/// [`SETUP_FAILED`].
pub fn driver_argv() -> Vec<String> {
    let driver = crate::pictures::base64_encode(DRIVER.as_bytes());
    let line = format!(
        "command -v node >/dev/null 2>&1 || {{ echo 'pill-smoke: the sandbox has no node' >&2; exit {SETUP_FAILED}; }}; \
d=$(mktemp -d 2>/dev/null) || {{ echo 'pill-smoke: no temporary folder' >&2; exit {SETUP_FAILED}; }}; \
printf %s '{driver}' | base64 -d > \"$d/driver.js\" || {{ rm -rf \"$d\"; echo 'pill-smoke: the driver could not be written' >&2; exit {SETUP_FAILED}; }}; \
node \"$d/driver.js\"; c=$?; rm -rf \"$d\"; exit $c"
    );
    vec!["sh".into(), "-c".into(), line]
}

/// The widest a phone is: the app shell's `(max-width: 600px)` (`route.ts`),
/// as the bootstrap's `data-frame` reads it too.
pub const PHONE_MOST: u32 = 600;

/// The viewport a width is checked at: 390px as a phone (390x844, mobile),
/// 1280px as a desk (1280x800); any other a phone at [`PHONE_MOST`] or less.
pub fn viewport(width: u32) -> (u32, u32, bool) {
    match width {
        390 => (390, 844, true),
        1280 => (1280, 800, false),
        w if w <= PHONE_MOST => (w, 844, true),
        w => (w, 800, false),
    }
}

/// How long each part of a check may take: the constants above, shorter in
/// tests.
#[derive(Clone, Copy, Debug)]
pub struct SmokeTiming {
    pub per_width: Duration,
    pub settle: Duration,
    pub driver_within: Duration,
    pub exec_within: Duration,
    /// How long a provider's sandbox is waited for ([`CREATE_WAIT`]).
    pub create_wait: Duration,
    /// How long the failover across providers may take ([`FAILOVER_WITHIN`]).
    pub failover_within: Duration,
}

impl Default for SmokeTiming {
    fn default() -> SmokeTiming {
        SmokeTiming { per_width: PER_WIDTH, settle: SETTLE, driver_within: DRIVER_WITHIN, exec_within: EXEC_WITHIN, create_wait: CREATE_WAIT, failover_within: FAILOVER_WITHIN }
    }
}

/// The browser the preflight started, and how: the run with the page starts
/// that one again, and tries no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub bin: String,
    pub headless: String,
    /// Whether the preflight started it in a network namespace of its own:
    /// the run with the page does the same, never deciding again (a browser
    /// let by only for its namespace must never run the page without it).
    pub netns: bool,
}

/// What the preflight is given on its stdin: its sentinel, and no page.
pub fn preflight_input(sentinel: &str, timing: &SmokeTiming) -> Value {
    json!({
        "mode": "preflight",
        "sentinel": sentinel,
        "total_ms": timing.driver_within.as_millis() as u64,
        "launch_ms": LAUNCH_MS,
        "launch_budget_ms": LAUNCH_BUDGET_MS,
    })
}

/// What the run with the page is given on its stdin: the sentinel, the
/// hello token, the frame's document in base64 (so its size never depends
/// on how the page escapes), the browser to start and the widths. Never on
/// its command line.
pub fn driver_input(doc: &str, sentinel: &str, hello: &str, launch: &Launch, widths: &[u32], timing: &SmokeTiming) -> Value {
    let widths: Vec<Value> = widths
        .iter()
        .map(|&w| {
            let (width, height, mobile) = viewport(w);
            json!({ "width": width, "height": height, "mobile": mobile })
        })
        .collect();
    json!({
        "mode": "check",
        "sentinel": sentinel,
        "hello": hello,
        "doc_b64": crate::pictures::base64_encode(doc.as_bytes()),
        "bin": launch.bin,
        "headless": launch.headless,
        "netns": launch.netns,
        "widths": widths,
        "per_width_ms": timing.per_width.as_millis() as u64,
        "settle_ms": timing.settle.as_millis() as u64,
        "total_ms": timing.driver_within.as_millis() as u64,
        "launch_ms": RELAUNCH_MS,
        "launch_budget_ms": RELAUNCH_MS,
        "blocked": BLOCKED_URLS,
    })
}

fn tail(text: &str) -> String {
    let text = text.trim();
    let start = text.char_indices().rev().nth(399).map_or(0, |(at, _)| at);
    text[start..].replace('\n', " ")
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(ERROR_CHARS_MOST) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text.to_owned(),
    }
}

/// Every width refused with `why`.
pub fn refused(widths: &[u32], why: &str) -> Vec<SmokeView> {
    widths.iter().map(|&width| SmokeView { width, ready: false, errors: vec![why.to_owned()] }).collect()
}

/// The driver's report, when there is exactly one fenced by `sentinel`:
/// only the driver knows the sentinel, so nothing the page prints or draws
/// can stand in for it. Else why not ([`REPORT_MISSING`] or
/// [`REPORT_TAMPERED`]).
pub fn fenced(stdout: &str, sentinel: &str) -> Result<Value, &'static str> {
    let open = format!("<<<PILL_SMOKE:{sentinel}\n");
    let close = format!("\n{sentinel}:PILL_SMOKE>>>");
    let opens: Vec<usize> = stdout.match_indices(&open).map(|(at, _)| at).collect();
    let closes = stdout.matches(&close).count();
    let from = match (opens.as_slice(), closes) {
        ([], 0) => return Err(REPORT_MISSING),
        ([at], 1) => at + open.len(),
        _ => return Err(REPORT_TAMPERED),
    };
    let Some(len) = stdout[from..].find(&close) else { return Err(REPORT_TAMPERED) };
    serde_json::from_str::<Value>(&stdout[from..from + len]).map_err(|_| REPORT_TAMPERED)
}

/// The provider's own error, when the run never reached the sandbox: a
/// plugin that fails (`network`, `unauthorized`, `not_found`, `bad_stdin`)
/// prints one `{"error": {"code", "message"}}` and nothing else. A run that
/// did reach it prints the driver's output, which is only ever its fenced
/// report, so nothing that ran there can pass for the provider failing.
pub fn provider_error(stdout: &str) -> Option<String> {
    if stdout.contains("<<<PILL_SMOKE:") {
        return None;
    }
    let said: Value = serde_json::from_str(stdout.trim()).ok()?;
    let code = said.get("error")?.get("code")?.as_str()?;
    let message = said["error"]["message"].as_str().unwrap_or_default();
    Some(clip(&format!("{code}: {}", message.replace('\n', " "))))
}

/// What the preflight says: the browser to start, or why the sandbox cannot
/// run the check (infra: the publish falls back to the static check).
pub fn read_preflight(ran: &Ran, sentinel: &str) -> Result<Launch, String> {
    let (code, stdout, stderr) = ran;
    if let Some(said) = provider_error(stdout) {
        return Err(format!("the sandbox provider failed ({said})"));
    }
    if *code == Some(SETUP_FAILED) {
        return Err(format!("the sandbox cannot run the smoke check: {}", tail(stderr)));
    }
    let report = fenced(stdout, sentinel).map_err(|_| format!("the smoke check's preflight said nothing it could read: {}", tail(stderr)))?;
    if let Some(why) = report.get("infra") {
        return Err(format!("the sandbox cannot run the smoke check: {}", clip(why.as_str().unwrap_or("the driver said no more"))));
    }
    let bin = report.get("bin").and_then(Value::as_str).filter(|b| report.get("ok") == Some(&Value::Bool(true)) && b.starts_with('/'));
    let headless = report.get("headless").and_then(Value::as_str).filter(|h| matches!(*h, "--headless=new" | "--headless"));
    let (Some(bin), Some(headless)) = (bin, headless) else { return Err("the smoke check's preflight did not say which browser started".into()) };
    let netns = report.get("netns").and_then(Value::as_bool).unwrap_or(false);
    let product = report.get("product").and_then(Value::as_str).unwrap_or_default();
    if !udp_shut(netns, product) {
        let named = if product.is_empty() { "a browser that did not say which" } else { product };
        return Err(format!("its browser ({}) could not be kept off UDP: no network namespace, and only full Chrome reads the profile's WebRTC policy", clip(named)));
    }
    Ok(Launch { bin: bin.to_owned(), headless: headless.to_owned(), netns })
}

/// Whether WebRTC is kept off UDP in the browser a preflight found. In a
/// network namespace of its own nothing leaves, whatever the browser is;
/// without one, only full Chrome reads the profile's
/// `webrtc.ip_handling_policy`. Full Chrome says `Chrome/<version>` to
/// `Browser.getVersion` in either headless mode (`google-chrome` 151,
/// Chrome for Testing 160); `chrome-headless-shell` says
/// `HeadlessChrome/<version>`, and is refused, as is a browser that says
/// nothing or anything else.
pub fn udp_shut(netns: bool, product: &str) -> bool {
    netns || product.strip_prefix("Chrome/").is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
}

/// What the run with the page says: each width as seen. Once the page was
/// sent, nothing is infra: a provider failing, no `node`, Chromium not
/// starting again, or a report missing or not the driver's own refuses
/// every width, each saying why (never as the page's fault).
pub fn read_check(ran: &Ran, sentinel: &str, widths: &[u32], provider: &str) -> Vec<SmokeView> {
    let (code, stdout, _) = ran;
    if let Some(said) = provider_error(stdout) {
        return refused(widths, &format!("{provider} failed while the page ran ({said}): publish again"));
    }
    if *code == Some(SETUP_FAILED) {
        return refused(widths, "the sandbox could not run the smoke check: publish again");
    }
    let report = match fenced(stdout, sentinel) {
        Ok(report) => report,
        Err(why) => return refused(widths, why),
    };
    if let Some(why) = report.get("infra") {
        return refused(widths, &format!("the sandbox could not start Chromium for the page ({}): publish again", clip(why.as_str().unwrap_or("the driver said no more"))));
    }
    let tampered = || refused(widths, REPORT_TAMPERED);
    let Some(seen) = report.get("views").and_then(Value::as_array) else { return tampered() };
    if seen.len() != widths.len() {
        return tampered();
    }
    let mut views = Vec::with_capacity(widths.len());
    for &width in widths {
        let mut of = seen.iter().filter(|v| v.get("width").and_then(Value::as_u64) == Some(u64::from(width)));
        let (Some(view), None) = (of.next(), of.next()) else { return tampered() };
        let Some(ready) = view.get("ready").and_then(Value::as_bool) else { return tampered() };
        let Some(errors) = view.get("errors").and_then(Value::as_array) else { return tampered() };
        let mut said = Vec::new();
        for error in errors.iter().take(ERRORS_MOST) {
            let Some(text) = error.as_str() else { return tampered() };
            said.push(clip(text));
        }
        views.push(SmokeView { width, ready, errors: said });
    }
    views
}

// ------------------------------------------------------------ sandboxes

/// What one run of a command in a sandbox gave: its exit code, stdout and
/// stderr.
pub type Ran = (Option<i32>, String, String);

/// Where the driver runs: the hub's sandbox providers ([`SandboxExec`]), or
/// a test's. Each call is one plugin call; the order, the failover and the
/// cleanup are [`SandboxSmoke`]'s.
pub trait SmokeExec: Send + Sync + 'static {
    /// The heavy-job providers, in the order they are tried: those whose
    /// reach leaves the page's work out are passed over ([`run`]).
    fn providers(self: Arc<Self>) -> BoxFut<Result<Vec<SandboxProvider>, String>>;
    /// Makes a sandbox for one check, isolated from the provider's account:
    /// its id. Never cut short: a sandbox made is always known.
    fn create(self: Arc<Self>, provider: SandboxProvider) -> BoxFut<Result<String, String>>;
    /// Runs `argv` in it with `stdin`.
    fn exec(self: Arc<Self>, provider: SandboxProvider, sandbox: String, argv: Vec<String>, stdin: Vec<u8>, within: Duration) -> BoxFut<Result<Ran, String>>;
    /// Destroys it (idempotent).
    fn destroy(self: Arc<Self>, provider: SandboxProvider, sandbox: String) -> BoxFut<Result<(), String>>;
}

/// The hub's own: its workspace's heavy-job providers, in their order,
/// through their plugins. Each sandbox it makes is noted until it is
/// destroyed.
pub struct SandboxExec {
    record: Record,
    sandboxes: Arc<Sandboxes>,
    ledger: Ledger,
}

impl SandboxExec {
    pub fn new(record: Record, keys: Arc<Keys>, data: &Path) -> Arc<SandboxExec> {
        SandboxExec::with_sandboxes(record, Arc::new(Sandboxes::new(keys)), data)
    }

    /// As [`SandboxExec::new`], through the hub's own `sandboxes` (its
    /// places' lists), so what a smoke check makes is never listed stale.
    pub fn with_sandboxes(record: Record, sandboxes: Arc<Sandboxes>, data: &Path) -> Arc<SandboxExec> {
        Arc::new(SandboxExec { record, sandboxes, ledger: Ledger::new(data.join("sandbox-smoke.json")) })
    }

    async fn all_providers(&self) -> Result<Vec<SandboxProvider>, String> {
        self.record
            .read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default()))
            .await
            .map_err(unread)
    }

    /// Destroys the sandboxes checks left: every one (at the hub's start no
    /// check runs), or only those whose destroy failed (`only_doomed`).
    pub async fn sweep(&self, only_doomed: bool) {
        if !self.ledger.all().iter().any(|l| !only_doomed || l.doomed) {
            return;
        }
        let providers = self.all_providers().await.unwrap_or_default();
        crate::sandboxes::destroy_leftovers(&self.sandboxes, &providers, &self.ledger, only_doomed).await;
    }
}

fn unread(err: impl std::fmt::Display) -> String {
    format!("the workspace could not be read: {err}")
}

/// The providers a check may make its sandbox on at `now`: those that take
/// heavy jobs, but none that takes only jobs that name it (pinned-only), as
/// a check names none. Err: every one of them is pinned-only.
fn takes_a_check(workspace: &Workspace, now: pill_proto::Millis) -> Result<Vec<SandboxProvider>, String> {
    let heavy = pill_proto::places::heavy_job_sandboxes(&workspace.sandbox_providers);
    let open: Vec<SandboxProvider> = heavy.iter().filter(|p| !workspace.sandbox_jobs.of(&p.id).is_pinned_only(now)).map(|p| (*p).clone()).collect();
    if open.is_empty() && !heavy.is_empty() {
        return Err("every sandbox provider that takes heavy jobs is in pinned-only mode, so the page was not run in a browser".into());
    }
    Ok(open)
}

impl SmokeExec for SandboxExec {
    fn providers(self: Arc<Self>) -> BoxFut<Result<Vec<SandboxProvider>, String>> {
        Box::pin(async move {
            let workspace = self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(unread)?;
            workspace.map_or_else(|| Ok(Vec::new()), |w| takes_a_check(&w, self.record.now()))
        })
    }

    fn create(self: Arc<Self>, provider: SandboxProvider) -> BoxFut<Result<String, String>> {
        Box::pin(async move {
            let (_, _, takes) = self.sandboxes.job_env(&provider).await.map_err(|why| crate::sandboxes::redact_token(&why))?;
            let takes = |o: &str| takes.iter().any(|t| t == o);
            // Untrusted code: never with the account's environment (a plugin
            // that cannot isolate refuses it, and the next is tried), and
            // closed to the outside wherever the provider can say so.
            let asked = ThreadSandbox {
                image: None,
                thread: SMOKE_LABEL.into(),
                project: None,
                from: None,
                inbound: if takes("inbound") { provider.closed_inbound() } else { None },
                isolated: true,
                ttl: Some(SANDBOX_TTL_S),
            };
            // The plugin's own time (`THREAD_CREATE_WITHIN`), never less:
            // a create cut short could leave a sandbox no one knows of.
            let id = self.sandboxes.create_thread_sandbox(&provider, &asked).await.map_err(|err| err.said())?;
            self.ledger.add(Leased { provider: provider.id.as_str().to_owned(), sandbox: id.clone(), job: SMOKE_LABEL.into(), doomed: false, kept: false });
            Ok(id)
        })
    }

    fn exec(self: Arc<Self>, provider: SandboxProvider, sandbox: String, argv: Vec<String>, stdin: Vec<u8>, within: Duration) -> BoxFut<Result<Ran, String>> {
        Box::pin(async move {
            let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
            self.sandboxes.exec_in(&provider, &sandbox, &argv, Some(stdin), within).await
        })
    }

    fn destroy(self: Arc<Self>, provider: SandboxProvider, sandbox: String) -> BoxFut<Result<(), String>> {
        Box::pin(async move {
            match self.sandboxes.destroy(&provider, &sandbox).await {
                Ok(()) => {
                    self.ledger.remove(provider.id.as_str(), &sandbox);
                    Ok(())
                }
                Err(why) => {
                    // Tried again by the sweep ([`SWEEP_EVERY`]).
                    self.ledger.doom(provider.id.as_str(), &sandbox);
                    Err(why)
                }
            }
        })
    }
}

/// A check's sandbox, destroyed however the check ends: [`Lease::finish`]
/// on the way out (in the background: a publish never waits for it), or,
/// when the check's future is dropped first (cancelled, timed out,
/// panicked), a destroy spawned from `Drop`.
struct Lease {
    exec: Arc<dyn SmokeExec>,
    provider: SandboxProvider,
    sandbox: Option<String>,
}

impl Lease {
    /// Destroys the sandbox; it stays noted here until the destroy has
    /// answered, so one dropped mid-destroy destroys it again.
    async fn end(mut self) {
        let Some(id) = self.sandbox.clone() else { return };
        if let Err(why) = self.exec.clone().destroy(self.provider.clone(), id.clone()).await {
            eprintln!("pill-hub: the smoke check's sandbox {id} on {} could not be destroyed yet: {why}", self.provider.name);
        }
        self.sandbox = None;
    }

    /// Destroys it in the background.
    fn finish(self) {
        tokio::spawn(self.end());
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let Some(id) = self.sandbox.take() else { return };
        let gone = self.exec.clone().destroy(self.provider.clone(), id.clone());
        let name = self.provider.name.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move {
                    if let Err(why) = gone.await {
                        eprintln!("pill-hub: the smoke check's sandbox {id} on {name} could not be destroyed yet: {why}");
                    }
                });
            }
            Err(_) => eprintln!("pill-hub: the smoke check's sandbox {id} on {name} was left: no runtime to destroy it from"),
        }
    }
}

/// Makes a sandbox on `provider`, apart from the check, waiting at most
/// `wait` for it: a check dropped while it is made, or one that stopped
/// waiting, never cuts the plugin short, and a sandbox made for a check no
/// longer waiting is destroyed at once (its [`Lease`] dropped when it
/// cannot be handed over).
async fn make(exec: &Arc<dyn SmokeExec>, provider: SandboxProvider, wait: Duration) -> Result<Lease, Unmade> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (making, on) = (exec.clone(), provider);
    tokio::spawn(async move {
        let made = making.clone().create(on.clone()).await.map(|id| Lease { exec: making, provider: on, sandbox: Some(id) });
        let _ = tx.send(made);
    });
    match tokio::time::timeout(wait, rx).await {
        Ok(made) => made.unwrap_or_else(|_| Err("making the sandbox failed".into())).map_err(Unmade::Failed),
        Err(_) => Err(Unmade::Late(wait)),
    }
}

/// Why no sandbox was handed over: its provider said why, or it was not
/// made within the wait.
enum Unmade {
    Failed(String),
    Late(Duration),
}

/// The smoke check in a sandbox: what the hub publishes with.
pub struct SandboxSmoke {
    exec: Arc<dyn SmokeExec>,
    timing: SmokeTiming,
    /// What looks again for sandboxes to destroy, where it has one
    /// ([`sweeping_smoke`]): ended with the check.
    sweep: Option<tokio::task::AbortHandle>,
}

/// Its sweep ends now, not when it next wakes. A sandbox it was in the middle
/// of destroying is in the ledger still, for the next start.
impl Drop for SandboxSmoke {
    fn drop(&mut self) {
        if let Some(sweep) = &self.sweep {
            sweep.abort();
        }
    }
}

impl SandboxSmoke {
    pub fn new(exec: Arc<dyn SmokeExec>) -> SandboxSmoke {
        SandboxSmoke::with_timing(exec, SmokeTiming::default())
    }

    pub fn with_timing(exec: Arc<dyn SmokeExec>, timing: SmokeTiming) -> SandboxSmoke {
        SandboxSmoke { exec, timing, sweep: None }
    }
}

impl SmokeCheck for SandboxSmoke {
    fn views(&self, html: String, kit: u32, widths: Vec<u32>, work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>> {
        let (exec, timing) = (self.exec.clone(), self.timing);
        Box::pin(async move {
            let ran = run(exec, timing, html, kit, widths, work).await;
            // The publish keeps only that it fell back: why is said here.
            if let Err(why) = &ran {
                eprintln!("pill-hub: the smoke check fell back to the static check: {why}");
            }
            ran
        })
    }
}

/// The preflight in `lease`'s sandbox: none of the page goes. Whatever goes
/// wrong here is the sandbox's: the next provider is tried, and past the
/// last the publish falls back. It is waited for at most `left`, what the
/// failover has left ([`FAILOVER_WITHIN`]).
async fn preflight(exec: &Arc<dyn SmokeExec>, lease: &Lease, sentinel: &str, timing: &SmokeTiming, left: Duration) -> Result<Launch, String> {
    let sandbox = lease.sandbox.clone().unwrap_or_default();
    let stdin = serde_json::to_vec(&preflight_input(sentinel, timing)).map_err(|err| err.to_string())?;
    let own = timing.exec_within + ANSWER_GRACE;
    match tokio::time::timeout(own.min(left), exec.clone().exec(lease.provider.clone(), sandbox, driver_argv(), stdin, timing.exec_within)).await {
        Ok(Ok(ran)) => read_preflight(&ran, sentinel),
        Ok(Err(why)) => Err(format!("its sandbox could not run the smoke check: {}", tail(&why))),
        Err(_) if left < own => Err(format!("{} before its preflight answered", out_of_time(timing))),
        Err(_) => Err(format!("its sandbox did not answer the smoke check's preflight within {} s", timing.exec_within.as_secs())),
    }
}

/// Why a provider was given up on, or never tried, past the failover's end.
fn out_of_time(timing: &SmokeTiming) -> String {
    format!("the smoke check's failover ran out of its {} ms", timing.failover_within.as_millis())
}

/// How long past its own `within` a run's answer is waited for.
const ANSWER_GRACE: Duration = Duration::from_secs(5);

async fn run(exec: Arc<dyn SmokeExec>, timing: SmokeTiming, html: String, kit: u32, widths: Vec<u32>, work: Reaching) -> Result<Vec<SmokeView>, String> {
    let (nonce, hello, sentinel, pre_sentinel) = (mint()?, mint()?, mint()?, mint()?);
    let doc = assemble(&html, kit, &nonce, &hello);
    // Sized before any sandbox is made: a run its provider would refuse
    // for its size is never started. The document goes in base64, so this
    // is the page's size, never how it escapes; a page over it is refused.
    let framed = doc.len().div_ceil(3) * 4;
    if framed + 64 * 1024 > STDIN_MOST {
        return Ok(refused(&widths, &format!("the page is too large to smoke check ({} KiB framed, at most {} KiB)", framed / 1024, (STDIN_MOST - 64 * 1024) / 1024)));
    }
    // Everything before the page is sent has [`FAILOVER_WITHIN`], reading
    // which providers to try included: a read that never answers falls
    // back at the deadline like a provider that never makes a sandbox.
    let deadline = tokio::time::Instant::now() + timing.failover_within;
    let left = || deadline.saturating_duration_since(tokio::time::Instant::now());
    let mut providers = match tokio::time::timeout_at(deadline, exec.clone().providers()).await {
        Ok(read) => read?,
        Err(_) => return Err(format!("{} before the sandbox providers were read", out_of_time(&timing))),
    };
    // The page is its project's content: never run, nor a sandbox made for
    // it, on a provider whose reach leaves that work out. With none left it
    // runs nowhere, and the publish has the static check alone.
    providers.retain(|p| pill_proto::targets::provider_covers(Some(&work), p));
    if providers.is_empty() {
        return Err("no sandbox provider that takes heavy jobs reaches the page's work, so it was not run in a browser".into());
    }
    // Only a sandbox with none of the account in it runs a page.
    let (isolated, open): (Vec<SandboxProvider>, Vec<SandboxProvider>) = providers.into_iter().partition(|p| p.effective_capabilities().isolated);
    let mut whys: Vec<String> = open.iter().map(|p| format!("{}: cannot isolate a sandbox from its account", p.name)).collect();
    // A provider whose sandbox is not made in time, or cannot run the
    // preflight, gives way to the next: none of the page has gone yet. All
    // of them together have what is left of [`FAILOVER_WITHIN`]: past it,
    // any left are not tried and the check falls back.
    let mut found = None;
    'providers: for (at, provider) in isolated.iter().enumerate() {
        let why = 'tried: {
            if left().is_zero() {
                break 'tried format!("not tried: {}", out_of_time(&timing));
            }
            // Waited for no longer than the failover has left.
            let wait = timing.create_wait.min(left());
            let lease = match make(&exec, provider.clone(), wait).await {
                Ok(lease) => lease,
                Err(Unmade::Failed(why)) => break 'tried why,
                Err(Unmade::Late(_)) if wait < timing.create_wait => break 'tried format!("{} before its sandbox was made (one made later is destroyed)", out_of_time(&timing)),
                Err(Unmade::Late(wait)) => break 'tried format!("no sandbox was made within {} ms (one made later is destroyed)", wait.as_millis()),
            };
            // The lease is destroyed once, here, however its preflight ends
            // (or by its `Drop`, should the check itself be dropped first).
            if left().is_zero() {
                lease.finish();
                break 'tried format!("{} before its preflight could start", out_of_time(&timing));
            }
            match preflight(&exec, &lease, &pre_sentinel, &timing, left()).await {
                Ok(launch) => {
                    found = Some((lease, launch));
                    break 'providers;
                }
                Err(why) => {
                    lease.finish();
                    why
                }
            }
        };
        if let Some(next) = isolated.get(at + 1).filter(|_| !left().is_zero()) {
            eprintln!("pill-hub: the smoke check could not use {}, so {} is tried: {why}", provider.name, next.name);
        }
        whys.push(format!("{}: {why}", provider.name));
    }
    let Some((lease, launch)) = found else { return Err(format!("no isolated sandbox could run the smoke check: {}", whys.join("; "))) };
    let (provider, sandbox) = (lease.provider.clone(), lease.sandbox.clone().unwrap_or_default());
    let name = provider.name.clone();

    // The page: from here every way out is a verdict, never a fallback.
    let stdin = serde_json::to_vec(&driver_input(&doc, &sentinel, &hello, &launch, &widths, &timing)).map_err(|err| err.to_string());
    let views = match stdin {
        Err(why) => refused(&widths, &format!("the smoke check could not send the page ({why}): publish again")),
        Ok(stdin) => match tokio::time::timeout(timing.exec_within + ANSWER_GRACE, exec.clone().exec(provider, sandbox, driver_argv(), stdin, timing.exec_within)).await {
            Ok(Ok(ran)) => read_check(&ran, &sentinel, &widths, &name),
            Ok(Err(why)) if why.contains("did not answer within") => refused(&widths, DID_NOT_FINISH),
            Ok(Err(why)) => refused(&widths, &format!("{name} failed while the page ran ({}): publish again", clip(&tail(&why)))),
            Err(_) => refused(&widths, DID_NOT_FINISH),
        },
    };
    lease.finish();
    Ok(views)
}

/// The smoke check this hub publishes with: in an isolated sandbox of the
/// workspace's heavy-job providers, falling back to the static check where
/// none can run it. Sandboxes an earlier run of the hub left are destroyed
/// now, and any whose destroy fails is tried again every few minutes.
pub fn default_smoke(record: Record, keys: Arc<Keys>, data: &Path) -> Arc<dyn SmokeCheck> {
    default_smoke_with_sandboxes(record, Arc::new(Sandboxes::new(keys)), data)
}

/// As [`default_smoke`], through the hub's own `sandboxes`.
pub fn default_smoke_with_sandboxes(record: Record, sandboxes: Arc<Sandboxes>, data: &Path) -> Arc<dyn SmokeCheck> {
    Arc::new(sweeping_smoke(SandboxExec::with_sandboxes(record, sandboxes, data)))
}

/// The smoke check over `exec`, its sweep set going where a runtime runs.
fn sweeping_smoke(exec: Arc<SandboxExec>) -> SandboxSmoke {
    let mut smoke = SandboxSmoke::new(exec.clone());
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        // Held weakly between sweeps, besides ending with the check: a
        // check under way holds `exec` past it, the sweep never does.
        let sweeping = Arc::downgrade(&exec);
        let sweep = runtime.spawn(async move {
            let mut only_doomed = false;
            while let Some(exec) = sweeping.upgrade() {
                exec.sweep(only_doomed).await;
                drop(exec);
                only_doomed = true;
                tokio::time::sleep(SWEEP_EVERY).await;
            }
        });
        smoke.sweep = Some(sweep.abort_handle());
    }
    smoke
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    const NONCE: &str = "0123456789abcdef0123456789abcdef";
    const HELLO: &str = "feedfacefeedfacefeedfacefeedface";

    #[test]
    fn inline_scripts_are_stamped_and_nothing_else() {
        let html = concat!(
            "<!-- <script>in a comment</script> -->",
            "<script>a()</script>",
            "<SCRIPT type=\"module\" NONCE=\"theirs\">b()</SCRIPT>",
            "<script src=\"https://x.example/a.js\" nonce='theirs'></script>",
            "<textarea><script>typed</script></textarea>",
            "<title><script>t</script></title>",
            "<style>a::after{content:'<script>'}</style>",
            "<script>var s = '<script>not a tag'; </script>",
            "<p data-x=\"a>b\">ok</p>",
            "a < b",
        );
        let out = stamp_scripts(html, NONCE);
        assert_eq!(
            out,
            concat!(
                "<!-- <script>in a comment</script> -->",
                "<script nonce=\"0123456789abcdef0123456789abcdef\">a()</script>",
                "<script type=\"module\" nonce=\"0123456789abcdef0123456789abcdef\">b()</SCRIPT>",
                "<script src=\"https://x.example/a.js\"></script>",
                "<textarea><script>typed</script></textarea>",
                "<title><script>t</script></title>",
                "<style>a::after{content:'<script>'}</style>",
                "<script nonce=\"0123456789abcdef0123456789abcdef\">var s = '<script>not a tag'; </script>",
                "<p data-x=\"a>b\">ok</p>",
                "a < b",
            )
        );
        assert_eq!(stamp_scripts("<script defer async = yes data-a='1' nonce=x />", NONCE), format!("<script defer async = yes data-a='1' nonce=\"{NONCE}\">"));
        assert_eq!(stamp_scripts("<!-- <script>x()", NONCE), "<!-- <script>x()");
        assert_eq!(stamp_scripts("<script>x(); <script>y()", NONCE), format!("<script nonce=\"{NONCE}\">x(); <script>y()"));
        assert_eq!(stamp_scripts("é<script>ü()</script>ß", NONCE), format!("é<script nonce=\"{NONCE}\">ü()</script>ß"));
    }

    /// Whatever stands before a script that the lint reads as a tag, the
    /// script is stamped, so a page that passes the lint runs. The app's
    /// `stampScripts` is held to the same pages.
    #[test]
    fn a_script_is_stamped_after_any_tag_the_lint_reads_past() {
        for before in ["<p it's>x</p>", "<p data-of=a=\"b>Rows</p>", "<svg><title/></svg>", "<textarea/>", "<p a=b'c>", "<div title=\"<script>\"></div>", "<script-box></script-box>", "<script:x></script:x>", "<title>it's</title>"] {
            assert_eq!(stamp_scripts(&format!("{before}<script>go()</script>"), NONCE), format!("{before}<script nonce=\"{NONCE}\">go()</script>"), "{before}");
        }
        for text in ["<title><script>t</script>", "<p a=\"<script>t</script>"] {
            assert_eq!(stamp_scripts(text, NONCE), text, "{text}");
        }
        // The pages both linters take as good, each script of theirs stamped.
        let fixtures: Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        for case in fixtures["customize_ok"].as_array().unwrap() {
            let html = case["html"].as_str().unwrap();
            let out = stamp_scripts(html, NONCE);
            assert!(out[out.rfind("<script").unwrap()..].starts_with(&format!("<script nonce=\"{NONCE}\">")), "{html}");
        }
    }

    /// The `tags` cases the app is held to as well (its lint, its
    /// `stampScripts`, its `blockOf`): where a name, a comment and a body
    /// end is one reading, the lint's and the stamp's, so a script stamped
    /// here is one whose code the lint read.
    #[test]
    fn the_lint_and_the_stamp_read_the_same_tags() {
        const OPEN: &str = "<script type=\"application/json\" id=\"pill-customize\">";
        let fixtures: Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/sidebar-pages-lint.json")).unwrap();
        let cases = fixtures["tags"].as_array().unwrap();
        assert!(cases.len() > 20);
        for case in cases {
            let (name, html) = (&case["name"], case["html"].as_str().unwrap());
            assert_eq!(stamp_scripts(html, NONCE), case["stamped"].as_str().unwrap().replace("{n}", NONCE), "{name}");
            let evals = crate::sidebar_page_lint::check(html).issues.iter().any(|issue| issue.rule == "eval");
            assert_eq!(evals, case["eval"].as_bool().unwrap(), "{name}: the lint reads the script");
            if let Some(there) = case["block"].as_bool() {
                // The page's last: every one before it is a decoy.
                let at = crate::sidebar_page_lint::customize_text(html).map(|text| text.as_ptr() as usize - html.as_ptr() as usize);
                assert_eq!(at, there.then(|| html.rfind(OPEN).unwrap() + OPEN.len()), "{name}: the settings block");
            }
        }
    }

    /// A page that passes the lint runs as the lint read it: the tag written
    /// has the attributes of the page's own, each with its value, in order,
    /// and ours for its `nonce`. S3's stamp is held to the same pieces
    /// (sidebar-pages-sandbox.test.mjs, "a stamped tag reads as it did").
    #[test]
    fn a_stamped_tag_reads_as_it_did() {
        const PIECES: [&str; 11] = ["=", "/", " ", "a", "src", "nonce", "type=module", "\"", "'", "<", "\u{e9}"];
        /// Each attribute, a value not written read as the empty one it is,
        /// and the page after the tag.
        fn read(html: &str) -> (Vec<(&str, &str)>, &str) {
            let end = tag_end(html, 0);
            let inner = html[..end].strip_suffix('>').unwrap_or(&html[..end]);
            (attributes(&inner["<script".len()..], 0).into_iter().map(|(name, value, _)| (name, value.unwrap_or(""))).collect(), &html[end..])
        }
        let mut tags = vec![String::new()];
        let mut seen = 0;
        for _ in 0..5 {
            for tag in &tags {
                let html = format!("<script {tag}>go()</script>");
                let out = stamp_scripts(&html, NONCE);
                let (mut kept, rest) = read(&html);
                seen += 1;
                // A value left open takes the page's end with it: the parser
                // drops the tag.
                if rest.is_empty() {
                    assert_eq!(out, html);
                    continue;
                }
                kept.retain(|(name, _)| *name != "nonce");
                if !kept.iter().any(|(name, _)| *name == "src") {
                    kept.push(("nonce", NONCE));
                }
                assert_eq!(read(&out), (kept, rest), "{html} was written {out}");
            }
            tags = tags.iter().flat_map(|tag| PIECES.map(|piece| format!("{tag}{piece}"))).collect();
        }
        assert_eq!(seen, 1 + 11 + 11usize.pow(2) + 11usize.pow(3) + 11usize.pow(4));
    }

    /// Our part of the frame's document: everything before the page.
    fn ours() -> String {
        format!(
            "<!doctype html><html lang=\"en\" data-kit=\"2\" data-mode=\"light\"><head><meta charset=\"utf-8\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'unsafe-inline';\">\
<meta http-equiv=\"x-dns-prefetch-control\" content=\"off\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\
<title>Page</title><script nonce=\"{NONCE}\">{}</script></head>",
            csp_for(NONCE),
            boot(HELLO, 2)
        )
    }

    #[test]
    fn the_document_is_built_as_s3_assembles_it_with_no_page_byte_first() {
        assert_eq!(
            csp_for(NONCE),
            "default-src 'none'; script-src 'nonce-0123456789abcdef0123456789abcdef'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none';"
        );
        assert_eq!(CSP_INLINE_ONLY, "script-src 'unsafe-inline';");
        let prefix = ours();
        // Every page, however it opens, comes whole after our `</head>`: its
        // BOM and leading doctype dropped, its scripts stamped.
        for (page, after) in [
            ("<!doctype html><html><head><title>x</title></head><body><script>pill.ready()</script></body></html>", format!("<html><head><title>x</title></head><body><script nonce=\"{NONCE}\">pill.ready()</script></body></html>")),
            // Review 1's repros: a stray quote in a value, and `--!>`. The
            // quote opens nothing, as HTML reads it, so the script after it
            // is one, and stamped: after our policies and bootstrap.
            ("<!doctype html><html lang=en\"><head><script>early()</script>", format!("<html lang=en\"><head><script nonce=\"{NONCE}\">early()</script>")),
            // `--!>` ends a comment, as HTML and the lint read it.
            ("<!doctype html><!-- x --!><script>early()</script>", format!("<!-- x --!><script nonce=\"{NONCE}\">early()</script>")),
            ("\u{feff}  <!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\">\n<p>x</p>", "\n<p>x</p>".to_owned()),
            ("<main class=\"u-page\"></main>", "<main class=\"u-page\"></main>".to_owned()),
            ("\u{feff}<main></main>", "<main></main>".to_owned()),
            // A doctype that does not lead stays the page's: ours already set
            // standards mode.
            ("<html><!doctype html><head></head>", "<html><!doctype html><head></head>".to_owned()),
            ("", String::new()),
        ] {
            let doc = assemble(page, 2, NONCE, HELLO);
            assert_eq!(doc, format!("{prefix}{after}"), "{page}");
        }
        assert!(prefix.contains(&format!("pill:\"{HELLO}\"")));
        assert!(!BOOT.to_ascii_lowercase().contains("</script") && !BOOT.contains("<!--") && !BOOT.to_ascii_lowercase().contains("<script"));
        let (a, b) = (mint().unwrap(), mint().unwrap());
        assert!(a.len() == 32 && a.bytes().all(|c| c.is_ascii_hexdigit()) && a != b);
    }

    #[test]
    fn the_stub_is_shaped_as_s3s_kit() {
        // S3's `window.pill`: the kit's handles, checks and answers (the
        // real-Chromium test runs a page on them).
        for part in [
            "update:function(){},scrollTo:function(){},range:function(){return [0,0];},destroy:function(){}",
            "show:function(){},moveTo:function(){return Prom.resolve(null);},destroy:function(){}",
            "return {update:function(next){check(typed(next));},select:function(){},destroy:function(){}}",
            "MAX_SERIES=3",
            "at most \"+MAX_SERIES+\" series",
            "state:\"never-ran\"",
            "value:null,entry_rev:0",
            "ce.define(\"pill-icon\",PillIcon)",
            "MessagePort.prototype.postMessage.bind(port)",
            "doc.createElement.bind(doc)",
            "listen(win,\"pagehide\",leave,true)",
            "listen(win,\"beforeunload\",leave,true)",
            // S3's `<html>` marks for the width the frame runs at.
            "root.setAttribute(\"data-frame\",win.innerWidth<=600?\"phone\":\"desk\")",
            "root.setAttribute(\"data-pointer\",typeof win.matchMedia===\"function\"&&win.matchMedia(\"(pointer: coarse)\").matches?\"coarse\":\"fine\")",
        ] {
            assert!(BOOT.contains(part), "{part}");
        }
        // Every icon the app's frame draws: the pages' 27, then the kit's 54.
        let icons: Vec<&str> = pill_proto::SIDEBAR_PAGE_ICONS.iter().chain(pill_proto::SIDEBAR_PAGE_KIT_ICONS).copied().collect();
        assert_eq!(icons.len(), 81);
        let list = format!("[{}]", icons.iter().map(|i| format!("\"{i}\"")).collect::<Vec<_>>().join(","));
        assert!(BOOT.contains(&format!("var ICONS={list};")));
        assert!(!BOOT.contains(".call(port") && !BOOT.contains(".call(doc"), "nothing the page can replace is called through");
        let doc = assemble("<main></main>", 2, NONCE, HELLO);
        assert!(doc.starts_with("<!doctype html><html lang=\"en\" data-kit=\"2\" data-mode=\"light\"><head>"), "{doc}");
        // `pill.kit` is the one the page is stamped with, as `data-kit`.
        let newer = assemble("<main></main>", 3, NONCE, HELLO);
        assert!(newer.starts_with("<!doctype html><html lang=\"en\" data-kit=\"3\" data-mode=\"light\"><head>"), "{newer}");
        assert!(BOOT.contains("var pill=freeze({kit:KIT,") && doc.contains("var KIT=2;") && newer.contains("var KIT=3;"));
        for doc in [&doc, &newer] {
            assert!(!doc.contains("%KIT%") && !doc.contains("%ICONS%") && !doc.contains("%HELLO%") && !doc.contains("%COLLECTIONS%"));
        }
    }

    /// The storage the smoke frame gives a page is S5a's (`frame.ts`): the
    /// same globals, defined the same way, the same key rule, quotas, costs
    /// and throws. Read from the app's own source, so the two cannot drift
    /// apart unseen; the real-Chromium test runs a page on them.
    #[test]
    fn the_storage_shim_is_s5as() {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/sidebar-pages/frame.ts");
        let frame = std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{}: {err}", at.display()));
        // Each as `frame.ts` writes it, and as the bootstrap does.
        for (ts, boot) in [
            ("throw new TypeErr(\"pill: a localStorage key is 1 to 120 characters, none a control character\")", "throw new TypeErr(\"pill: a localStorage key is 1 to 120 characters, none a control character\")"),
            ("throw quota(\"pill: one localStorage value holds at most 64 KiB\")", "throw quota(\"pill: one localStorage value holds at most 64 KiB\")"),
            ("throw quota(\"pill: localStorage holds at most 500 keys\")", "throw quota(\"pill: localStorage holds at most 500 keys\")"),
            ("throw quota(\"pill: localStorage holds at most 256 KiB, keys and values together\")", "throw quota(\"pill: localStorage holds at most 256 KiB, keys and values together\")"),
            ("if (utf8(stringify(v)) > 65536)", "if(utf8(stringify(v))>65536)"),
            ("if (had === null && rapply(mSize, data, []) >= 500)", "if(had===null&&rapply(mSize,data,[])>=500)"),
            ("if (used - (had === null ? 0 : cost(k, had)) + c > 262144)", "if(used-(had===null?0:cost(k,had))+c>262144)"),
            ("utf8(\"__ls__:\" + k) + utf8(stringify(v))", "utf8(\"__ls__:\"+k)+utf8(stringify(v))"),
            ("if (k.length < 1 || k.length > 120) return false;", "if(k.length<1||k.length>120)return false;"),
            ("if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) return false;", "if(c<0x20||(c>=0x7f&&c<=0x9f))return false;"),
            ("else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length && (code(s, i + 1) & 0xfc00) === 0xdc00) (n += 4), i++;", "else if(c>=0xd800&&c<=0xdbff&&i+1<s.length&&(code(s,i+1)&0xfc00)===0xdc00){n+=4;i++;}"),
            ("if (DomErr) return new DomErr(why, \"QuotaExceededError\");", "if(DomErr)return new DomErr(why,\"QuotaExceededError\");"),
            ("if (had === v) return;", "if(had===v)return;"),
            ("const i = +(n as number) >>> 0;", "var i=+n>>>0;"),
            ("define(api, Symbol.toStringTag, { __proto__: null, value: \"Storage\", configurable: true }", "define(api,tag,{__proto__:null,value:\"Storage\",configurable:true})"),
            ("define(api, \"length\", { __proto__: null, get: () => rapply(mSize, data, []), configurable: true }", "define(api,\"length\",{__proto__:null,get:function(){return rapply(mSize,data,[]);},configurable:true})"),
            ("!rhas(target, p) && (rapply(mHas, data, [p]) as boolean)", "!rhas(target,p)&&rapply(mHas,data,[p])"),
            ("if (typeof p !== \"string\" || !isData(d) || d.configurable === false) return false;", "if(typeof p!==\"string\"||!isData(d)||d.configurable===false)return false;"),
            ("setPrototypeOf: () => false,", "setPrototypeOf:function(){return false;}"),
            ("preventExtensions: () => false,", "preventExtensions:function(){return false;}"),
            ("[[\"localStorage\", local.area], [\"sessionStorage\", session.area]]", "[[\"localStorage\",makeStorage(new Table())],[\"sessionStorage\",makeStorage(new Table())]]"),
            ("{ __proto__: null, value: area, writable: false, configurable: false, enumerable: true }", "{__proto__:null,value:areas[ai][1],writable:false,configurable:false,enumerable:true}"),
        ] {
            assert!(frame.contains(ts), "frame.ts no longer says: {ts}");
            assert!(BOOT.contains(boot), "the smoke bootstrap does not say: {boot}");
        }
        for name in ["getItem", "setItem", "removeItem", "clear", "key"] {
            assert!(frame.contains(&format!("method(\"{name}\"")) && BOOT.contains(&format!("method(\"{name}\"")), "{name}");
        }
        for trap in ["get", "set", "has", "deleteProperty", "ownKeys", "getOwnPropertyDescriptor", "defineProperty", "setPrototypeOf", "preventExtensions"] {
            assert!(frame.contains(&format!("\n      {trap}: ")) && BOOT.contains(&format!("\n{trap}:function(")), "{trap}");
        }
        // Built-ins taken before the page runs, and nothing called through.
        for taken in ["rapply=R.apply", "mSize=rdesc(MP,\"size\").get", "itNext=Object.getPrototypeOf(rapply(mKeys,new Table(),[])).next", "new Prox(target,{__proto__:null,"] {
            assert!(BOOT.contains(taken), "{taken}");
        }
        // S3 marks `<html>` with the same four. Its `lang` follows the app's; a check always runs in English.
        let sandbox = std::fs::read_to_string(at.with_file_name("sandbox.ts")).unwrap();
        assert!(sandbox.contains("<html lang=\"${htmlLangFor(activeLocale())}\" data-kit=\"${kit}\" data-mode=\"${theme.mode}\" data-frame=\"${theme.frame}\" data-pointer=\"${theme.pointer}\">"));
        let types = std::fs::read_to_string(at.with_file_name("types.ts")).unwrap();
        assert!(types.contains(&format!("export const KIT_VERSION = {KIT};")), "the kit version is S3's");
    }

    /// How many arguments `frame.ts` forwards for `call`: the most its
    /// `call("<call>", [...])` array (or either of a ternary's) holds.
    fn forwarded(frame: &str, call: &str) -> usize {
        let open = format!("call(\"{call}\", ");
        let from = frame.find(&open).unwrap_or_else(|| panic!("frame.ts calls {call}")) + open.len();
        let line = &frame[from..from + frame[from..].find('\n').unwrap()];
        let mut most = 0;
        let (mut depth, mut count, mut inside) = (0usize, 0usize, false);
        for c in line.chars() {
            match c {
                '[' if depth == 0 => (depth, count, inside) = (1, 0, false),
                '[' | '(' | '{' => depth += 1,
                ']' if depth == 1 => {
                    most = most.max(count + usize::from(inside));
                    depth = 0;
                }
                ']' | ')' | '}' => depth = depth.saturating_sub(1),
                ',' if depth == 1 => {
                    count += 1;
                    inside = false;
                }
                c if depth == 1 && !c.is_whitespace() => inside = true,
                _ => {}
            }
        }
        most
    }

    /// The stub's `window.pill` is S3's whole SDK, checked as S3 checks it:
    /// every call the bridge answers (`types.ts` `CALLS`) is a checked call
    /// here, every feed (`FEEDS`) throws `frame.ts`'s own `TypeError`
    /// without a callback, and the bridge's refusals are said the bridge's
    /// way. `client/app/test/sidebar-views-sdk-parity.test.mjs` runs both on
    /// the same calls; this sees them drift apart where no Node runs.
    #[test]
    fn the_stub_checks_every_call_as_s3s_bridge_does() {
        let frame = s5a_frame();
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/sidebar-pages");
        let types = std::fs::read_to_string(at.join("types.ts")).unwrap();
        let bridge = std::fs::read_to_string(at.join("bridge.ts")).unwrap();
        let list = |name: &str| -> Vec<String> {
            let from = types.find(&format!("export const {name} = [")).unwrap_or_else(|| panic!("{name}"));
            let body = &types[from..from + types[from..].find("] as const;").unwrap()];
            body.split('"').skip(1).step_by(2).map(str::to_owned).collect()
        };
        let calls = list("CALLS");
        assert!(calls.contains(&"clipboard.write".to_owned()) && calls.len() >= 23, "{calls:?}");
        for call in &calls {
            assert!(bridge.contains(&format!("case \"{call}\"")), "bridge.ts answers {call}");
            match call.as_str() {
                // A contract call never rejects (`frame.ts` answers `invalid`
                // itself), and a route read checks nothing.
                "contract.call" => assert!(BOOT.contains("contract:freeze({call:function(slot,op,input,opts){return Prom.resolve(freeze(contractOk(slot,op,input,opts)?{ok:false,code:\"unavailable\"}:{ok:false,code:\"invalid\"}));}")),
                "route.get" => assert!(BOOT.contains("route:freeze({get:gives(function(){return {};})")),
                "toast" => assert!(BOOT.contains("var toast=checked(\"toast\",2,")),
                "actions.cached" => assert!(BOOT.contains("cached:checked(\"actions.cached\",1,datasetOf)")),
                call => {
                    // Looking at what `frame.ts` forwards alone: its arity.
                    let n = forwarded(&frame, call);
                    assert!(BOOT.contains(&format!("checked(\"{call}\",{n},function(a,bad){{")), "the stub checks {call}'s {n} arguments");
                }
            }
        }
        assert!(BOOT.contains("var checked=function(m,n,f){return function(){var a=from(arguments);if(a.length>n)a.length=n;"));
        // The bridge's refusal, as the frame hears it: `pill.<call>: expected
        // <what>`, its code `bad_args`.
        assert!(bridge.contains("throw new Refusal(\"bad_args\", `expected ${what}`)") && bridge.contains("message: `pill.${m}: ${err.message}`"));
        assert!(BOOT.contains("var e=new Err(\"pill.\"+m+\": expected \"+what);define(e,\"code\",{__proto__:null,value:\"bad_args\",enumerable:true});throw e;"));
        // What the port cannot clone is refused first, in the frame's words.
        assert!(frame.contains("no(new Err(`pill: ${m} takes plain data (${cut(err, 200)})`));"));
        assert!(BOOT.contains("if(clone){try{clone(a);}catch(e){throw new Err(\"pill: \"+m+\" takes plain data (\"+plain(e)+\")\");}}"));
        assert!(BOOT.contains("var clone=typeof win.structuredClone===\"function\"?win.structuredClone.bind(win):null;"));
        // Feeds: `frame.ts`'s own throw, for each of them.
        assert!(frame.contains("if (typeof cb !== \"function\") throw new TypeErr(`pill: ${m}.subscribe needs a callback`);"));
        assert!(BOOT.contains("var follow=function(m,a,cb,why){if(typeof cb!==\"function\")throw new TypeErr(\"pill: \"+m+\".subscribe needs a callback\");if(clone)clone(a);"));
        // What the port cannot clone of a feed's arguments throws as `send` does.
        assert!(frame.contains("feeds.set(id, cb as (v: unknown) => void);\n    send({ t: \"sub\", id, m, a });"));
        assert!(frame.contains("throw new TypeErr(\"pill: contract.subscribe needs a callback\")") && BOOT.contains("throw new TypeErr(\"pill: contract.subscribe needs a callback\")"));
        for feed in list("FEEDS") {
            assert!(bridge.contains(&format!("case \"{feed}\"")), "bridge.ts follows {feed}");
            assert!(BOOT.contains(&format!("follow(\"{feed}\",")), "the stub's {feed}.subscribe checks its callback and arguments");
            // Each tells its refusals; a route's takes no argument to refuse.
            assert_eq!(BOOT.contains(&format!("refused(\"{feed}.subscribe\",")), feed != "route", "the stub's {feed}.subscribe tells its refusals");
        }
        // `pill.data` reads the app host's collections alone: a list
        // rejects, a feed is told, in `viewHost.ts`'s words and by its code.
        let host = std::fs::read_to_string(at.join("../views/viewHost.ts")).unwrap();
        assert!(host.contains("if (!COLLECTIONS.includes(collection)) throw new QueryRefused(`pill.data reads ${COLLECTIONS.join(\", \")}`);"));
        assert!(host.contains("class QueryRefused extends Error {\n  readonly code = \"bad_args\";\n}"));
        assert!(BOOT.contains("if(COLLECTIONS.indexOf(a[0])<0){var e=new Err(\"pill.data reads \"+COLLECTIONS.join(\", \"));define(e,\"code\",{__proto__:null,value:\"bad_args\",enumerable:true});throw e;}"));
        // As many feeds at once as the bridge holds, looked at before what
        // one is given, and refused in its words.
        for (ts, source, name) in [("export const MAX_FEEDS = ", &bridge, "MAX_FEEDS"), ("export const CONTRACT_FEEDS_MOST = ", &types, "CONTRACT_FEEDS_MOST")] {
            let (_, after) = source.split_once(ts).unwrap_or_else(|| panic!("{name}"));
            let most = after.split_once(';').unwrap().0;
            assert!(BOOT.contains(&format!("{name}={most},")), "the stub's {name} is {most}");
        }
        assert!(bridge.contains("`a page holds at most ${MAX_FEEDS} subscriptions`") && BOOT.contains("\"a page holds at most \"+MAX_FEEDS+\" subscriptions\""));
        assert!(bridge.contains("`a page follows at most ${CONTRACT_FEEDS_MOST} contract slots`") && BOOT.contains("\"a page follows at most \"+CONTRACT_FEEDS_MOST+\" contract slots\""));
        // Only what the bridge itself refuses of a feed fails the check.
        assert!(BOOT.contains("f(function(what){wrong=true;bad(what);});return null;") && BOOT.contains("if(why.wrong)send("));
        assert!(boot("ab", KIT).contains(&format!("var COLLECTIONS={};", serde_json::to_string(&crate::sidebar_page_bridge::allowed_record_collection_names()).unwrap())));
        // The forgiving forms, as both take them.
        for (ts, boot) in [
            ("if (typeof a === \"string\" && a.length > 0 && typeof b === \"function\") {", "var keyed=typeof a===\"string\"&&a.length>0&&typeof b===\"function\";"),
            ("typeof query === \"function\" ? follow(\"data\", [collection, {}], query)", "var a=[collection,typeof q===\"function\"||none(q)?{}:q];return follow(\"data\",a,typeof q===\"function\"?q:cb,"),
            ("only(a[0], [\"items\", \"anchor\"], \"{ items }\")", "only(given,[\"items\",\"anchor\"],\"{ items }\",bad)"),
            ("const label = o.confirm === undefined ? o.confirmLabel : o.confirm;", "var label=o.confirm===undefined?o.confirmLabel:o.confirm;"),
        ] {
            assert!(frame.contains(ts) || bridge.contains(ts), "the app no longer says: {ts}");
            assert!(BOOT.contains(boot), "the stub does not say: {boot}");
        }
        assert!(frame.contains("clipboard: freeze({ write: (text: unknown) => call(\"clipboard.write\", [text]) })"));
        for surface in ["auth:freeze({status:", "contract:freeze({call:", "clipboard:freeze({write:", "badge:freeze({set:", "clear:checked(\"badge.clear\",0,", "subscribe:function(p,opts,cb){var given=typeof opts===\"function\",a=given||opts===undefined?[p]:[p,opts];return follow(\"auth\",a,given?opts:cb,"] {
            assert!(BOOT.contains(surface), "{surface}");
        }
        // A rule between a menu's groups is kit 3's, and is no item.
        assert!(BOOT.contains("if(KIT>=3&&it===\"-\")return;") && BOOT.contains("if(!some)bad(\"a menu with an item to choose\");"));
        // An element for its anchor is sent as its box, as the frame sends it,
        // from a page of kit 3 alone; and a badge takes a row's icons alone.
        assert!(frame.contains("menu: (items: unknown) => call(\"menu\", [anchored(items)]),") && BOOT.contains("menu:function(items){return menu(anchored(items));},"));
        assert!(frame.contains("return r.width > 0 && r.height > 0 ? { ...rest, anchor: { x: r.left, y: r.top, w: r.width, h: r.height } } : rest;"));
        assert!(BOOT.contains("return r.width>0&&r.height>0?{...rest,anchor:{x:r.left,y:r.top,w:r.width,h:r.height}}:rest;"));
        assert!(bridge.contains("bad(`\\`icon\\` as one of the ${ICON_NAMES.length} sidebar icons (${ICON_NAMES.join(\", \")})`)"));
        assert!(BOOT.contains("bad(\"`icon` as one of the \"+ROW.length+\" sidebar icons (\"+ROW.join(\", \")+\")\")"));
        // No call answers without looking at what it was given.
        assert!(!BOOT.contains("var nil=") && !BOOT.contains("var sub=function(){return function(){};}"));
    }

    // ------------------------------------- the storage shim, body by body

    /// Where the group closing at `close` (a `)`) opens.
    fn opening(s: &str, close: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (at, c) in s[..=close].char_indices().rev() {
            match c {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// `src` without TypeScript's ` as T` casts: a group that only held the
    /// cast (`(x as T)`, not a call's `f(x as T)`) loses its parentheses too.
    fn uncast(src: &str, ty: &str) -> String {
        let pat = format!(" as {ty}");
        let mut s = src.to_owned();
        let mut from = 0;
        while let Some(at) = s[from..].find(&pat).map(|at| from + at) {
            let end = at + pat.len();
            if s[end..].starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                from = end;
                continue;
            }
            if s[end..].starts_with(')') {
                if let Some(open) = opening(&s, end) {
                    let call = s[..open].trim_end().ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | ')' | ']'));
                    if !call {
                        s = format!("{}{}{}", &s[..open], &s[open + 1..at], &s[end + 1..]);
                        from = open;
                        continue;
                    }
                }
            }
            s.replace_range(at..end, "");
            from = at;
        }
        s
    }

    /// Where the text from `from` stops: at the first of `stop` outside any
    /// group or string.
    fn balanced(s: &str, from: usize, stop: char) -> usize {
        let (mut depth, mut quote) = (0i32, None::<char>);
        let mut escaped = false;
        for (at, c) in s[from..].char_indices() {
            if let Some(q) = quote {
                match c {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    _ if c == q => quote = None,
                    _ => {}
                }
                continue;
            }
            match c {
                '"' | '\'' | '`' => quote = Some(c),
                _ if c == stop && depth == 0 => return from + at,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
        }
        panic!("unbalanced from {from}: {}", &s[from..from.saturating_add(80).min(s.len())]);
    }

    /// The one unit `src` holds after `marker` (exactly once), up to `stop`.
    fn unit_after<'a>(src: &'a str, marker: &str, stop: char) -> &'a str {
        assert_eq!(src.matches(marker).count(), 1, "{marker}");
        let from = src.find(marker).unwrap() + marker.len();
        src[from..balanced(src, from, stop)].trim()
    }

    /// The tokens of a function the way both write it: types, casts and
    /// `frame.ts`'s sync to the app (`onOp`, which a check has no app to
    /// send to) dropped, `function (..) { .. }` and `(..) => ..` read as one,
    /// and `const`/`let`/`var` as one. Every bracket, operator, name and
    /// string is kept, so any change to what it does shows.
    fn canon(unit: &str, ts: bool) -> Vec<String> {
        let mut s = unit.to_owned();
        if ts {
            while let Some(at) = s.find("if (onOp) onOp(") {
                let close = balanced(&s, at + "if (onOp) onOp(".len(), ')');
                let end = if s[close + 1..].starts_with(';') { close + 2 } else { close + 1 };
                s.replace_range(at..end, "");
            }
            s = s.replace("): p is string =>", ") =>");
            for ty in [": (string | symbol)[]", ": string | symbol", ": PropertyDescriptor", ": object", ": unknown", ": string"] {
                s = s.replace(&format!("{ty},"), ",").replace(&format!("{ty})"), ")").replace(&format!("{ty} ="), " =");
            }
            for ty in ["string | symbol", "PropertyDescriptor", "boolean", "string", "number"] {
                s = uncast(&s, ty);
            }
        }
        const OPS: [&str; 26] = ["===", "!==", ">>>", "=>", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "?", ":", "=", "!", "<", ">", "+", "-", "*", "/", "&", "|"];
        let mut tokens: Vec<String> = Vec::new();
        let b = s.as_bytes();
        let mut i = 0;
        while i < s.len() {
            let c = b[i] as char;
            if c.is_whitespace() {
                i += 1;
            } else if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
                let end = s[i..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$')).map_or(s.len(), |at| i + at);
                tokens.push(s[i..end].to_owned());
                i = end;
            } else if c == '"' || c == '\'' {
                let mut end = i + 1;
                while end < s.len() && b[end] as char != c {
                    end += if b[end] == b'\\' { 2 } else { 1 };
                }
                tokens.push(s[i..=end].to_owned());
                i = end + 1;
            } else if let Some(op) = OPS.iter().find(|op| s[i..].starts_with(**op)) {
                tokens.push((*op).to_owned());
                i += op.len();
            } else {
                let len = s[i..].chars().next().unwrap().len_utf8();
                tokens.push(s[i..i + len].to_owned());
                i += len;
            }
        }
        for t in tokens.iter_mut() {
            if t == "const" || t == "let" {
                *t = "var".into();
            }
        }
        if tokens.first().is_some_and(|t| t == "function") {
            tokens.remove(0);
        }
        // The parameters, then the body: `=> expr` is `{ return expr; }`.
        let close = {
            let mut depth = 0;
            tokens.iter().position(|t| {
                depth += i32::from(t == "(") - i32::from(t == ")");
                depth == 0
            })
        }
        .unwrap_or_else(|| panic!("no parameters: {unit}"));
        if tokens.get(close + 1).is_some_and(|t| t == "=>") {
            tokens.remove(close + 1);
            if tokens.get(close + 1).is_some_and(|t| t != "{") {
                let mut body: Vec<String> = tokens.split_off(close + 1);
                let wrapped = body.first().is_some_and(|t| t == "(") && {
                    let mut depth = 0;
                    body.iter().position(|t| {
                        depth += i32::from(t == "(") - i32::from(t == ")");
                        depth == 0
                    }) == Some(body.len() - 1)
                };
                if wrapped {
                    body = body[1..body.len() - 1].to_vec();
                }
                tokens.push("{".into());
                tokens.push("return".into());
                tokens.extend(body);
                tokens.push(";".into());
                tokens.push("}".into());
            }
        }
        assert!(!tokens.iter().any(|t| t == "=>" || t == "function" || t == "as"), "a shape the comparison does not read: {unit} -> {tokens:?}");
        tokens
    }

    /// Each unit of the storage shim, by name, as `frame.ts` writes it and
    /// as the bootstrap does: every Proxy trap, every method (`setItem` and
    /// `removeItem` by their own `const`), and the helpers they lean on.
    fn storage_units(frame: &str) -> Vec<(String, String, String)> {
        let mut units = Vec::new();
        for name in ["setItem", "removeItem", "seen", "isData", "cost", "okKey", "quota"] {
            units.push((name.to_owned(), unit_after(frame, &format!("const {name} = "), ';').to_owned(), unit_after(BOOT, &format!("var {name}="), ';').to_owned()));
        }
        for name in ["getItem", "clear", "key"] {
            units.push((name.to_owned(), unit_after(frame, &format!("method(\"{name}\", "), ')').to_owned(), unit_after(BOOT, &format!("method(\"{name}\","), ')').to_owned()));
        }
        for (name, via) in [("setItem", "setItem"), ("removeItem", "removeItem")] {
            assert!(frame.contains(&format!("method(\"{name}\", {via});")) && BOOT.contains(&format!("method(\"{name}\",{via});")), "{name}");
        }
        // The handler: trap by trap, in the same order on both sides.
        let ts = &frame[frame.find("const handler = {").unwrap()..frame.find("} as unknown as ProxyHandler<object>;").unwrap()];
        let mut ts_traps: Vec<(String, String)> = Vec::new();
        for line in ts.lines().skip(1) {
            let name_len = line.strip_prefix("      ").filter(|l| !l.starts_with(' ')).map(|l| l.find(": ").unwrap_or(0)).unwrap_or(0);
            if name_len > 0 {
                ts_traps.push((line[6..6 + name_len].to_owned(), line[6 + name_len + 2..].to_owned()));
            } else if let Some(last) = ts_traps.last_mut() {
                last.1.push('\n');
                last.1.push_str(line);
            }
        }
        ts_traps.retain(|(name, _)| name != "__proto__");
        let open = "return new Prox(target,{__proto__:null,\n";
        let from = BOOT.find(open).unwrap() + open.len();
        let boot = &BOOT[from..from + BOOT[from..].find("});};").unwrap()];
        let boot_traps: Vec<(String, String)> = boot.lines().map(|l| l.split_once(':').map(|(n, u)| (n.to_owned(), u.to_owned())).unwrap()).collect();
        let names = |traps: &[(String, String)]| traps.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        assert_eq!(names(&ts_traps), names(&boot_traps), "the same traps, in the same order");
        assert_eq!(names(&ts_traps), ["get", "set", "has", "deleteProperty", "ownKeys", "getOwnPropertyDescriptor", "defineProperty", "setPrototypeOf", "preventExtensions"]);
        for ((name, ts), (_, boot)) in ts_traps.into_iter().zip(boot_traps) {
            units.push((name, ts.trim().trim_end_matches(',').to_owned(), boot.trim().trim_end_matches(',').to_owned()));
        }
        units
    }

    fn s5a_frame() -> String {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/sidebar-pages/frame.ts");
        std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{}: {err}", at.display()))
    }

    /// Every trap's and method's body is `frame.ts`'s, expression by
    /// expression (not only its name), so `--lib` sees the two drift apart
    /// even where no browser runs the real-Chromium tests.
    #[test]
    fn the_storage_shims_bodies_are_s5as() {
        let frame = s5a_frame();
        let units = storage_units(&frame);
        assert_eq!(units.len(), 7 + 3 + 9);
        for (name, ts, boot) in &units {
            assert_eq!(canon(ts, true), canon(boot, false), "{name} drifted from frame.ts:\n  frame.ts: {ts}\n  smoke:    {boot}");
        }
        // The comparison reads what each does, and is not blind: a pinned
        // trap, and a body changed in either direction, show.
        let get = &units.iter().find(|(n, ..)| n == "get").unwrap().2;
        assert_eq!(canon(get, false).join(" "), "( t , p , r ) { return seen ( p ) ? rapply ( mGet , data , [ p ] ) : rget ( t , p , r ) ; }");
        let has = &units.iter().find(|(n, ..)| n == "has").unwrap().1;
        assert_eq!(canon(has, true).join(" "), "( t , p ) { return rhas ( t , p ) || ( typeof p === \"string\" && rapply ( mHas , data , [ p ] ) ) ; }");
        for (from, to) in [
            ("rapply(mGet, data, [p]) : rget(t, p, r)", "rapply(mHas, data, [p]) : rget(t, p, r)"),
            ("if (c < 0x20 || (c >= 0x7f && c <= 0x9f)) return false;", "if (c < 0x20 || c >= 0x7f && c <= 0x9f) return false;"),
            ("      rapply(mClear, data, []);\n      used = 0;", "      rapply(mClear, data, []);"),
            ("if (!seen(p)) return rdel(t, p);", "if (!seen(p)) return rdel(t, p, r);"),
            ("const i = +(n as number) >>> 0;", "const i = +(n as number) >> 0;"),
        ] {
            assert_eq!(frame.matches(from).count(), 1, "{from}");
            let drifted = frame.replace(from, to);
            assert!(storage_units(&drifted).iter().any(|(_, ts, boot)| canon(ts, true) != canon(boot, false)), "not seen: {from} -> {to}");
        }
    }

    fn views_of(widths: &[u32]) -> Value {
        json!({ "views": widths.iter().map(|w| json!({ "width": w, "ready": true, "errors": [] })).collect::<Vec<_>>() })
    }

    fn fence(sentinel: &str, report: &Value) -> String {
        format!("\n<<<PILL_SMOKE:{sentinel}\n{report}\n{sentinel}:PILL_SMOKE>>>\n")
    }

    fn ran(code: i32, stdout: &str) -> Ran {
        (Some(code), stdout.to_owned(), String::new())
    }

    #[test]
    fn only_the_drivers_own_report_is_read() {
        let s = "abcdefabcdefabcdefabcdefabcdef01";
        let widths = [390, 1280];
        let check = |r: Ran| read_check(&r, s, &widths, "boat.dev");
        assert_eq!(check(ran(0, &fence(s, &views_of(&widths)))), vec![SmokeView { width: 390, ready: true, errors: vec![] }, SmokeView { width: 1280, ready: true, errors: vec![] }]);
        let threw = json!({ "views": [{ "width": 390, "ready": false, "errors": ["Uncaught Error: narrow boom"] }, { "width": 1280, "ready": true, "errors": [] }] });
        assert_eq!(check(ran(0, &fence(s, &threw)))[0].errors, vec!["Uncaught Error: narrow boom".to_owned()]);

        let closed = |out: Vec<SmokeView>, why: &str| {
            assert_eq!(out.len(), 2);
            assert!(out.iter().all(|v| !v.ready && v.errors == vec![why.to_owned()]), "{out:?}");
        };
        closed(check(ran(0, "")), REPORT_MISSING);
        closed(check(ran(1, &fence("00000000000000000000000000000000", &views_of(&widths)))), REPORT_MISSING);
        closed(check(ran(0, "<pre id=\"pill-smoke-report\">{\"views\":[]}</pre>")), REPORT_MISSING);
        let whole = fence(s, &views_of(&widths));
        closed(check(ran(0, &whole[..whole.len() - 10])), REPORT_TAMPERED);
        closed(check(ran(0, &format!("{whole}{whole}"))), REPORT_TAMPERED);
        closed(check(ran(0, &format!("<<<PILL_SMOKE:{s}\n{{not json\n{s}:PILL_SMOKE>>>"))), REPORT_TAMPERED);
        closed(check(ran(0, &fence(s, &views_of(&[1280])))), REPORT_TAMPERED);
        closed(check(ran(0, &fence(s, &views_of(&[390, 1280, 800])))), REPORT_TAMPERED);
        closed(check(ran(0, &fence(s, &views_of(&[390, 390])))), REPORT_TAMPERED);
        closed(check(ran(0, &fence(s, &json!({ "views": [{ "width": 390, "ready": "yes", "errors": [] }, { "width": 1280, "ready": true, "errors": [] }] })))), REPORT_TAMPERED);
        closed(check(ran(0, &fence(s, &json!({ "views": [{ "width": 390, "ready": true, "errors": [1] }, { "width": 1280, "ready": true, "errors": [] }] })))), REPORT_TAMPERED);
        closed(check(ran(0, &format!("{whole}\n{s}:PILL_SMOKE>>>"))), REPORT_TAMPERED);
        // Once the page was sent, nothing is infra: refused, never `Err`.
        assert!(check(ran(SETUP_FAILED, "")).iter().all(|v| !v.ready && v.errors[0].contains("could not run the smoke check: publish again")));
        assert!(check(ran(0, &fence(s, &json!({ "infra": "it exited (1)" })))).iter().all(|v| v.errors[0].contains("could not start Chromium for the page (it exited (1)): publish again")));
        let long = json!({ "views": [{ "width": 390, "ready": true, "errors": vec!["x".repeat(2000); 40] }, { "width": 1280, "ready": true, "errors": [] }] });
        let got = check(ran(0, &fence(s, &long)));
        assert_eq!(got[0].errors.len(), 20);
        assert_eq!(got[0].errors[0].chars().count(), ERROR_CHARS_MOST + 3);
    }

    #[test]
    fn a_providers_own_error_is_told_apart_and_cannot_be_forged() {
        let s = "abcdefabcdefabcdefabcdefabcdef01";
        let widths = [390, 1280];
        let plugin = "{\"error\":{\"code\":\"network\",\"message\":\"boat.dev could not be reached\"}}\n";
        assert_eq!(provider_error(plugin).as_deref(), Some("network: boat.dev could not be reached"));
        let out = read_check(&ran(1, plugin), s, &widths, "boat.dev");
        assert!(out.iter().all(|v| !v.ready && v.errors == vec!["boat.dev failed while the page ran (network: boat.dev could not be reached): publish again".to_owned()]), "{out:?}");
        assert_eq!(read_preflight(&ran(1, plugin), s).unwrap_err(), "the sandbox provider failed (network: boat.dev could not be reached)");
        // What ran in the sandbox prints the fenced report: whatever a page
        // throws (the words of a plugin error included) stays the page's.
        let mimic = json!({ "views": [{ "width": 390, "ready": false, "errors": [plugin.trim()] }, { "width": 1280, "ready": true, "errors": [] }] });
        let out = read_check(&ran(1, &fence(s, &mimic)), s, &widths, "boat.dev");
        assert_eq!(out[0].errors, vec![plugin.trim().to_owned()]);
        assert!(provider_error(&fence(s, &mimic)).is_none());
        assert!(provider_error("").is_none() && provider_error("{\"views\":[]}").is_none() && provider_error("noise {\"error\":{\"code\":\"x\"}}").is_none());
    }

    #[test]
    fn the_preflight_says_which_browser_or_why_none() {
        let s = "abcdefabcdefabcdefabcdefabcdef01";
        let ok = json!({ "ok": true, "bin": "/usr/bin/google-chrome", "headless": "--headless=new", "product": "Chrome/151" });
        assert_eq!(read_preflight(&ran(0, &fence(s, &ok)), s).unwrap(), Launch { bin: "/usr/bin/google-chrome".into(), headless: "--headless=new".into(), netns: false });
        assert!(read_preflight(&(Some(SETUP_FAILED), String::new(), "pill-smoke: the sandbox has no node\n".into()), s).unwrap_err().contains("no node"));
        assert!(read_preflight(&ran(0, &fence(s, &json!({ "infra": "no Chromium in the sandbox" }))), s).unwrap_err().contains("no Chromium"));
        assert!(read_preflight(&ran(0, ""), s).is_err());
        for bad in [json!({ "ok": true, "bin": "chrome", "headless": "--headless" }), json!({ "ok": true, "bin": "/c", "headless": "--remote-debugging-port=9" }), json!({ "bin": "/c", "headless": "--headless" })] {
            assert!(read_preflight(&ran(0, &fence(s, &bad)), s).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_browser_is_kept_off_udp_by_its_namespace_or_by_being_full_chrome() {
        let s = "abcdefabcdefabcdefabcdefabcdef01";
        let said = |netns: Option<bool>, product: Option<&str>| {
            let mut report = json!({ "ok": true, "bin": "/opt/chrome", "headless": "--headless=new" });
            if let Some(netns) = netns {
                report["netns"] = json!(netns);
            }
            if let Some(product) = product {
                report["product"] = json!(product);
            }
            read_preflight(&ran(0, &fence(s, &report)), s)
        };
        let launch = |netns: bool| Launch { bin: "/opt/chrome".into(), headless: "--headless=new".into(), netns };
        // What each says to `Browser.getVersion`, as read on boat.dev.
        let (chrome, testing, shell) = ("Chrome/151.0.7922.108", "Chrome/160.0.8195.19", "HeadlessChrome/160.0.8195.19");
        // (a) In a namespace: any browser, the shell included.
        for product in [Some(shell), Some(chrome), Some(""), None] {
            assert_eq!(said(Some(true), product), Ok(launch(true)), "{product:?}");
        }
        // (b) No namespace, full Chrome: its profile's policy shuts UDP.
        for product in [chrome, testing] {
            assert_eq!(said(Some(false), Some(product)), Ok(launch(false)), "{product}");
            assert_eq!(said(None, Some(product)), Ok(launch(false)), "{product}");
        }
        // (c) No namespace and the shell, or a browser that says nothing or
        // anything else: refused, so the next provider is tried.
        for (netns, product) in [
            (Some(false), Some(shell)),
            (None, Some(shell)),
            (Some(false), Some("")),
            (Some(false), None),
            (Some(false), Some("Chrome/")),
            (Some(false), Some("Chromium/151.0")),
            (Some(false), Some("chrome/151")),
        ] {
            let why = said(netns, product).unwrap_err();
            assert!(why.contains("could not be kept off UDP"), "{netns:?} {product:?}: {why}");
        }
        assert!(said(Some(false), Some(shell)).unwrap_err().contains(shell));
        assert!(said(Some(false), None).unwrap_err().contains("a browser that did not say which"));
        assert!(udp_shut(true, "") && udp_shut(false, chrome) && !udp_shut(false, shell));
        assert!(DRIVER.contains("netns: NETNS, product: clip(version.product || \"\")"), "the preflight says both");
    }

    #[test]
    fn the_driver_goes_in_base64_and_the_page_on_stdin() {
        let argv = driver_argv();
        assert_eq!(&argv[..2], &["sh".to_owned(), "-c".to_owned()]);
        assert!(argv[2].contains(&crate::pictures::base64_encode(DRIVER.as_bytes())));
        let launch = Launch { bin: "/usr/bin/google-chrome".into(), headless: "--headless".into(), netns: true };
        let doc = "<p>\"\\\u{1}</p>".repeat(1000);
        let input = driver_input(&doc, "s", "h", &launch, &[390, 1280], &SmokeTiming::default());
        assert_eq!(input["netns"], json!(true), "the page runs as its preflight did");
        assert_eq!(driver_input(&doc, "s", "h", &Launch { netns: false, ..launch.clone() }, &[390], &SmokeTiming::default())["netns"], json!(false));
        // The run with the page never probes for a namespace again.
        assert!(DRIVER.contains("const NETNS = MODE === \"check\" ? input.netns === true : (() => {"), "the page run takes the preflight's namespace");
        assert_eq!(input["doc_b64"], crate::pictures::base64_encode(doc.as_bytes()), "never escaped: its size is the page's");
        assert_eq!(input["widths"], json!([{ "width": 390, "height": 844, "mobile": true }, { "width": 1280, "height": 800, "mobile": false }]));
        assert_eq!((input["per_width_ms"].as_u64(), input["settle_ms"].as_u64()), (Some(5000), Some(500)));
        assert!(preflight_input("s", &SmokeTiming::default()).get("doc_b64").is_none());
        for flag in [
            "--remote-debugging-pipe", "--headless=new", "\"--headless\"", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--disable-background-networking", "--disable-sync",
            "--disable-extensions", "--no-first-run", "--mute-audio", "--host-resolver-rules=MAP * ~NOTFOUND", "--proxy-server=http://0.0.0.0:1", "--proxy-bypass-list=<-loopback>",
            "ip_handling_policy: \"disable_non_proxied_udp\"", "cp.spawn(\"unshare\", [\"-rn\", bin", "--user-data-dir=",
            "Network.setBlockedURLs", "Runtime.exceptionThrown", "allow-scripts allow-forms", "no-referrer", "TOTAL - (Date.now() - started)", "x.t === \"leave\"", "v.closing = true", "owner !== cur || owner.closing",
        ] {
            assert!(DRIVER.contains(flag), "{flag}");
        }
        assert!(!DRIVER.contains("allow-same-origin") && !DRIVER.contains("--remote-debugging-port"));
        // A page's promise is never Chromium's to await: the wait is the driver's own looks, each one bounded.
        assert!(!DRIVER.contains("awaitPromise") && DRIVER.contains("st = await settled(cdp, page, PER);"));
        // Inert since Chrome 151: the profile's policy and the namespace close UDP.
        assert!(!DRIVER.contains("\"--force-webrtc-ip-handling-policy"), "the switch Chromium dropped is not passed");
    }

    #[test]
    fn the_browser_starts_off_every_bus_and_its_one_start_for_the_page_has_the_preflights_time() {
        // Both spawns (in the namespace and out of it) take the one
        // environment: no AT-SPI bridge, no D-Bus bus it can reach.
        assert!(DRIVER.contains("const BROWSER_ENV = Object.assign({}, process.env, { NO_AT_BRIDGE: \"1\", DBUS_SESSION_BUS_ADDRESS: NO_BUS, DBUS_SYSTEM_BUS_ADDRESS: NO_BUS });"));
        assert!(DRIVER.contains("const NO_BUS = \"unix:path=/dev/null\";"));
        assert!(DRIVER.contains("detached: true, env: BROWSER_ENV }"));
        assert!(DRIVER.contains("cp.spawn(\"unshare\", [\"-rn\", bin, ...args], how) : cp.spawn(bin, args, how)"), "with the namespace or without, one environment");
        assert_eq!(DRIVER.matches("cp.spawn(").count(), 2, "no browser is started any other way");
        // The page's one start has as long as each of the preflight's, and
        // after its slowest both widths still have their whole wait.
        let launch = Launch { bin: "/usr/bin/google-chrome".into(), headless: "--headless=new".into(), netns: true };
        let timing = SmokeTiming::default();
        let check = driver_input("<p></p>", "s", "h", &launch, &[390, 1280], &timing);
        let pre = preflight_input("s", &timing);
        assert_eq!((check["launch_ms"].as_u64(), check["launch_budget_ms"].as_u64()), (Some(RELAUNCH_MS), Some(RELAUNCH_MS)), "one try for the page");
        assert_eq!((pre["launch_ms"].as_u64(), pre["launch_budget_ms"].as_u64()), (Some(LAUNCH_MS), Some(LAUNCH_BUDGET_MS)));
        assert!(check["launch_ms"].as_u64() >= pre["launch_ms"].as_u64(), "never less than a preflight start");
        assert_eq!((check["total_ms"].as_u64(), pre["total_ms"].as_u64()), (Some(24_000), Some(24_000)));
        assert!(DRIVER.contains(&format!("TOTAL - PER - {WIDTH_SLACK_MS}) break;")), "the slack the timing assertions count on is the driver's own");
        let total = check["total_ms"].as_u64().unwrap();
        assert!(RELAUNCH_MS + 2 * (check["per_width_ms"].as_u64().unwrap() + check["settle_ms"].as_u64().unwrap()) + WIDTH_SLACK_MS <= total);
        assert!(LAUNCH_BUDGET_MS + LAUNCH_MS <= total, "the preflight's last start ends before its limit");
        assert!(DRIVER_WITHIN * 2 < EXEC_WITHIN, "the driver still ends well before its run is given up on");
    }

    #[test]
    fn a_phone_is_600px_or_less_as_the_app_shell_reads_it() {
        assert_eq!((viewport(390), viewport(1280)), ((390, 844, true), (1280, 800, false)), "the two widths checked");
        assert_eq!(viewport(600), (600, 844, true), "600px is a phone, as `(max-width: 600px)` reads it");
        assert_eq!(viewport(601), (601, 800, false), "601px is a desk");
        assert!(BOOT.contains(&format!("root.setAttribute(\"data-frame\",win.innerWidth<={PHONE_MOST}?\"phone\":\"desk\")")), "the frame's mark agrees");
        let route = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/route.ts")).unwrap();
        assert!(route.contains(&format!("window.matchMedia(\"(max-width: {PHONE_MOST}px)\")")), "the app shell's phone is still {PHONE_MOST}px or less");
    }

    // ----------------------------------------------- failover and cleanup

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Mode {
        Fine,
        Fails,
        Hangs,
        Panics,
        Infra,
        Provider,
        NoNode,
        /// `chrome-headless-shell` with no network namespace.
        Shell,
        /// Full Chrome with no network namespace.
        Chrome,
    }

    struct Fake {
        providers: Vec<SandboxProvider>,
        refuse: HashSet<String>,
        pre: Mode,
        check: Mode,
        /// A preflight mode of its own for a provider, by name.
        pre_on: HashMap<String, Mode>,
        /// How long a provider takes to make its sandbox, by name.
        slow: HashMap<String, Duration>,
        /// How long the run with the page takes.
        check_takes: Duration,
        /// Whether each sandbox's preflight said it ran in a namespace, and
        /// what each run with the page was told.
        namespaced: Mutex<HashMap<String, bool>>,
        told: Mutex<Vec<bool>>,
        log: Mutex<Vec<String>>,
    }

    fn provider(n: u32, name: &str, isolated: bool) -> SandboxProvider {
        serde_json::from_value(json!({
            "id": format!("sbx_01JD00000000000000000000{n:02}"), "name": name, "kind": "custom", "plugin": "/bin/false", "added_at": 0,
            "use_for_heavy_jobs": true, "capabilities": { "isolated": isolated },
        }))
        .unwrap()
    }

    impl Fake {
        fn new(names: &[&str], refuse: &[&str], pre: Mode, check: Mode) -> Arc<Fake> {
            Arc::new(Fake {
                providers: names.iter().enumerate().map(|(i, n)| provider(i as u32 + 1, n.trim_start_matches('!'), !n.starts_with('!'))).collect(),
                refuse: refuse.iter().map(|s| (*s).to_owned()).collect(),
                pre,
                check,
                pre_on: HashMap::new(),
                slow: HashMap::new(),
                check_takes: Duration::ZERO,
                namespaced: Mutex::default(),
                told: Mutex::default(),
                log: Mutex::default(),
            })
        }
        /// Providers each with its own preflight, and some slow to make one.
        fn mixed(names: &[&str], pre_on: &[(&str, Mode)], slow: &[(&str, Duration)]) -> Arc<Fake> {
            let mut fake = Arc::into_inner(Fake::new(names, &[], Mode::Fine, Mode::Fine)).unwrap();
            fake.pre_on = pre_on.iter().map(|(n, m)| ((*n).to_owned(), *m)).collect();
            fake.slow = slow.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect();
            Arc::new(fake)
        }
        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
        fn note(&self, line: String) {
            self.log.lock().unwrap().push(line);
        }
    }

    impl SmokeExec for Fake {
        fn providers(self: Arc<Self>) -> BoxFut<Result<Vec<SandboxProvider>, String>> {
            Box::pin(async move { Ok(self.providers.clone()) })
        }
        fn create(self: Arc<Self>, provider: SandboxProvider) -> BoxFut<Result<String, String>> {
            Box::pin(async move {
                self.note(format!("create {}", provider.name));
                if self.refuse.contains(&provider.name) {
                    return Err("out of capacity".into());
                }
                if let Some(took) = self.slow.get(&provider.name) {
                    tokio::time::sleep(*took).await;
                    self.note(format!("made sb-{}", provider.name));
                }
                Ok(format!("sb-{}", provider.name))
            })
        }
        fn exec(self: Arc<Self>, _provider: SandboxProvider, sandbox: String, argv: Vec<String>, stdin: Vec<u8>, _within: Duration) -> BoxFut<Result<Ran, String>> {
            Box::pin(async move {
                assert_eq!(argv, driver_argv());
                let input: Value = serde_json::from_slice(&stdin).unwrap();
                let phase = input["mode"].as_str().unwrap().to_owned();
                self.note(format!("{phase} {sandbox}"));
                let sentinel = input["sentinel"].as_str().unwrap().to_owned();
                let mode = if phase == "preflight" {
                    assert!(input.get("doc_b64").is_none(), "no page in a preflight");
                    sandbox.strip_prefix("sb-").and_then(|name| self.pre_on.get(name)).copied().unwrap_or(self.pre)
                } else {
                    let doc = String::from_utf8(crate::pictures::base64_decode(input["doc_b64"].as_str().unwrap()).unwrap()).unwrap();
                    assert!(doc.contains("pill.ready()") && doc.contains("Content-Security-Policy"), "the page goes on stdin, framed");
                    assert!(!doc.contains(&sentinel), "the page never holds the sentinel");
                    assert_eq!((input["bin"].as_str(), input["headless"].as_str()), (Some("/usr/bin/chromium"), Some("--headless")), "the browser the preflight found");
                    let namespaced = self.namespaced.lock().unwrap().get(&sandbox).copied();
                    assert_eq!(input["netns"].as_bool(), namespaced, "the page runs in a namespace exactly when its preflight did");
                    self.told.lock().unwrap().push(input["netns"].as_bool().unwrap());
                    if !self.check_takes.is_zero() {
                        tokio::time::sleep(self.check_takes).await;
                    }
                    self.check
                };
                let report = |netns: bool, product: &str| {
                    self.namespaced.lock().unwrap().insert(sandbox.clone(), netns);
                    fence(&sentinel, &json!({ "ok": true, "bin": "/usr/bin/chromium", "headless": "--headless", "netns": netns, "product": product }))
                };
                match mode {
                    Mode::Fine if phase == "preflight" => Ok((Some(0), report(true, SHELL), String::new())),
                    Mode::Chrome if phase == "preflight" => Ok((Some(0), report(false, "Chrome/151.0.7922.108"), String::new())),
                    Mode::Shell => Ok((Some(0), report(false, SHELL), String::new())),
                    Mode::Chrome => unreachable!("a page run is told how by its preflight"),
                    Mode::Fine => Ok((Some(0), fence(&sentinel, &views_of(&[390, 1280])), String::new())),
                    Mode::Fails => Err("exec: connection reset".into()),
                    Mode::Hangs => std::future::pending().await,
                    Mode::Panics => panic!("the plugin call blew up"),
                    Mode::Infra => Ok((Some(0), fence(&sentinel, &json!({ "infra": "no Chromium in the sandbox" })), String::new())),
                    Mode::Provider => Ok((Some(1), "{\"error\":{\"code\":\"unauthorized\",\"message\":\"the key was refused\"}}\n".into(), String::new())),
                    Mode::NoNode => Ok((Some(SETUP_FAILED), String::new(), "pill-smoke: the sandbox has no node\n".into())),
                }
            })
        }
        fn destroy(self: Arc<Self>, _provider: SandboxProvider, sandbox: String) -> BoxFut<Result<(), String>> {
            Box::pin(async move {
                self.note(format!("destroy {sandbox}"));
                Ok(())
            })
        }
    }

    /// What `chrome-headless-shell` says to `Browser.getVersion`.
    const SHELL: &str = "HeadlessChrome/160.0.8195.19";

    const PAGE: &str = "<main class=\"u-page\"></main><script>pill.ready()</script>";

    fn quick() -> SmokeTiming {
        SmokeTiming { exec_within: Duration::from_millis(50), ..SmokeTiming::default() }
    }

    /// The log once the sandbox is destroyed (in the background), or what
    /// it holds when it never is.
    async fn settled(fake: &Fake) -> Vec<String> {
        for _ in 0..400 {
            if fake.log().iter().any(|l| l.starts_with("destroy")) {
                return fake.log();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        fake.log()
    }

    #[tokio::test]
    async fn it_fails_over_past_providers_that_cannot_isolate_or_make_one() {
        let fake = Fake::new(&["!Open", "Home", "boat"], &["Home"], Mode::Fine, Mode::Fine);
        let views = SandboxSmoke::new(fake.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert!(views.iter().all(|v| v.ready && v.errors.is_empty()));
        assert_eq!(settled(&fake).await, vec!["create Home", "create boat", "preflight sb-boat", "check sb-boat", "destroy sb-boat"], "never a sandbox that holds the account");
        let fake = Fake::new(&["Home", "boat"], &[], Mode::Fine, Mode::Fine);
        SandboxSmoke::new(fake.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert_eq!(settled(&fake).await, vec!["create Home", "preflight sb-Home", "check sb-Home", "destroy sb-Home"]);
    }

    /// A page is run only where its work reaches: a provider first in the
    /// order that leaves it out is never made a sandbox on nor sent the
    /// page, and with none in reach the page runs nowhere.
    #[tokio::test]
    async fn a_page_never_runs_on_a_provider_out_of_its_works_reach() {
        use pill_proto::{ProjectReach, Reach, ReachCtx};
        let project = |id: &str| -> pill_proto::ProjectId { id.parse().unwrap() };
        let (vault, shop) = (project("prj_01JD0000000000000000000001"), project("prj_01JD0000000000000000000002"));
        let sealed = Reaching::work(ReachCtx { project: Some(vault.clone()), compartment: Some("cmp_01JD0000000000000000000001".parse().unwrap()), sealed: true, ..ReachCtx::default() });
        let with = |reaches: [Option<Reach>; 2]| {
            let mut fake = Arc::into_inner(Fake::new(&["Outside", "Vault"], &[], Mode::Fine, Mode::Fine)).unwrap();
            for (provider, reach) in fake.providers.iter_mut().zip(reaches) {
                provider.reach = reach;
            }
            Arc::new(fake)
        };
        let only = |id: &pill_proto::ProjectId| Some(Reach { projects: ProjectReach::Only { projects: vec![id.clone()] }, ..Reach::nowhere() });
        // Every open project's stops at the seal; another project's too.
        for outside in [Some(Reach::everywhere()), only(&shop)] {
            let fake = with([outside.clone(), only(&vault)]);
            let views = SandboxSmoke::new(fake.clone()).views(PAGE.into(), 2, vec![390, 1280], sealed.clone()).await.unwrap();
            assert!(views.iter().all(|v| v.ready));
            assert_eq!(settled(&fake).await, vec!["create Vault", "preflight sb-Vault", "check sb-Vault", "destroy sb-Vault"], "{outside:?}");
            // None in reach: nothing made anywhere, and no provider named.
            let fake = with([outside, only(&shop)]);
            let why = SandboxSmoke::new(fake.clone()).views(PAGE.into(), 2, vec![390, 1280], sealed.clone()).await.unwrap_err();
            assert!(why.contains("reaches the page's work") && !why.contains("Outside") && !why.contains("Vault"), "{why}");
            assert!(fake.log().is_empty(), "{:?}", fake.log());
            let out = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::new(fake.clone()), PAGE, 2, &sealed).await.unwrap();
            assert_eq!((out["smoke"].as_str(), fake.log().len()), (Some("static"), 0), "{out}");
        }
    }

    #[tokio::test]
    async fn no_isolated_sandbox_is_infra_and_falls_back() {
        let none = Fake::new(&[], &[], Mode::Fine, Mode::Fine);
        assert!(SandboxSmoke::new(none).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err().contains("no sandbox provider"));
        let open = Fake::new(&["!Open"], &[], Mode::Fine, Mode::Fine);
        let why = SandboxSmoke::new(open.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        assert!(why.contains("Open: cannot isolate a sandbox from its account"), "{why}");
        assert!(open.log().is_empty(), "nothing made: {:?}", open.log());
        let full = Fake::new(&["Home", "boat"], &["Home", "boat"], Mode::Fine, Mode::Fine);
        let why = SandboxSmoke::new(full.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        assert!(why.contains("Home: out of capacity") && why.contains("boat: out of capacity"), "{why}");
        let out = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::new(full), PAGE, 2, &Reaching::default()).await.unwrap();
        assert_eq!(out["smoke"], "static");
    }

    #[tokio::test]
    async fn a_preflight_that_fails_falls_back_and_destroys_the_sandbox() {
        tokio::time::pause();
        for (mode, said) in [
            (Mode::Fails, "connection reset"),
            (Mode::Hangs, "did not answer the smoke check's preflight"),
            (Mode::Infra, "no Chromium"),
            (Mode::Provider, "the sandbox provider failed (unauthorized"),
            (Mode::NoNode, "no node"),
            (Mode::Shell, "its browser (HeadlessChrome/160.0.8195.19) could not be kept off UDP"),
        ] {
            let fake = Fake::new(&["boat"], &[], mode, Mode::Fine);
            let why = SandboxSmoke::with_timing(fake.clone(), quick()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
            assert!(why.contains(said), "{mode:?}: {why}");
            assert_eq!(settled(&fake).await, vec!["create boat", "preflight sb-boat", "destroy sb-boat"], "{mode:?}: the page is never sent");
            let out = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::with_timing(Fake::new(&["boat"], &[], mode, Mode::Fine), quick()), PAGE, 2, &Reaching::default()).await.unwrap();
            assert_eq!(out["smoke"], "static", "{mode:?}");
        }
    }

    #[tokio::test]
    async fn once_the_page_is_sent_every_failure_refuses_it() {
        tokio::time::pause();
        for (mode, said) in [
            (Mode::Hangs, DID_NOT_FINISH.to_owned()),
            (Mode::Fails, "boat failed while the page ran (exec: connection reset): publish again".to_owned()),
            (Mode::Provider, "boat failed while the page ran (unauthorized: the key was refused): publish again".to_owned()),
            (Mode::Infra, "the sandbox could not start Chromium for the page (no Chromium in the sandbox): publish again".to_owned()),
            (Mode::NoNode, "the sandbox could not run the smoke check: publish again".to_owned()),
        ] {
            let fake = Fake::new(&["boat"], &[], Mode::Fine, mode);
            let views = SandboxSmoke::with_timing(fake.clone(), quick()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
            assert!(views.iter().all(|v| !v.ready && v.errors == vec![said.clone()]), "{mode:?}: {views:?}");
            assert_eq!(settled(&fake).await, vec!["create boat", "preflight sb-boat", "check sb-boat", "destroy sb-boat"], "{mode:?}");
            let why = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::with_timing(Fake::new(&["boat"], &[], Mode::Fine, mode), quick()), PAGE, 2, &Reaching::default()).await.unwrap_err();
            assert!(why.contains("390px") && why.contains(&said), "{mode:?}: {why}");
        }
    }

    #[tokio::test]
    async fn a_page_too_large_to_send_is_refused_before_any_sandbox_is_made() {
        let fake = Fake::new(&["boat"], &[], Mode::Fine, Mode::Fine);
        let big = format!("<script>pill.ready()</script>{}", "x".repeat(STDIN_MOST * 3 / 4));
        let views = SandboxSmoke::new(fake.clone()).views(big, 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert!(views.iter().all(|v| !v.ready && v.errors[0].starts_with("the page is too large to smoke check")), "{views:?}");
        assert!(fake.log().is_empty());
        // The largest page the lint lets by (2 MiB) always fits.
        let fake = Fake::new(&["boat"], &[], Mode::Fine, Mode::Fine);
        let most = format!("<script>pill.ready()</script>{}", "\u{1}".repeat(pill_proto::SIDEBAR_PAGE_BUNDLE_MOST - 40));
        assert!(SandboxSmoke::new(fake.clone()).views(most, 2, vec![390, 1280], Reaching::default()).await.unwrap().iter().all(|v| v.ready));
    }

    #[tokio::test]
    async fn the_sandbox_is_destroyed_when_the_check_is_dropped_or_panics() {
        let hangs = Fake::new(&["boat"], &[], Mode::Fine, Mode::Hangs);
        let check = tokio::spawn(SandboxSmoke::new(hangs.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()));
        for _ in 0..200 {
            if hangs.log().iter().any(|l| l.starts_with("check")) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        check.abort();
        assert!(check.await.unwrap_err().is_cancelled());
        assert!(settled(&hangs).await.contains(&"destroy sb-boat".to_owned()), "{:?}", hangs.log());

        let panics = Fake::new(&["boat"], &[], Mode::Fine, Mode::Panics);
        let check = tokio::spawn(SandboxSmoke::new(panics.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()));
        assert!(check.await.unwrap_err().is_panic());
        assert!(settled(&panics).await.contains(&"destroy sb-boat".to_owned()), "{:?}", panics.log());
    }

    /// The log once `n` sandboxes are destroyed (in the background), or what
    /// it holds when they never are.
    async fn destroyed(fake: &Fake, n: usize) -> Vec<String> {
        for _ in 0..400 {
            if fake.log().iter().filter(|l| l.starts_with("destroy")).count() >= n {
                return fake.log();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        fake.log()
    }

    fn without_destroys(log: &[String]) -> Vec<&str> {
        log.iter().map(String::as_str).filter(|l| !l.starts_with("destroy")).collect()
    }

    #[tokio::test]
    async fn a_preflight_that_fails_fails_over_to_the_next_provider() {
        tokio::time::pause();
        // Home has no Chromium, boat hangs: the third runs the page, and the
        // two before it are destroyed with none of the page sent.
        let fake = Fake::mixed(&["Home", "boat", "third"], &[("Home", Mode::Infra), ("boat", Mode::Hangs)], &[]);
        let views = SandboxSmoke::with_timing(fake.clone(), quick()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "{views:?}");
        let log = destroyed(&fake, 3).await;
        assert_eq!(without_destroys(&log), vec!["create Home", "preflight sb-Home", "create boat", "preflight sb-boat", "create third", "preflight sb-third", "check sb-third"], "{log:?}");
        for sandbox in ["sb-Home", "sb-boat", "sb-third"] {
            assert_eq!(log.iter().filter(|l| **l == format!("destroy {sandbox}")).count(), 1, "{sandbox}: {log:?}");
        }
        // Each way a preflight fails gives way to the next provider.
        for mode in [Mode::Fails, Mode::Hangs, Mode::Infra, Mode::Provider, Mode::NoNode, Mode::Shell] {
            let fake = Fake::mixed(&["Home", "boat"], &[("Home", mode)], &[]);
            let views = SandboxSmoke::with_timing(fake.clone(), quick()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
            assert!(views.iter().all(|v| v.ready), "{mode:?}: {views:?}");
            let log = destroyed(&fake, 2).await;
            assert_eq!(without_destroys(&log), vec!["create Home", "preflight sb-Home", "create boat", "preflight sb-boat", "check sb-boat"], "{mode:?}");
        }
    }

    #[tokio::test]
    async fn when_every_preflight_fails_it_falls_back_naming_each_provider() {
        tokio::time::pause();
        let fake = Fake::mixed(&["!Open", "Home", "boat"], &[("Home", Mode::NoNode), ("boat", Mode::Provider)], &[]);
        let why = SandboxSmoke::with_timing(fake.clone(), quick()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        assert!(why.starts_with("no isolated sandbox could run the smoke check: "), "{why}");
        assert!(why.contains("Open: cannot isolate") && why.contains("Home: the sandbox cannot run the smoke check: pill-smoke: the sandbox has no node") && why.contains("boat: the sandbox provider failed (unauthorized"), "{why}");
        let log = destroyed(&fake, 2).await;
        assert_eq!(without_destroys(&log), vec!["create Home", "preflight sb-Home", "create boat", "preflight sb-boat"], "the page is never sent: {log:?}");
        assert!(log.contains(&"destroy sb-Home".to_owned()) && log.contains(&"destroy sb-boat".to_owned()), "{log:?}");
        let fake = Fake::mixed(&["Home", "boat"], &[("Home", Mode::Infra), ("boat", Mode::Infra)], &[]);
        let out = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::with_timing(fake, quick()), PAGE, 2, &Reaching::default()).await.unwrap();
        assert_eq!(out["smoke"], "static");
    }

    #[tokio::test]
    async fn once_the_page_is_sent_no_other_provider_is_tried() {
        tokio::time::pause();
        let fake = Fake::new(&["Home", "boat"], &[], Mode::Fine, Mode::Fails);
        let views = SandboxSmoke::with_timing(fake.clone(), quick()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert!(views.iter().all(|v| !v.ready && v.errors[0].contains("Home failed while the page ran")), "{views:?}");
        assert_eq!(settled(&fake).await, vec!["create Home", "preflight sb-Home", "check sb-Home", "destroy sb-Home"]);
    }

    #[tokio::test]
    async fn a_create_that_outlasts_its_wait_gives_way_and_what_it_makes_is_destroyed() {
        tokio::time::pause();
        let timing = SmokeTiming { create_wait: Duration::from_millis(50), ..quick() };
        // Home takes longer to make one than the check waits: boat runs it.
        let fake = Fake::mixed(&["Home", "boat"], &[], &[("Home", Duration::from_millis(400))]);
        let views = SandboxSmoke::with_timing(fake.clone(), timing).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "{views:?}");
        let log = destroyed(&fake, 2).await;
        assert_eq!(without_destroys(&log), vec!["create Home", "create boat", "preflight sb-boat", "check sb-boat", "made sb-Home"], "never cut short: {log:?}");
        assert!(log.contains(&"destroy sb-boat".to_owned()), "{log:?}");
        let made = log.iter().position(|l| l == "made sb-Home").unwrap();
        assert!(log[made..].contains(&"destroy sb-Home".to_owned()), "made late, destroyed at once: {log:?}");
        // No provider makes one in time: infra, and the late ones are destroyed.
        let fake = Fake::mixed(&["Home", "boat"], &[], &[("Home", Duration::from_millis(400)), ("boat", Duration::from_millis(400))]);
        let why = SandboxSmoke::with_timing(fake.clone(), timing).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        assert!(why.contains("Home: no sandbox was made within 50 ms") && why.contains("boat: no sandbox was made within 50 ms"), "{why}");
        let log = destroyed(&fake, 2).await;
        assert!(log.contains(&"destroy sb-Home".to_owned()) && log.contains(&"destroy sb-boat".to_owned()) && !log.iter().any(|l| l.starts_with("preflight")), "{log:?}");
    }

    /// A create still under way when its check is dropped is never cut
    /// short, and what it made is destroyed.
    struct SlowCreate(Mutex<Vec<String>>);

    impl SmokeExec for SlowCreate {
        fn providers(self: Arc<Self>) -> BoxFut<Result<Vec<SandboxProvider>, String>> {
            Box::pin(async { Ok(vec![provider(1, "boat", true)]) })
        }
        fn create(self: Arc<Self>, _provider: SandboxProvider) -> BoxFut<Result<String, String>> {
            Box::pin(async move {
                self.0.lock().unwrap().push("create".into());
                tokio::time::sleep(Duration::from_millis(100)).await;
                self.0.lock().unwrap().push("made".into());
                Ok("sb-slow".into())
            })
        }
        fn exec(self: Arc<Self>, _p: SandboxProvider, _s: String, _a: Vec<String>, _i: Vec<u8>, _w: Duration) -> BoxFut<Result<Ran, String>> {
            Box::pin(async { Err("never".into()) })
        }
        fn destroy(self: Arc<Self>, _provider: SandboxProvider, sandbox: String) -> BoxFut<Result<(), String>> {
            Box::pin(async move {
                self.0.lock().unwrap().push(format!("destroy {sandbox}"));
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn a_create_under_way_is_never_cut_short_and_what_it_made_is_destroyed() {
        let slow = Arc::new(SlowCreate(Mutex::default()));
        let check = tokio::spawn(SandboxSmoke::new(slow.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()));
        tokio::time::sleep(Duration::from_millis(20)).await;
        check.abort();
        let _ = check.await;
        for _ in 0..200 {
            if slow.0.lock().unwrap().len() == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(*slow.0.lock().unwrap(), vec!["create", "made", "destroy sb-slow"]);
    }

    // ------------------------------------------------ the failover's end

    /// At `deadline`, or the few milliseconds past it that tokio's timers
    /// round each wait up to.
    fn near(took: Duration, deadline: Duration) -> bool {
        took >= deadline && took <= deadline + Duration::from_millis(5)
    }

    /// Providers read from a store that never answers.
    struct NoProviders;

    impl SmokeExec for NoProviders {
        fn providers(self: Arc<Self>) -> BoxFut<Result<Vec<SandboxProvider>, String>> {
            Box::pin(std::future::pending())
        }
        fn create(self: Arc<Self>, _provider: SandboxProvider) -> BoxFut<Result<String, String>> {
            Box::pin(async { Err("never asked".into()) })
        }
        fn exec(self: Arc<Self>, _p: SandboxProvider, _s: String, _a: Vec<String>, _i: Vec<u8>, _w: Duration) -> BoxFut<Result<Ran, String>> {
            Box::pin(async { Err("never asked".into()) })
        }
        fn destroy(self: Arc<Self>, _provider: SandboxProvider, _sandbox: String) -> BoxFut<Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
    }

    /// A check never runs on a provider kept for the jobs that name it: the
    /// next takes it, and with every one kept so the publish falls back,
    /// saying that; again once a time is up.
    #[test]
    fn a_check_goes_by_a_pinned_only_provider() {
        let provider = |n: u8, heavy: bool| json!({ "id": format!("sbx_01JD00000000000000000000{n:02}"), "name": format!("P{n}"), "kind": "custom", "plugin": "/opt/p", "added_at": 1, "use_for_heavy_jobs": heavy });
        let of = |providers: Vec<Value>, aside: Value| -> Workspace {
            serde_json::from_value(json!({ "name": "W", "rev": 1, "created_rev": 1, "sandbox_providers": providers, "sandbox_jobs": { "providers": aside } })).unwrap()
        };
        let names = |w: &Workspace, now: i64| takes_a_check(w, now).map(|found| found.into_iter().map(|p| p.name).collect::<Vec<_>>());
        let timed = json!({ "sbx_01JD0000000000000000000001": { "routing": "pinned_only", "pinned_until": 1_000 } });
        let w = of(vec![provider(1, true), provider(2, true), provider(3, false)], timed.clone());
        assert_eq!(names(&w, 999), Ok(vec!["P2".to_owned()]));
        assert_eq!(names(&w, 1_000), Ok(vec!["P1".to_owned(), "P2".to_owned()]), "its time is up");
        let w = of(vec![provider(1, true), provider(3, false)], timed);
        assert_eq!(names(&w, 999), Err("every sandbox provider that takes heavy jobs is in pinned-only mode, so the page was not run in a browser".to_owned()));
        assert_eq!(names(&of(vec![provider(3, false)], json!({})), 999), Ok(vec![]), "none takes heavy jobs: said as ever");
    }

    #[tokio::test]
    async fn providers_that_are_never_read_fall_back_at_the_deadline() {
        tokio::time::pause();
        let timing = SmokeTiming { failover_within: Duration::from_millis(500), ..quick() };
        let started = tokio::time::Instant::now();
        let why = SandboxSmoke::with_timing(Arc::new(NoProviders), timing).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        assert!(near(started.elapsed(), timing.failover_within), "never longer than the failover: {:?}", started.elapsed());
        assert_eq!(why, "the smoke check's failover ran out of its 500 ms before the sandbox providers were read");
        // The publish goes through on the static check, saying why.
        let out = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::with_timing(Arc::new(NoProviders), timing), PAGE, 2, &Reaching::default()).await.unwrap();
        assert_eq!(out["smoke"], "static", "{out}");
        assert!(out["why"].as_str().is_some_and(|why| why.contains("before the sandbox providers were read")), "{out}");
    }

    #[tokio::test]
    async fn the_failover_stops_at_its_deadline_across_slow_creates() {
        tokio::time::pause();
        // Each provider takes 400 ms to make one, each is waited for 300 ms,
        // and the failover has 500 ms: Home has its whole wait, boat what is
        // left, and third is never tried.
        let timing = SmokeTiming { create_wait: Duration::from_millis(300), failover_within: Duration::from_millis(500), ..quick() };
        let fake = Fake::mixed(&["Home", "boat", "third"], &[], &[("Home", Duration::from_millis(400)), ("boat", Duration::from_millis(400)), ("third", Duration::from_millis(400))]);
        let started = tokio::time::Instant::now();
        let why = SandboxSmoke::with_timing(fake.clone(), timing).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        // Tokio's timers fire on the millisecond after their deadline.
        assert!(near(started.elapsed(), timing.failover_within), "it falls back at the deadline, not 3 x 300 ms: {:?}", started.elapsed());
        assert!(why.contains("Home: no sandbox was made within 300 ms (one made later is destroyed)"), "{why}");
        assert!(why.contains("boat: the smoke check's failover ran out of its 500 ms before its sandbox was made (one made later is destroyed)"), "cut by the deadline, and said so: {why}");
        assert!(why.contains("third: not tried: the smoke check's failover ran out of its 500 ms"), "{why}");
        // What was made late is destroyed, once each; nothing is made at third.
        let log = destroyed(&fake, 2).await;
        assert_eq!(without_destroys(&log), vec!["create Home", "create boat", "made sb-Home", "made sb-boat"], "{log:?}");
        for sandbox in ["sb-Home", "sb-boat"] {
            assert_eq!(log.iter().filter(|l| **l == format!("destroy {sandbox}")).count(), 1, "{sandbox}: {log:?}");
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(fake.log(), log, "nothing more happens after: {:?}", fake.log());
    }

    #[tokio::test]
    async fn the_failover_stops_at_its_deadline_across_hung_preflights() {
        tokio::time::pause();
        // Home's preflight hangs past its own time (50 ms and the 5 s
        // grace); boat's is cut at the failover's 8 s; third, which would
        // run the page, is never tried.
        let timing = SmokeTiming { failover_within: Duration::from_secs(8), ..quick() };
        let fake = Fake::mixed(&["Home", "boat", "third"], &[("Home", Mode::Hangs), ("boat", Mode::Hangs)], &[]);
        let started = tokio::time::Instant::now();
        let why = SandboxSmoke::with_timing(fake.clone(), timing).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap_err();
        assert!(near(started.elapsed(), timing.failover_within), "{:?}: {why}", started.elapsed());
        assert!(why.contains("Home: its sandbox did not answer the smoke check's preflight"), "{why}");
        assert!(why.contains("boat: the smoke check's failover ran out of its 8000 ms before its preflight answered"), "{why}");
        assert!(why.contains("third: not tried"), "{why}");
        let log = destroyed(&fake, 2).await;
        assert_eq!(without_destroys(&log), vec!["create Home", "preflight sb-Home", "create boat", "preflight sb-boat"], "the page is never sent: {log:?}");
        for sandbox in ["sb-Home", "sb-boat"] {
            assert_eq!(log.iter().filter(|l| **l == format!("destroy {sandbox}")).count(), 1, "{sandbox}: {log:?}");
        }
        tokio::time::sleep(Duration::from_secs(20)).await;
        assert_eq!(fake.log(), log, "no destroy twice, nothing after: {:?}", fake.log());
        // And the publish falls back to the static check.
        let fake = Fake::mixed(&["Home", "boat", "third"], &[("Home", Mode::Hangs), ("boat", Mode::Hangs)], &[]);
        let out = crate::sidebar_page_actions::smoke_check(&SandboxSmoke::with_timing(fake, timing), PAGE, 2, &Reaching::default()).await.unwrap();
        assert_eq!(out["smoke"], "static");
    }

    #[tokio::test]
    async fn the_deadline_never_cuts_a_provider_that_answers_in_time() {
        tokio::time::pause();
        // Home cannot run it; boat, made with time to spare, runs the page,
        // and the run with the page has its own time past the failover's.
        let timing = SmokeTiming { failover_within: Duration::from_millis(80), ..quick() };
        // The page takes 100 ms, past the 20 ms the failover has left once
        // boat's preflight answers: its run has its own time.
        let mut fake = Arc::into_inner(Fake::mixed(&["Home", "boat"], &[("Home", Mode::Infra)], &[("boat", Duration::from_millis(60))])).unwrap();
        fake.check_takes = Duration::from_millis(100);
        let fake = Arc::new(fake);
        let started = tokio::time::Instant::now();
        let views = SandboxSmoke::with_timing(fake.clone(), timing).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert!(views.iter().all(|v| v.ready && v.errors.is_empty()), "{views:?}");
        assert!(started.elapsed() >= Duration::from_millis(160), "the page ran past the failover's deadline: {:?}", started.elapsed());
        let log = destroyed(&fake, 2).await;
        assert_eq!(without_destroys(&log), vec!["create Home", "preflight sb-Home", "create boat", "made sb-boat", "preflight sb-boat", "check sb-boat"], "{log:?}");
    }

    /// The sweep ends as its check is let go, not when it next wakes: here
    /// what it sweeps with is held on, so nothing else would end it.
    #[tokio::test]
    async fn a_checks_sweep_ends_as_the_check_is_let_go() {
        let dir = std::env::temp_dir().join(format!("pill-smoke-sweep-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let exec = SandboxExec::new(hub.record.clone(), hub.keys.clone(), &dir);
        let smoke = sweeping_smoke(exec.clone());
        let sweep = smoke.sweep.clone().expect("a sweep, where a runtime runs");
        // Past its first look, waiting for its next.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!sweep.is_finished());
        drop(smoke);
        let ended = async {
            while !sweep.is_finished() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), ended).await.expect("its sweep ends with it");
        drop(exec);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_page_runs_in_a_namespace_exactly_when_its_preflight_did() {
        // In a namespace (any browser), and full Chrome without one: each
        // page run is told what its own preflight found (the fake asserts
        // it on every run), and never decides again.
        for (mode, netns) in [(Mode::Fine, true), (Mode::Chrome, false)] {
            let fake = Fake::mixed(&["boat"], &[("boat", mode)], &[]);
            let views = SandboxSmoke::new(fake.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
            assert!(views.iter().all(|v| v.ready), "{mode:?}: {views:?}");
            assert_eq!(*fake.told.lock().unwrap(), vec![netns], "{mode:?}");
        }
        // After a provider whose shell had no namespace, the next is told its own.
        let fake = Fake::mixed(&["Home", "boat"], &[("Home", Mode::Shell), ("boat", Mode::Chrome)], &[]);
        SandboxSmoke::new(fake.clone()).views(PAGE.into(), 2, vec![390, 1280], Reaching::default()).await.unwrap();
        assert_eq!(*fake.told.lock().unwrap(), vec![false]);
        assert_eq!(without_destroys(&destroyed(&fake, 2).await), vec!["create Home", "preflight sb-Home", "create boat", "preflight sb-boat", "check sb-boat"]);
    }
}
