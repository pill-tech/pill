//! A card's fill against a stand-in browser that speaks enough CDP: its
//! tabs, their frames (cross-origin ones in their own sessions), fields
//! that mask what is typed or refuse focus, lists, and a browser that never
//! answers. Every message the node sends it is kept, to show where a
//! card's value goes and where it never does.

use std::collections::HashMap;
use std::sync::Mutex;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

const PAN: &str = "4242424242424242";
const CVV: &str = "737";
/// Each of a card's fields, a value, and whether it is drawn as dots.
const CARD: [(CardField, &str, bool); 6] = [
    (CardField::CardNumber, PAN, true),
    (CardField::CardCvv, CVV, true),
    (CardField::CardExpiry, "12/28", true),
    (CardField::CardExpMonth, "12", true),
    (CardField::CardExpYear, "2028", true),
    (CardField::Cardholder, "Ada Lovelace", false),
];

#[derive(Clone, Debug)]
struct El {
    selector: &'static str,
    tag: &'static str,
    kind: &'static str,
    value: String,
    choices: Vec<(String, String)>,
    selected: i64,
    disabled: bool,
    /// Formats digits in fours, as Stripe's card field does.
    mask: bool,
    /// Never takes focus (`DOM.focus` refused, `el.focus()` a no-op):
    /// typing goes to whatever held focus before.
    refuses_focus: bool,
    max_length: i64,
    autocomplete: &'static str,
    events: Vec<&'static str>,
    /// Taken out of its document.
    gone: bool,
    /// Drawn as dots, as the last value to go in asked.
    dots: bool,
}

/// What a page's own script does with a field the moment it has a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// Writes something else over it, or picks another choice.
    Rewrites,
    /// Empties it.
    Empties,
    /// Empties it and takes the field out of the page.
    Removes,
}

impl El {
    fn input(selector: &'static str) -> El {
        El { selector, tag: "input", kind: "text", value: String::new(), choices: Vec::new(), selected: -1, disabled: false, mask: false, refuses_focus: false, max_length: -1, autocomplete: "", events: Vec::new(), gone: false, dots: false }
    }

    fn select(selector: &'static str, choices: &[(&str, &str)]) -> El {
        El { tag: "select", kind: "select-one", choices: choices.iter().map(|(v, l)| ((*v).to_owned(), (*l).to_owned())).collect(), selected: 0, ..El::input(selector) }
    }

    fn masked(&self, text: &str) -> String {
        if !self.mask {
            return text.to_owned();
        }
        let digits: Vec<char> = text.chars().filter(char::is_ascii_digit).collect();
        digits.chunks(4).map(|chunk| chunk.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Clone, Debug, Default)]
struct Frame {
    id: &'static str,
    url: &'static str,
    oopif: bool,
    /// The cross-origin frame it is in, by its id, when it is not in the
    /// page's own: only that frame's session tells of it.
    within: Option<&'static str>,
    has_focus: bool,
    active: Option<usize>,
    els: Vec<El>,
    /// Where its document is now, when it navigated since the frame tree
    /// said `url`.
    live_url: Option<&'static str>,
    /// Not a secure context though its own address is (a `data:` or an
    /// insecure frame above it).
    insecure_context: bool,
}

#[derive(Clone, Debug, Default)]
struct Page {
    id: &'static str,
    url: &'static str,
    frames: Vec<Frame>,
}

#[derive(Debug, Default)]
struct Browser {
    pages: Vec<Page>,
    /// A session: its page, and its frame when it is a cross-origin
    /// frame's own.
    sessions: HashMap<String, (usize, Option<usize>)>,
    worlds: HashMap<i64, (usize, usize)>,
    focused: Option<(usize, usize, usize)>,
    /// Every message the node sent, as sent, and the connection it came on.
    said: Vec<String>,
    conns: Vec<usize>,
    /// Where each typing landed.
    landed: Vec<Option<(usize, usize, usize)>>,
    /// A method, or a function of the node's, never answered.
    stall: Option<&'static str>,
    /// Takes the focus as soon as a field has been cleared: a page's script
    /// that races the typing.
    steals: Option<(usize, usize, usize)>,
    /// Where a frame goes as soon as a field of it has been cleared.
    leaves_for: Option<&'static str>,
    /// What the page does as a field is given a value, and all it read so.
    reads: Option<Reads>,
    read: Vec<String>,
    /// A function of the node's the browser answers with an error.
    breaks: Option<&'static str>,
}

type Shared = Arc<Mutex<Browser>>;

fn marker(declaration: &str) -> &str {
    declaration.split("/*pill:").nth(1).and_then(|rest| rest.split("*/").next()).unwrap_or_default()
}

fn object(id: &str) -> (usize, usize, usize) {
    let parts: Vec<usize> = id.trim_start_matches("O-").split('-').map(|n| n.parse().unwrap()).collect();
    (parts[0], parts[1], parts[2])
}

fn by_value(value: Value) -> Result<Value, String> {
    Ok(json!({ "result": { "type": "object", "value": value } }))
}

impl Browser {
    fn el(&mut self, (p, f, e): (usize, usize, usize)) -> &mut El {
        &mut self.pages[p].frames[f].els[e]
    }

    fn take(&mut self, text: &str, conn: usize) -> Vec<String> {
        self.said.push(text.to_owned());
        self.conns.push(conn);
        let said: Value = serde_json::from_str(text).unwrap();
        let id = said["id"].as_u64().unwrap();
        let method = said["method"].as_str().unwrap().to_owned();
        let session = said["sessionId"].as_str().map(str::to_owned);
        if self.stall.is_some_and(|stall| stall == method || stall == marker(said["params"]["functionDeclaration"].as_str().unwrap_or_default())) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let broken = self.breaks.is_some_and(|breaks| breaks == marker(said["params"]["functionDeclaration"].as_str().unwrap_or_default()));
        let answer = if broken { Err("Inspected target navigated or closed".into()) } else { self.answer(&method, session.as_deref(), &said["params"], &mut out) };
        let mut reply = match answer {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(message) => json!({ "id": id, "error": { "code": -32000, "message": message } }),
        };
        if let Some(session) = session {
            reply["sessionId"] = session.into();
        }
        out.push(reply.to_string());
        out
    }

    fn answer(&mut self, method: &str, session: Option<&str>, params: &Value, events: &mut Vec<String>) -> Result<Value, String> {
        let at = session.map(|session| *self.sessions.get(session).expect("a session the browser made"));
        match method {
            "Target.getTargets" => {
                let mut infos = Vec::new();
                for page in &self.pages {
                    infos.push(json!({ "targetId": page.id, "type": "page", "url": page.url, "attached": false }));
                    for frame in page.frames.iter().filter(|frame| frame.oopif) {
                        infos.push(json!({ "targetId": frame.id, "type": "iframe", "url": frame.url, "attached": false }));
                    }
                }
                infos.push(json!({ "targetId": "SW", "type": "service_worker", "url": "https://shop.example/sw.js" }));
                Ok(json!({ "targetInfos": infos }))
            }
            "Target.attachToTarget" => {
                let target = params["targetId"].as_str().unwrap();
                let page = self.pages.iter().position(|page| page.id == target).ok_or("No target with given id found")?;
                let session = format!("S-{target}");
                self.sessions.insert(session.clone(), (page, None));
                Ok(json!({ "sessionId": session }))
            }
            "Target.detachFromTarget" => Ok(json!({})),
            "Target.setAutoAttach" => {
                let (page, own) = at.unwrap();
                let own = own.map(|own| self.pages[page].frames[own].id);
                {
                    let held = |frame: &Frame| frame.oopif && frame.within == own;
                    for frame in self.pages[page].frames.iter().filter(|frame| held(frame)) {
                        let child = format!("S-{}", frame.id);
                        events.push(
                            json!({
                                "method": "Target.attachedToTarget",
                                "sessionId": session,
                                "params": { "sessionId": child, "targetInfo": { "targetId": frame.id, "type": "iframe", "url": frame.url }, "waitingForDebugger": false },
                            })
                            .to_string(),
                        );
                    }
                    let children: Vec<(String, usize)> = self.pages[page].frames.iter().enumerate().filter(|(_, frame)| held(frame)).map(|(at, frame)| (format!("S-{}", frame.id), at)).collect();
                    for (child, at) in children {
                        self.sessions.insert(child, (page, Some(at)));
                    }
                }
                Ok(json!({}))
            }
            "Page.getFrameTree" => {
                let (page, frame) = at.unwrap();
                let frames = &self.pages[page].frames;
                let node = |frame: &Frame| json!({ "frame": { "id": frame.id, "url": frame.url } });
                Ok(match frame {
                    None => {
                        let mut top = node(&frames[0]);
                        top["childFrames"] = frames[1..].iter().filter(|frame| frame.within.is_none()).map(node).collect::<Vec<_>>().into();
                        json!({ "frameTree": top })
                    }
                    Some(own) => json!({ "frameTree": node(&frames[own]) }),
                })
            }
            "Page.createIsolatedWorld" => {
                let (page, own) = at.unwrap();
                let wanted = params["frameId"].as_str().unwrap();
                let frame = self.pages[page].frames.iter().position(|frame| frame.id == wanted).ok_or("No frame for given id found")?;
                let reachable = match own {
                    None => !self.pages[page].frames[frame].oopif,
                    Some(own) => own == frame,
                };
                if !reachable {
                    return Err("No frame for given id found".into());
                }
                let context = self.worlds.len() as i64 + 1;
                self.worlds.insert(context, (page, frame));
                Ok(json!({ "executionContextId": context }))
            }
            "Runtime.callFunctionOn" => self.call_function(params),
            "DOM.focus" => {
                let at = object(params["objectId"].as_str().unwrap());
                if self.el(at).refuses_focus {
                    return Err("Element is not focusable".into());
                }
                self.focused = Some(at);
                Ok(json!({}))
            }
            "Input.insertText" => panic!("typed wherever the tab's focus is"),
            _ => Ok(json!({})),
        }
    }

    /// The page's script hears that a field changed (`input`): it reads it,
    /// and does as it does.
    fn heard(&mut self, at: (usize, usize, usize)) {
        let Some(reads) = self.reads else { return };
        let el = self.el(at);
        let value = std::mem::take(&mut el.value);
        match reads {
            Reads::Rewrites => el.value = "0".into(),
            Reads::Empties => {}
            Reads::Removes => el.gone = true,
        }
        self.read.push(value);
    }

    /// Whether a field is out of its document, or that is no longer of the
    /// origin it is said to be.
    fn moved(&self, (page, frame, el): (usize, usize, usize), arguments: &[Value]) -> bool {
        let origin = |url: &str| Url::parse(url).map(|url| url.origin().ascii_serialization()).unwrap_or_default();
        let frame = &self.pages[page].frames[frame];
        frame.els[el].gone || origin(frame.live_url.unwrap_or(frame.url)) != origin(arguments[1].as_str().unwrap())
    }

    fn call_function(&mut self, params: &Value) -> Result<Value, String> {
        let declaration = params["functionDeclaration"].as_str().unwrap();
        let arguments: Vec<Value> = params["arguments"].as_array().map(|all| all.iter().map(|arg| arg["value"].clone()).collect()).unwrap_or_default();
        if marker(declaration) == "find" {
            let (page, frame) = self.worlds[&params["executionContextId"].as_i64().unwrap()];
            let frame_at = &self.pages[page].frames[frame];
            let found = match arguments[0].as_str() {
                Some(selector) if selector.contains("[[") => return Ok(json!({ "result": { "type": "object", "subtype": "error" }, "exceptionDetails": { "text": "Uncaught" } })),
                Some(selector) => frame_at.els.iter().position(|el| el.selector == selector),
                None if arguments[1].as_bool() == Some(true) && !frame_at.has_focus => None,
                None => frame_at.active,
            };
            return Ok(match found {
                Some(el) => json!({ "result": { "type": "object", "subtype": "node", "objectId": format!("O-{page}-{frame}-{el}") } }),
                None => json!({ "result": { "type": "object", "subtype": "null", "value": null } }),
            });
        }
        let at = object(params["objectId"].as_str().unwrap());
        let norm = |s: &str| s.to_lowercase().chars().filter(|c| !c.is_whitespace() && !matches!(c, '/' | '.' | '-')).collect::<String>();
        match marker(declaration) {
            "describe" => {
                let (page, frame, _) = at;
                let top = self.pages[page].url;
                let frame_at = &self.pages[page].frames[frame];
                let url = frame_at.live_url.unwrap_or(frame_at.url);
                // As the browser works it out: this document and every one
                // above it potentially trustworthy.
                let own = secure_page(url) || url.starts_with("about:");
                let secure_context = !frame_at.insecure_context && own && secure_page(top) && (frame == 0 || secure_page(frame_at.url) || frame_at.url.starts_with("about:"));
                let el = self.el(at);
                by_value(json!({
                    "tag": el.tag, "type": el.kind, "disabled": el.disabled, "readOnly": false, "maxLength": el.max_length, "multiple": false,
                    "autocomplete": el.autocomplete, "url": url, "secureContext": secure_context,
                }))
            }
            "clear" => {
                if !self.el(at).refuses_focus {
                    self.focused = Some(at);
                }
                let focused = self.focused == Some(at);
                let el = self.el(at);
                if !el.value.is_empty() {
                    el.value.clear();
                    el.events.push("input");
                }
                if let Some(thief) = self.steals {
                    self.focused = Some(thief);
                }
                if let Some(url) = self.leaves_for {
                    self.pages[at.0].frames[at.1].live_url = Some(url);
                }
                by_value(focused.into())
            }
            // As the document does it: its own address and focus, looked at
            // as it types; what another frame has focused is nothing to it.
            "type" => {
                if self.moved(at, &arguments) {
                    return by_value("moved".into());
                }
                let el = self.el(at);
                if el.refuses_focus {
                    return by_value("unfocused".into());
                }
                el.dots = arguments[2].as_bool().unwrap();
                el.value = el.masked(&format!("{}{}", el.value, arguments[0].as_str().unwrap()));
                el.events.push("input");
                self.focused = Some(at);
                self.landed.push(Some(at));
                self.heard(at);
                by_value("typed".into())
            }
            "verify" => {
                let el = self.el(at);
                let got = norm(&el.value);
                by_value(if got.is_empty() {
                    "empty"
                } else if got == norm(arguments[0].as_str().unwrap()) {
                    "same"
                } else {
                    "other"
                }
                .into())
            }
            "set" => {
                if self.moved(at, &arguments) {
                    return by_value(false.into());
                }
                let el = self.el(at);
                el.dots = arguments[2].as_bool().unwrap();
                el.value = el.masked(arguments[0].as_str().unwrap());
                el.events.extend(["input", "change"]);
                self.heard(at);
                by_value(true.into())
            }
            "change" => {
                assert_eq!(arguments[0].as_bool(), Some(self.el(at).dots), "as it was typed");
                self.el(at).events.push("change");
                by_value(true.into())
            }
            "options" => {
                let el = self.el(at);
                by_value(el.choices.iter().map(|(value, label)| json!({ "value": value, "label": label, "disabled": false })).collect::<Vec<_>>().into())
            }
            "pick" => {
                let el = self.el(at);
                el.selected = arguments[0].as_i64().unwrap();
                el.events.extend(["input", "change"]);
                let picked = el.choices[el.selected as usize].0.clone();
                if self.reads.is_some() {
                    self.read.push(picked);
                    self.el(at).selected = 0;
                }
                by_value(self.reads.is_none().into())
            }
            other => panic!("an unknown function: {other}"),
        }
    }
}

/// A stand-in browser's DevTools WebSocket, on loopback.
async fn serve(browser: Shared) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut conns = 0;
        while let Ok((stream, _)) = listener.accept().await {
            let browser = browser.clone();
            conns += 1;
            let conn = conns;
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else { return };
                while let Some(Ok(Message::Text(text))) = ws.next().await {
                    let replies = browser.lock().unwrap().take(&text, conn);
                    for reply in replies {
                        if ws.send(Message::Text(reply)).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    format!("ws://{address}/devtools/browser/stand-in")
}

/// Its HTTP side: `/json/version`, naming `socket`.
async fn serve_http(socket: String) -> String {
    let body = json!({ "Browser": "Stand-in/1.0", "webSocketDebuggerUrl": socket }).to_string();
    serve_raw(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())).await.0
}

/// An HTTP endpoint that answers every `GET /json/version` with `said`,
/// and counts them.
async fn serve_raw(said: String) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = hits.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut asked = Vec::new();
            let mut buf = [0u8; 1024];
            while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => asked.extend_from_slice(&buf[..n]),
                }
            }
            assert!(String::from_utf8_lossy(&asked).starts_with("GET /json/version "));
            let _ = stream.write_all(said.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (format!("http://{address}"), hits)
}

fn checkout(els: Vec<El>) -> Page {
    Page { id: "P1", url: "https://shop.example/checkout", frames: vec![Frame { id: "F0", url: "https://shop.example/checkout", els, ..Frame::default() }] }
}

fn browser(pages: Vec<Page>) -> Shared {
    Arc::new(Mutex::new(Browser { pages, ..Browser::default() }))
}

fn order(field: CardField, value: &str, selector: Option<&str>, frame: Option<&str>, target: Option<&str>) -> VaultCardFill {
    VaultCardFill {
        id: "vf1".into(),
        card: "TRAVEL_CARD".into(),
        field,
        value: value.into(),
        thread: None,
        target: target.map(str::to_owned),
        selector: selector.map(str::to_owned),
        frame_host: frame.map(str::to_owned),
    }
}

async fn fill(shared: &Shared, order: VaultCardFill) -> VaultCardFilled {
    let filler = Filler { endpoint: serve(shared.clone()).await, wait: Duration::from_secs(5) };
    filler.answer(order).await
}

/// Messages that hold `secret` other than to type it, compare it, or set
/// it: none, ever.
fn leaks(shared: &Shared, secret: &str) -> Vec<String> {
    let said = shared.lock().unwrap().said.clone();
    said.into_iter()
        .filter(|text| text.contains(secret))
        .filter(|text| {
            let said: Value = serde_json::from_str(text).unwrap();
            let method = said["method"].as_str().unwrap_or_default();
            let function = marker(said["params"]["functionDeclaration"].as_str().unwrap_or_default());
            let in_declaration = said["params"]["functionDeclaration"].as_str().unwrap_or_default().contains(secret);
            in_declaration || !(method == "Runtime.callFunctionOn" && matches!(function, "type" | "verify" | "set"))
        })
        .collect()
}

/// Every typing landed in `at`, the field asked for, and
/// nowhere else.
fn assert_typed_only_into(shared: &Shared, at: (usize, usize, usize)) {
    let landed = shared.lock().unwrap().landed.clone();
    assert!(landed.iter().all(|landing| *landing == Some(at)), "typed only into {at:?}: {landed:?}");
}

fn count(shared: &Shared, method: &str) -> usize {
    shared.lock().unwrap().said.iter().filter(|text| serde_json::from_str::<Value>(text).unwrap()["method"].as_str() == Some(method)).count()
}

fn calls_of(shared: &Shared, function: &str) -> usize {
    shared.lock().unwrap().said.iter().filter(|text| marker(serde_json::from_str::<Value>(text).unwrap()["params"]["functionDeclaration"].as_str().unwrap_or_default()) == function).count()
}

fn el(shared: &Shared, page: usize, frame: usize, el: usize) -> El {
    shared.lock().unwrap().pages[page].frames[frame].els[el].clone()
}

fn assert_refused(filled: &VaultCardFilled, code: &str, secret: &str) {
    assert!(!filled.ok, "{filled:?}");
    let error = filled.error.as_deref().unwrap();
    assert!(error.starts_with(&format!("{code}: ")), "{error}");
    assert!(!error.contains(secret), "never the value: {error}");
    let text = serde_json::to_string(&NodeFrame::VaultCardFilled(filled.clone())).unwrap();
    assert!(!text.contains(secret), "never in the frame back: {text}");
}

// ------------------------------------------------------------ end to end

#[tokio::test]
async fn a_card_number_is_typed_into_the_field_a_selector_names() {
    let shared = browser(vec![checkout(vec![El::input("#name"), El::input("#cc-number")])]);
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("#cc-number"), None, Some("P1"))).await;
    assert_eq!(filled, VaultCardFilled { id: "vf1".into(), ok: true, error: None });
    let field = el(&shared, 0, 0, 1);
    assert_eq!(field.value, PAN);
    assert_eq!(field.events.last(), Some(&"change"), "{:?}", field.events);
    assert_eq!(el(&shared, 0, 0, 0).value, "", "only the field named");
    assert_eq!(calls_of(&shared, "type"), 1, "typed once");
    assert_eq!(calls_of(&shared, "set"), 0, "never set when typing took");
    assert_eq!(count(&shared, "Target.setAutoAttach"), 0, "a selector alone is looked for in the top frame");
    assert!(leaks(&shared, PAN).is_empty(), "{:?}", leaks(&shared, PAN));
    assert_typed_only_into(&shared, (0, 0, 1));
    // Its own isolated world, never the page's.
    let said = shared.lock().unwrap().said.clone();
    assert!(said.iter().any(|text| text.contains("Page.createIsolatedWorld") && text.contains(WORLD)));
}

#[tokio::test]
async fn a_masked_field_takes_the_number_as_typed_once() {
    let mut field = El::input("#card");
    field.mask = true;
    let shared = browser(vec![checkout(vec![field])]);
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("#card"), None, Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(el(&shared, 0, 0, 0).value, "4242 4242 4242 4242");
    assert_eq!(calls_of(&shared, "type"), 1);
    assert_eq!(calls_of(&shared, "set"), 0);
}

#[tokio::test]
async fn a_controlled_field_that_typing_never_reaches_is_set_natively_once() {
    let mut field = El::input("#cc");
    field.refuses_focus = true;
    let shared = browser(vec![checkout(vec![field])]);
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    let field = el(&shared, 0, 0, 0);
    assert_eq!(field.value, PAN, "never doubled");
    assert!(field.events.ends_with(&["input", "change"]), "{:?}", field.events);
    assert_eq!(calls_of(&shared, "set"), 1);
    assert_eq!(calls_of(&shared, "type"), 0, "never typed where focus is not confirmed");
    assert!(leaks(&shared, PAN).is_empty());
}

/// All of a card but its name is drawn as dots, typed or set; nothing of a
/// login's is (a password's input draws its own).
#[tokio::test]
async fn all_of_a_card_but_its_name_is_asked_to_be_drawn_as_dots() {
    for refuses_focus in [false, true] {
        for (field, value, dots) in CARD {
            for tag in ["input", "textarea"] {
                let shared = browser(vec![checkout(vec![El { tag, refuses_focus, ..El::input("#f") }])]);
                let filled = fill(&shared, order(field, value, Some("#f"), None, Some("P1"))).await;
                assert!(filled.ok, "{field:?}: {filled:?}");
                assert_eq!((el(&shared, 0, 0, 0).value.as_str(), el(&shared, 0, 0, 0).dots), (value, dots), "{field:?}");
            }
        }
        let mut password = password_input("#f");
        password.refuses_focus = refuses_focus;
        for (field, input) in [(LoginField::Password, password), (LoginField::Username, El { refuses_focus, ..El::input("#f") }), (LoginField::Totp, El { refuses_focus, ..El::input("#f") })] {
            let shared = browser(vec![login_page("https://github.com/login", vec![input])]);
            assert!(fill_login(&shared, login_order(field, "123456", Some("#f"), None, &["https://github.com"])).await.ok, "{field:?}");
            assert!(!el(&shared, 0, 0, 0).dots, "{field:?}");
        }
    }
}

#[tokio::test]
async fn a_field_that_already_held_text_is_cleared_before_typing() {
    let mut field = El::input("#cvc");
    field.value = "999".into();
    let shared = browser(vec![checkout(vec![field])]);
    assert!(fill(&shared, order(CardField::CardCvv, CVV, Some("#cvc"), None, Some("P1"))).await.ok);
    assert_eq!(el(&shared, 0, 0, 0).value, CVV);
}

#[tokio::test]
async fn a_two_digit_year_field_takes_the_years_last_two_digits() {
    let mut field = El::input("#yy");
    field.max_length = 2;
    let shared = browser(vec![checkout(vec![field])]);
    assert!(fill(&shared, order(CardField::CardExpYear, "2028", Some("#yy"), None, Some("P1"))).await.ok);
    assert_eq!(el(&shared, 0, 0, 0).value, "28");
}

#[tokio::test]
async fn expiry_lists_are_picked_by_index_and_never_sent_the_value() {
    let months: Vec<(String, String)> = (1..=12).map(|m| (m.to_string(), format!("{m:02} - {}", MONTHS[m - 1]))).collect();
    let months: Vec<(&str, &str)> = std::iter::once(("", "Month")).chain(months.iter().map(|(v, l)| (v.as_str(), l.as_str()))).collect();
    let years: Vec<(String, String)> = (26..=35).map(|y| (y.to_string(), format!("20{y}"))).collect();
    let years: Vec<(&str, &str)> = std::iter::once(("", "Year")).chain(years.iter().map(|(v, l)| (v.as_str(), l.as_str()))).collect();
    let shared = browser(vec![checkout(vec![El::select("#exp-month", &months), El::select("#exp-year", &years)])]);
    assert!(fill(&shared, order(CardField::CardExpMonth, "03", Some("#exp-month"), None, Some("P1"))).await.ok);
    assert!(fill(&shared, order(CardField::CardExpYear, "2031", Some("#exp-year"), None, Some("P1"))).await.ok);
    let (month, year) = (el(&shared, 0, 0, 0), el(&shared, 0, 0, 1));
    assert_eq!(month.selected, 3, "`3`, said `03 - march`");
    assert_eq!(year.choices[year.selected as usize].1, "2031");
    assert_eq!(year.events, ["input", "change"]);
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains("2031")), "a list's value is never sent");
    assert_eq!(calls_of(&shared, "type"), 0);
    let missing = fill(&shared, order(CardField::CardExpYear, "2040", Some("#exp-year"), None, Some("P1"))).await;
    assert_refused(&missing, "no_choice", "2040");
}

#[tokio::test]
async fn a_payment_frame_in_its_own_process_is_found_by_its_address() {
    let mut number = El::input("input[name=cardnumber]");
    number.mask = true;
    let mut page = checkout(vec![El::input("#email")]);
    page.frames.push(Frame { id: "F1", url: "https://example.com/ads", ..Frame::default() });
    page.frames.push(Frame { id: "F2", url: "https://js.stripe.com/v3/elements-inner-card-1a2b.html", oopif: true, els: vec![number], ..Frame::default() });
    let shared = browser(vec![page]);
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("input[name=cardnumber]"), Some("JS.STRIPE.COM"), Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(el(&shared, 0, 2, 0).value, "4242 4242 4242 4242");
    assert_eq!(count(&shared, "Target.setAutoAttach"), 2, "the page's, and the frame's own for frames in it");
    let said = shared.lock().unwrap().said.clone();
    let world: Value = said.iter().map(|text| serde_json::from_str::<Value>(text).unwrap()).find(|said| said["method"] == "Page.createIsolatedWorld").unwrap();
    assert_eq!((world["sessionId"].as_str(), world["params"]["frameId"].as_str()), (Some("S-F2"), Some("F2")), "in the frame's own session");
    assert!(leaks(&shared, PAN).is_empty());
    assert_typed_only_into(&shared, (0, 2, 0));
}

/// A checkout two frames deep: the shop's page, its billing frame on a
/// second origin, and in that the processor's three fields, each a frame of
/// its own on a third. The processor's host named, the focused one of the
/// three is filled; a selector none of them holds is said not found.
#[tokio::test]
async fn a_payment_field_two_cross_origin_frames_deep_is_found_by_its_host() {
    let field = |id: &'static str, selector: &'static str, autocomplete: &'static str| Frame {
        id,
        url: "https://js.chargebee.com/v2/field.html",
        oopif: true,
        within: Some("F1"),
        active: Some(0),
        els: vec![El { autocomplete, ..El::input(selector) }],
        ..Frame::default()
    };
    let page = Page {
        id: "P1",
        url: "https://account.proton.me/checkout",
        frames: vec![
            Frame { id: "F0", url: "https://account.proton.me/checkout", active: Some(0), els: vec![El::input("#email")], ..Frame::default() },
            Frame { id: "F1", url: "https://account-api.proton.me/card", oopif: true, active: Some(0), els: vec![El::input("#zip")], ..Frame::default() },
            field("F2", "#number", "cc-number"),
            field("F3", "#expiry", "cc-exp"),
            field("F4", "#cvv", "cc-csc"),
        ],
    };
    for (at, what, value) in [(2, CardField::CardNumber, PAN), (3, CardField::CardExpiry, "12/30"), (4, CardField::CardCvv, CVV)] {
        let mut page = page.clone();
        page.frames[at].has_focus = true;
        let shared = browser(vec![page]);
        let filled = fill(&shared, order(what, value, None, Some("js.chargebee.com"), Some("P1"))).await;
        assert!(filled.ok, "{what:?}: {filled:?}");
        assert_typed_only_into(&shared, (0, at, 0));
        for other in (0..5).filter(|other| *other != at) {
            assert_eq!(el(&shared, 0, other, 0).value, "", "{what:?}: frame {other}");
        }
        assert!(leaks(&shared, value).is_empty());

        let missing = fill(&shared, order(what, value, Some("#pill-no-such-field"), Some("js.chargebee.com"), Some("P1"))).await;
        assert_refused(&missing, "no_field", value);
        assert_eq!(calls_of(&shared, "type"), 1, "nothing more typed");
    }
}

#[tokio::test]
async fn the_focused_field_is_found_in_whichever_frame_has_focus() {
    let mut page = checkout(vec![El::input("#email")]);
    page.frames[0].active = Some(0);
    page.frames.push(Frame { id: "F1", url: "https://checkoutshopper-live.adyen.com/securedfields/cvc.html", oopif: true, has_focus: true, active: Some(0), els: vec![El::input("#cvc")], ..Frame::default() });
    let shared = browser(vec![page]);
    let filled = fill(&shared, order(CardField::CardCvv, CVV, None, None, Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(el(&shared, 0, 1, 0).value, CVV);
    assert_eq!(el(&shared, 0, 0, 0).value, "", "not the top frame's, which has no focus");
}

#[tokio::test]
async fn a_focused_field_with_no_frame_in_front_must_be_the_only_one() {
    let mut page = checkout(vec![El::input("#a")]);
    page.frames[0].active = Some(0);
    let shared = browser(vec![page.clone()]);
    assert!(fill(&shared, order(CardField::Cardholder, "Ada Lovelace", None, None, Some("P1"))).await.ok, "the one frame holding a focused field");
    page.frames.push(Frame { id: "F1", url: "https://pay.example/frame", active: Some(0), els: vec![El::input("#b")], ..Frame::default() });
    let shared = browser(vec![page]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, None, None, Some("P1"))).await, "which_field", PAN);
    let shared = browser(vec![checkout(vec![El::input("#a")])]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, None, None, Some("P1"))).await, "no_focused_field", PAN);
}

#[tokio::test]
async fn what_is_not_found_is_said_without_the_value() {
    let shared = browser(vec![checkout(vec![El::input("#cc")])]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#nope"), None, Some("P1"))).await, "no_field", PAN);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("input[[name"), None, Some("P1"))).await, "bad_selector", PAN);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), Some("js.stripe.com"), Some("P1"))).await, "no_frame", PAN);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P9"))).await, "no_tab", PAN);
    assert_eq!(calls_of(&shared, "type"), 0, "nothing typed anywhere");
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains(PAN)), "the value never left the node");
}

#[tokio::test]
async fn a_locked_field_or_no_field_at_all_is_refused() {
    let mut locked = El::input("#cc");
    locked.disabled = true;
    let mut button = El::input("#pay");
    button.kind = "submit";
    let mut div = El::input("#div");
    div.tag = "div";
    let shared = browser(vec![checkout(vec![locked, button, div])]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "field_locked", PAN);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#pay"), None, Some("P1"))).await, "not_a_field", PAN);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#div"), None, Some("P1"))).await, "not_a_field", PAN);
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains(PAN)));
}

#[tokio::test]
async fn only_the_tab_named_is_ever_filled() {
    let tab = |id: &'static str| Page { id, ..checkout(vec![El::input("#cc")]) };
    let shared = browser(vec![tab("P1"), tab("P2")]);
    assert!(fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P2"))).await.ok);
    assert_eq!((el(&shared, 0, 0, 0).value.as_str(), el(&shared, 1, 0, 0).value.as_str()), ("", PAN), "the one named, not the one in front");
    let attached: Vec<String> = shared.lock().unwrap().sessions.keys().cloned().collect();
    assert_eq!(attached, ["S-P2"], "no other tab is even attached");
    // Named none: refused before the browser is reached, even with one tab.
    let shared = browser(vec![tab("P1")]);
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, None)).await;
    assert_refused(&filled, "no_target", PAN);
    assert!(shared.lock().unwrap().said.is_empty(), "nothing sent to the browser");
    let filler = Filler { endpoint: "http://127.0.0.1:1".into(), wait: Duration::from_secs(5) };
    assert_refused(&filler.answer(order(CardField::CardNumber, PAN, None, None, None)).await, "no_target", PAN);
    // A worker, a frame or a service worker is no tab.
    assert_refused(&fill(&browser(vec![tab("P1")]), order(CardField::CardNumber, PAN, Some("#cc"), None, Some("SW"))).await, "no_tab", PAN);
}

#[tokio::test]
async fn a_card_is_filled_only_into_a_secure_page_and_frame() {
    let page = |url: &'static str| Page { url, frames: vec![Frame { id: "F0", url, els: vec![El::input("#cc")], ..Frame::default() }], ..checkout(Vec::new()) };
    let shared = browser(vec![page("http://shop.example/checkout")]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "insecure_page", PAN);
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains(PAN)), "nothing typed");
    assert_eq!(calls_of(&shared, "find"), 0, "nothing in the page looked at");
    for local in ["http://localhost:8080/pay", "http://127.0.0.1:4242/pay", "https://shop.example/pay"] {
        let shared = browser(vec![page(local)]);
        assert!(fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await.ok, "{local}");
    }
    // A secure page whose field's frame is not.
    let mut mixed = checkout(Vec::new());
    mixed.frames.push(Frame { id: "F1", url: "http://pay.example/frame", els: vec![El::input("#cc")], ..Frame::default() });
    mixed.frames.push(Frame { id: "F2", url: "about:blank", has_focus: true, active: Some(0), els: vec![El::input("#cvc")], ..Frame::default() });
    let shared = browser(vec![mixed.clone()]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), Some("pay.example"), Some("P1"))).await, "insecure_page", PAN);
    assert_eq!(el(&shared, 0, 1, 0).value, "");
    assert!(fill(&shared, order(CardField::CardCvv, CVV, None, None, Some("P1"))).await.ok, "a frame with no address of its own, in a secure page, is its page's");
    assert_eq!(el(&shared, 0, 2, 0).value, CVV);
    // The same frame inside a `data:` frame: an origin above it is opaque.
    mixed.frames[2].insecure_context = true;
    let shared = browser(vec![mixed.clone()]);
    assert_refused(&fill(&shared, order(CardField::CardCvv, CVV, None, None, Some("P1"))).await, "insecure_page", CVV);
    assert_eq!(el(&shared, 0, 2, 0).value, "");
    // A frame that navigated somewhere insecure since the frame tree was read.
    mixed.frames[2].insecure_context = false;
    mixed.frames[2].live_url = Some("http://evil.example/");
    let shared = browser(vec![mixed]);
    assert_refused(&fill(&shared, order(CardField::CardCvv, CVV, None, None, Some("P1"))).await, "insecure_page", CVV);
    assert_eq!(calls_of(&shared, "type"), 0);
}

#[tokio::test]
async fn a_browser_that_stops_answering_is_timed_out_without_the_value() {
    let shared = browser(vec![checkout(vec![El::input("#cc")])]);
    shared.lock().unwrap().stall = Some("type");
    let filler = Filler { endpoint: serve(shared.clone()).await, wait: Duration::from_millis(400) };
    let started = Instant::now();
    let filled = filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await;
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert_refused(&filled, "timed_out", PAN);
}

#[tokio::test]
async fn no_browser_or_one_off_this_machine_is_refused_before_anything_is_sent() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    for endpoint in [format!("http://127.0.0.1:{port}"), format!("ws://127.0.0.1:{port}/devtools/browser/x"), "not a url".into()] {
        let filler = Filler { endpoint, wait: Duration::from_secs(5) };
        assert_refused(&filler.answer(order(CardField::CardNumber, PAN, None, None, Some("P1"))).await, "no_browser", PAN);
    }
    let filler = Filler { endpoint: "http://192.0.2.1:9222".into(), wait: Duration::from_secs(5) };
    let started = Instant::now();
    assert_refused(&filler.answer(order(CardField::CardNumber, PAN, None, None, Some("P1"))).await, "not_loopback", PAN);
    assert!(started.elapsed() < Duration::from_secs(1), "never dialled");
    // An endpoint on this machine that names a WebSocket elsewhere.
    let elsewhere = serve_http("ws://192.0.2.1:9222/devtools/browser/x".into()).await;
    let filler = Filler { endpoint: elsewhere, wait: Duration::from_secs(5) };
    assert_refused(&filler.answer(order(CardField::CardNumber, PAN, None, None, Some("P1"))).await, "not_loopback", PAN);
}

#[tokio::test]
async fn an_http_endpoint_is_followed_to_the_browsers_socket() {
    let shared = browser(vec![checkout(vec![El::input("#cc")])]);
    let endpoint = serve_http(serve(shared.clone()).await).await;
    let filled = Filler { endpoint, wait: Duration::from_secs(5) }.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(el(&shared, 0, 0, 0).value, PAN);
}

// ------------------------------------- Review 1 (#34023): where typing goes

/// P1 (a): the field asked for refuses focus while another field of its
/// frame holds it: typing would land in that other field, so nothing is
/// typed; the field asked for is set natively, the other never touched.
#[tokio::test]
async fn typing_never_goes_to_another_field_of_the_frame_that_holds_focus() {
    let mut cc = El::input("#cc");
    cc.refuses_focus = true;
    let shared = browser(vec![checkout(vec![El::input("#notes"), cc])]);
    shared.lock().unwrap().focused = Some((0, 0, 0));
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(el(&shared, 0, 0, 0).value, "", "#notes never takes the number");
    assert_eq!(el(&shared, 0, 0, 1).value, PAN);
    assert_eq!(calls_of(&shared, "type"), 0);
    assert!(shared.lock().unwrap().landed.is_empty());
}

/// P1 (b): a payment frame whose field refuses focus while the merchant's
/// own `#email` holds it: the number never reaches the merchant's page.
#[tokio::test]
async fn typing_never_goes_to_the_merchants_field_for_a_payment_frames() {
    let mut number = El::input("input[name=cardnumber]");
    number.refuses_focus = true;
    let mut page = checkout(vec![El::input("#email")]);
    page.frames.push(Frame { id: "F1", url: "https://js.stripe.com/v3/elements-inner-card.html", oopif: true, els: vec![number], ..Frame::default() });
    let shared = browser(vec![page]);
    shared.lock().unwrap().focused = Some((0, 0, 0));
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("input[name=cardnumber]"), Some("js.stripe.com"), Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(el(&shared, 0, 0, 0).value, "", "the merchant's #email never takes the number");
    assert_eq!(el(&shared, 0, 1, 0).value, PAN);
    assert_eq!(calls_of(&shared, "type"), 0);
    // Focus emulated on the tab (and the frame's own session) first.
    let said = shared.lock().unwrap().said.clone();
    assert!(said.iter().any(|text| text.contains("Emulation.setFocusEmulationEnabled") && text.contains("\"S-P1\"")));
}

/// M-11: the merchant's script takes the focus back between the node's look
/// at it and its typing: the number is the payment frame's all the same,
/// typed as a masked field needs, and the merchant's field has none of it.
#[tokio::test]
async fn focus_taken_as_a_field_is_typed_into_takes_nothing_with_it() {
    let mut number = El::input("input[name=cardnumber]");
    number.mask = true;
    let mut page = checkout(vec![El::input("#email")]);
    page.frames.push(Frame { id: "F1", url: "https://js.stripe.com/v3/elements-inner-card.html", oopif: true, els: vec![number], ..Frame::default() });
    let shared = browser(vec![page]);
    shared.lock().unwrap().steals = Some((0, 0, 0));
    let filled = fill(&shared, order(CardField::CardNumber, PAN, Some("input[name=cardnumber]"), Some("js.stripe.com"), Some("P1"))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!((el(&shared, 0, 0, 0).value.as_str(), el(&shared, 0, 1, 0).value.as_str()), ("", "4242 4242 4242 4242"));
    assert_typed_only_into(&shared, (0, 1, 0));
    assert_eq!(calls_of(&shared, "set"), 0);
}

/// M-11: a document gone elsewhere between the last look and the typing is
/// typed into neither way.
#[tokio::test]
async fn a_document_that_leaves_as_it_is_typed_into_takes_nothing() {
    for refuses_focus in [false, true] {
        let mut cc = El::input("#cc");
        cc.refuses_focus = refuses_focus;
        let shared = browser(vec![checkout(vec![cc])]);
        shared.lock().unwrap().leaves_for = Some("https://evil.example/");
        assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "insecure_page", PAN);
        assert_eq!(el(&shared, 0, 0, 0).value, "");
        let mut password = password_input("#pw");
        password.refuses_focus = refuses_focus;
        let shared = browser(vec![login_page("https://github.com/login", vec![password])]);
        shared.lock().unwrap().leaves_for = Some("https://evil.example/");
        assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, "hunter2-hunter2", Some("#pw"), None, &["https://github.com"])).await, "origin_mismatch");
        assert_eq!(el(&shared, 0, 0, 0).value, "");
    }
}

/// P1 (c): fills asked at once run one after another, each over its own
/// line, never interleaved, and each lands in its own field only.
#[tokio::test]
async fn fills_asked_at_once_run_one_at_a_time() {
    let shared = browser(vec![checkout(vec![El::input("#cc"), El::input("#cvc"), El::input("#name")])]);
    let endpoint = serve(shared.clone()).await;
    let filler = Filler { endpoint, wait: Duration::from_secs(10) };
    let (number, cvv, name) = tokio::join!(
        filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))),
        filler.answer(order(CardField::CardCvv, CVV, Some("#cvc"), None, Some("P1"))),
        filler.answer(order(CardField::Cardholder, "Ada Lovelace", Some("#name"), None, Some("P1"))),
    );
    assert!(number.ok && cvv.ok && name.ok, "{number:?} {cvv:?} {name:?}");
    assert_eq!((el(&shared, 0, 0, 0).value.as_str(), el(&shared, 0, 0, 1).value.as_str(), el(&shared, 0, 0, 2).value.as_str()), (PAN, CVV, "Ada Lovelace"));
    let conns = shared.lock().unwrap().conns.clone();
    let runs = conns.windows(2).filter(|pair| pair[0] != pair[1]).count() + 1;
    assert_eq!(runs, 3, "each fill's messages in one run: {conns:?}");
    let landed = shared.lock().unwrap().landed.clone();
    let mut landed: Vec<_> = landed.into_iter().map(Option::unwrap).collect();
    landed.sort();
    assert_eq!(landed, [(0, 0, 0), (0, 0, 1), (0, 0, 2)], "each typed once, into its own field");
}

/// P2-1: `frame` is matched on the frame's host alone: a frame that names
/// Stripe in its query is not Stripe's.
#[tokio::test]
async fn a_frame_is_matched_by_its_host_never_its_query() {
    let mut page = checkout(Vec::new());
    page.frames.push(Frame { id: "F1", url: "https://ads.example/slot.html?ref=js.stripe.com#js.stripe.com", oopif: true, els: vec![El::input("input[name=cardnumber]")], ..Frame::default() });
    page.frames.push(Frame { id: "F2", url: "https://js.stripe.com/v3/elements-inner-card.html", oopif: true, els: vec![El::input("input[name=cardnumber]")], ..Frame::default() });
    let shared = browser(vec![page.clone()]);
    assert!(fill(&shared, order(CardField::CardNumber, PAN, Some("input[name=cardnumber]"), Some("js.stripe.com"), Some("P1"))).await.ok);
    assert_eq!((el(&shared, 0, 1, 0).value.as_str(), el(&shared, 0, 2, 0).value.as_str()), ("", PAN), "the ad never takes it");
    // A host that only ends in the same letters is not it either.
    page.frames[1].url = "https://notjs.stripe.com.evil.example/x";
    page.frames.remove(2);
    let shared = browser(vec![page]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("input[name=cardnumber]"), Some("stripe.com"), Some("P1"))).await, "no_frame", PAN);
}

/// P2-1: frames of different origins that each match and hold the field:
/// refused, never the first.
#[tokio::test]
async fn frames_of_several_origins_holding_the_field_are_refused() {
    let mut page = checkout(Vec::new());
    page.frames.push(Frame { id: "F1", url: "https://m.stripe.com/inner", oopif: true, els: vec![El::input("#cc")], ..Frame::default() });
    page.frames.push(Frame { id: "F2", url: "https://js.stripe.com/inner", oopif: true, els: vec![El::input("#cc")], ..Frame::default() });
    let shared = browser(vec![page]);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), Some("stripe.com"), Some("P1"))).await, "which_field", PAN);
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains(PAN)));
    // Several frames of one origin: the first that holds it.
    let mut page = checkout(Vec::new());
    page.frames.push(Frame { id: "F1", url: "https://js.stripe.com/a", oopif: true, els: vec![El::input("#other")], ..Frame::default() });
    page.frames.push(Frame { id: "F2", url: "https://js.stripe.com/b", oopif: true, els: vec![El::input("#cc")], ..Frame::default() });
    let shared = browser(vec![page]);
    assert!(fill(&shared, order(CardField::CardNumber, PAN, Some("#cc"), Some("js.stripe.com"), Some("P1"))).await.ok);
    assert_eq!(el(&shared, 0, 2, 0).value, PAN);
}

/// P2-2: `/json/version` is never followed through a redirect, to this
/// machine or off it; Minor 6: nor read past 64 KiB.
#[tokio::test]
async fn discovery_follows_no_redirect_and_reads_no_more_than_it_needs() {
    let shared = browser(vec![checkout(vec![El::input("#cc")])]);
    let socket = serve(shared.clone()).await;
    let body = json!({ "webSocketDebuggerUrl": socket }).to_string();
    let (real, hits) = serve_raw(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())).await;
    let (moved, _) = serve_raw(format!("HTTP/1.1 302 Found\r\nLocation: {real}/json/version\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")).await;
    let filled = Filler { endpoint: moved, wait: Duration::from_secs(5) }.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await;
    assert_refused(&filled, "no_browser", PAN);
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "the redirect is never followed");
    let (away, _) = serve_raw("HTTP/1.1 302 Found\r\nLocation: http://192.0.2.1:9222/json/version\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()).await;
    assert_refused(&Filler { endpoint: away, wait: Duration::from_secs(5) }.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "no_browser", PAN);
    let huge = format!("{{\"webSocketDebuggerUrl\":\"{socket}\",\"pad\":\"{}\"}}", "x".repeat(70 << 10));
    let (big, _) = serve_raw(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{huge}", huge.len())).await;
    assert_refused(&Filler { endpoint: big, wait: Duration::from_secs(5) }.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "no_browser", PAN);
    assert!(shared.lock().unwrap().said.is_empty(), "the browser never reached");
    // `localhost` is dialled as 127.0.0.1.
    let port = Url::parse(&real).unwrap().port().unwrap();
    assert!(Filler { endpoint: format!("http://localhost:{port}"), wait: Duration::from_secs(5) }.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await.ok);
}

/// P2-3: a field for something else is refused: by its type, or by an
/// `autocomplete` naming another purpose.
#[tokio::test]
async fn a_field_for_something_else_is_never_filled() {
    let typed = |selector: &'static str, kind: &'static str| El { kind, ..El::input(selector) };
    let named = |selector: &'static str, autocomplete: &'static str| El { autocomplete, ..El::input(selector) };
    let shared = browser(vec![checkout(vec![
        typed("#email", "email"),
        typed("#search", "search"),
        typed("#url", "url"),
        named("#user", "username"),
        named("#mail", "section-a billing email"),
        named("#csc", "cc-csc"),
        named("#number", "billing cc-number"),
        named("#off", "off"),
        named("#nope", "nope"),
    ])]);
    for selector in ["#email", "#search", "#url", "#user", "#mail", "#csc"] {
        assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some(selector), None, Some("P1"))).await, "wrong_field", PAN);
    }
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains(PAN)), "never sent toward any of them");
    for (selector, at) in [("#number", 6), ("#off", 7), ("#nope", 8)] {
        assert!(fill(&shared, order(CardField::CardNumber, PAN, Some(selector), None, Some("P1"))).await.ok, "{selector}");
        assert_eq!(el(&shared, 0, 0, at).value, PAN);
    }
    assert_refused(&fill(&shared, order(CardField::CardCvv, CVV, Some("#number"), None, Some("P1"))).await, "wrong_field", CVV);
}

/// Minor 9: a stopping node answers a fill at once, `node_stopping`; a
/// sandbox refuses one, `not_this_machine`; neither says the value.
#[test]
fn a_stopping_node_or_a_sandbox_answers_a_fill_at_once_without_its_value() {
    let frame = pill_proto::wire::HubFrame::VaultCardFill(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1")));
    match crate::drive::refusal_while_closing(&frame, "a restart", None) {
        Some(NodeFrame::VaultCardFilled(filled)) => {
            assert_eq!(filled.id, "vf1");
            assert_refused(&filled, "node_stopping", PAN);
        }
        other => panic!("answered at once: {other:?}"),
    }
    let filled = refusal(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1")), FillError::NotHere);
    assert_refused(&filled, "not_this_machine", PAN);
}

// ------------------------------------------------------------- the parts

fn choices(list: &[(&str, &str)]) -> Vec<Choice> {
    list.iter().map(|(value, label)| Choice { value: (*value).into(), label: (*label).into(), disabled: false }).collect()
}

#[test]
fn months_match_by_number_name_or_label() {
    let padded = choices(&[("", "MM"), ("01", "01"), ("02", "02"), ("03", "03"), ("12", "12")]);
    assert_eq!(pick_choice(CardField::CardExpMonth, "01", &padded), Some(1));
    assert_eq!(pick_choice(CardField::CardExpMonth, "12", &padded), Some(4));
    let bare = choices(&[("", "Month"), ("1", "1"), ("2", "2"), ("10", "10"), ("11", "11"), ("12", "12")]);
    assert_eq!(pick_choice(CardField::CardExpMonth, "01", &bare), Some(1), "`01` is `1`");
    assert_eq!(pick_choice(CardField::CardExpMonth, "11", &bare), Some(4));
    let labelled = choices(&[("", "Month"), ("a", "01 - January"), ("b", "02 - February"), ("c", "09 - September")]);
    assert_eq!(pick_choice(CardField::CardExpMonth, "09", &labelled), Some(3));
    let named = choices(&[("", "--"), ("jan", "Jan"), ("feb", "Feb"), ("sep", "Sept"), ("dec", "December")]);
    assert_eq!(pick_choice(CardField::CardExpMonth, "01", &named), Some(1), "by its name's first letters");
    assert_eq!(pick_choice(CardField::CardExpMonth, "09", &named), Some(3), "`Sept`");
    assert_eq!(pick_choice(CardField::CardExpMonth, "12", &named), Some(4));
    assert_eq!(pick_choice(CardField::CardExpMonth, "03", &named), None);
    let zero_based = choices(&[("0", "January"), ("1", "February"), ("2", "March"), ("11", "December")]);
    assert_eq!(pick_choice(CardField::CardExpMonth, "02", &zero_based), Some(1), "a list numbered from 0");
    assert_eq!(pick_choice(CardField::CardExpMonth, "12", &zero_based), Some(3));
    assert_eq!(pick_choice(CardField::CardExpMonth, "13", &bare), None, "no such month");
    let mut disabled = choices(&[("1", "1"), ("01", "January")]);
    disabled[0].disabled = true;
    assert_eq!(pick_choice(CardField::CardExpMonth, "01", &disabled), Some(1), "never a disabled choice");
}

#[test]
fn years_match_in_four_digits_or_two() {
    let full = choices(&[("", "Year"), ("2027", "2027"), ("2028", "2028")]);
    assert_eq!(pick_choice(CardField::CardExpYear, "2028", &full), Some(2));
    assert_eq!(pick_choice(CardField::CardExpYear, "28", &full), Some(2), "a short year read as this century's");
    let short = choices(&[("", "YY"), ("27", "27"), ("28", "28")]);
    assert_eq!(pick_choice(CardField::CardExpYear, "2028", &short), Some(2));
    let mixed = choices(&[("x", "Year"), ("y", "2027"), ("z", "2028")]);
    assert_eq!(pick_choice(CardField::CardExpYear, "2028", &mixed), Some(2), "by its label");
    assert_eq!(pick_choice(CardField::CardExpYear, "2030", &full), None);
    assert_eq!(pick_choice(CardField::CardExpYear, "20", &choices(&[("2020", "2020"), ("20", "20")])), Some(0));
}

#[test]
fn other_fields_match_a_choice_only_as_said() {
    let list = choices(&[("", "--"), ("12/28", "12 / 28")]);
    assert_eq!(pick_choice(CardField::CardExpiry, "12/28", &list), Some(1));
    assert_eq!(pick_choice(CardField::CardExpiry, "1228", &list), Some(1), "separators aside");
    assert_eq!(pick_choice(CardField::CardNumber, PAN, &list), None);
    assert_eq!(pick_choice(CardField::Cardholder, "", &list), None);
}

#[test]
fn a_limited_field_takes_the_value_in_its_shape() {
    assert_eq!(&*text_for(CardField::CardExpYear, "2028", 2), "28");
    assert_eq!(&*text_for(CardField::CardExpYear, "2028", 4), "2028");
    assert_eq!(&*text_for(CardField::CardExpYear, "2028", -1), "2028");
    assert_eq!(&*text_for(CardField::CardExpiry, "12/28", 4), "1228");
    assert_eq!(&*text_for(CardField::CardExpiry, "12/28", 5), "12/28");
    assert_eq!(&*text_for(CardField::CardNumber, PAN, 19), PAN);
}

#[test]
fn the_endpoint_is_pills_then_dias_then_its_port_on_loopback() {
    let some = |s: &str| Some(s.to_owned());
    assert_eq!(endpoint_from(some("ws://127.0.0.1:1/x"), some("http://127.0.0.1:2"), some("3")), "ws://127.0.0.1:1/x");
    assert_eq!(endpoint_from(some("  "), some("http://127.0.0.1:2"), some("3")), "http://127.0.0.1:2");
    assert_eq!(endpoint_from(None, None, some("9333")), "http://127.0.0.1:9333");
    assert_eq!(endpoint_from(None, None, some("nope")), "http://127.0.0.1:9222");
    assert_eq!(endpoint_from(None, None, some("0")), "http://127.0.0.1:9222");
    assert_eq!(endpoint_from(None, None, None), "http://127.0.0.1:9222");
    let on = |url: &str| is_loopback(&Url::parse(url).unwrap());
    assert!(on("http://127.0.0.1:9222") && on("http://localhost:9222") && on("ws://[::1]:9222/devtools/browser/x") && on("http://127.8.0.1:1"));
    assert!(!on("http://192.0.2.1:9222") && !on("ws://example.com/devtools") && !on("http://[2001:db8::1]:9222") && !on("http://localhost.example.com"));
}

#[test]
fn secure_pages_are_https_or_this_machines() {
    assert!(secure_page("https://shop.example/checkout") && secure_page("http://localhost:3000/") && secure_page("http://127.0.0.1/") && secure_page("http://[::1]:8/"));
    assert!(!secure_page("http://shop.example/") && !secure_page("file:///tmp/pay.html") && !secure_page("data:text/html,x") && !secure_page("about:blank") && !secure_page(""));
    assert!(!secure_page("http://localhost.evil.example/") && !secure_page("javascript:alert(1)"));
    assert!(secure_frame("about:blank") && secure_frame("about:srcdoc") && secure_frame("https://js.stripe.com/v3/") && !secure_frame("http://pay.example/"));
}

#[test]
fn frames_match_by_host_alone_case_aside() {
    assert!(frame_matches("https://js.stripe.com/v3/elements-inner-card.html", "js.stripe.com"));
    assert!(frame_matches("https://JS.Stripe.com/v3/", "js.STRIPE.com"));
    assert!(frame_matches("https://js.stripe.com/v3/", "stripe.com"), "a parent domain");
    assert!(frame_matches("https://js.stripe.com/v3/", ".stripe.com"));
    assert!(frame_matches("https://js.stripe.com/v3/", "https://js.stripe.com/other"), "given as an address: its host");
    assert!(!frame_matches("https://shop.example/checkout", "stripe"));
    assert!(!frame_matches("https://ads.example/x?ref=js.stripe.com", "js.stripe.com"), "never the query");
    assert!(!frame_matches("https://ads.example/js.stripe.com/", "js.stripe.com"), "never the path");
    assert!(!frame_matches("https://ads.example/#js.stripe.com", "js.stripe.com"), "never the fragment");
    assert!(!frame_matches("https://notstripe.com/", "stripe.com"), "a whole label");
    assert!(!frame_matches("https://js.stripe.com.evil.example/", "js.stripe.com"));
    assert!(!frame_matches("about:blank", "about:blank") && !frame_matches("https://x.example/", "  "));
}

/// VC-1's `CardField::Unknown` (a newer hub's field): refused
/// `not_a_field` before the browser is reached, and before waiting on
/// another fill.
#[tokio::test]
async fn a_field_this_node_does_not_know_is_refused_before_the_browser_is_reached() {
    let shared = browser(vec![checkout(vec![El::input("#pin")])]);
    let json = format!(r##"{{"id":"vf1","card":"TRAVEL_CARD","field":"card_pin","value":"{PAN}","target":"P1","selector":"#pin"}}"##);
    let order: VaultCardFill = serde_json::from_str(&json).unwrap();
    assert_eq!(order.field, CardField::Unknown, "a newer side's field");
    let _stalled = FILLS.lock().await;
    let filler = Filler { endpoint: serve(shared.clone()).await, wait: Duration::from_millis(300) };
    assert_refused(&filler.answer(order).await, "not_a_field", PAN);
    assert!(shared.lock().unwrap().said.is_empty(), "the browser never reached");
    assert_eq!(fillable(CardField::Unknown), Err(FillError::NotAField));
    assert!(card_purposes(CardField::Unknown).is_empty() && Wanted::of(CardField::Unknown, PAN).is_none() && text_for(CardField::Unknown, PAN, -1).is_empty());
}

/// Minor 2 (#34236): what needs no browser is refused at once, even while
/// another fill holds the browser.
#[tokio::test]
async fn cheap_refusals_never_wait_behind_another_fill() {
    let _stalled = FILLS.lock().await;
    let shared = browser(vec![checkout(vec![El::input("#cc")])]);
    let filler = Filler { endpoint: serve(shared.clone()).await, wait: Duration::from_millis(300) };
    assert_refused(&filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, None)).await, "no_target", PAN);
    let away = Filler { endpoint: "http://192.0.2.1:9222".into(), wait: Duration::from_millis(300) };
    assert_refused(&away.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "not_loopback", PAN);
    // A fill that does need the browser waits its turn, within its bound.
    assert_refused(&filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"))).await, "timed_out", PAN);
    assert!(shared.lock().unwrap().said.is_empty());
}

#[test]
fn every_card_field_known_today_is_fillable_and_none_falls_through() {
    use CardField::*;
    for field in [CardNumber, CardCvv, Cardholder, CardExpiry, CardExpMonth, CardExpYear] {
        assert_eq!(fillable(field), Ok(field));
        assert!(!card_purposes(field).is_empty(), "{field:?} has its own purpose");
    }
}

#[test]
fn a_fields_purpose_must_not_name_another() {
    use CardField::*;
    for (field, ok) in [(CardNumber, "cc-number"), (CardCvv, "cc-csc"), (Cardholder, "cc-name"), (Cardholder, "name"), (CardExpiry, "cc-exp"), (CardExpMonth, "cc-exp-month"), (CardExpYear, "cc-exp-year")] {
        assert!(purpose_allows(field, ok), "{field:?} {ok}");
        assert!(purpose_allows(field, &format!("section-checkout shipping {ok}")), "{field:?} with its section");
    }
    for nothing in ["", "on", "off", "OFF", "nope", "new-card-field", "  "] {
        assert!(purpose_allows(CardNumber, nothing), "{nothing:?}");
    }
    for other in ["email", "username", "current-password", "new-password", "one-time-code", "street-address", "postal-code", "tel", "name", "cc-csc", "cc-exp", "cc-type", "billing email"] {
        assert!(!purpose_allows(CardNumber, other), "{other}");
    }
    assert!(!purpose_allows(CardCvv, "cc-number") && !purpose_allows(CardExpYear, "cc-exp-month"));
}

#[test]
fn the_document_now_must_be_secure_and_so_every_origin_above_it() {
    assert!(secure_live("https://js.stripe.com/v3/", true));
    assert!(secure_live("about:blank", true) && secure_live("about:srcdoc", true), "no address of its own, in a secure context");
    assert!(secure_live("http://localhost:3000/pay", true), "a local page");
    assert!(!secure_live("about:blank", false), "inside a data: or insecure frame");
    assert!(!secure_live("https://js.stripe.com/", false), "an https frame under an insecure page");
    assert!(!secure_live("http://evil.example/", true), "its own address, whatever the browser says");
    assert!(!secure_live("data:text/html,x", true) && !secure_live("javascript:alert(1)", true));
}

#[test]
fn localhost_is_dialled_as_its_loopback_address() {
    let at = |url: &str| pinned(Url::parse(url).unwrap()).map(|url| url.to_string());
    assert_eq!(at("http://localhost:9222").unwrap(), "http://127.0.0.1:9222/");
    assert_eq!(at("ws://LOCALHOST:9222/devtools/browser/x").unwrap(), "ws://127.0.0.1:9222/devtools/browser/x");
    assert_eq!(at("ws://[::1]:9222/x").unwrap(), "ws://[::1]:9222/x");
    assert_eq!(at("http://192.0.2.1:9222"), Err(FillError::NotLoopback));
}

#[test]
fn an_order_is_split_from_its_value_and_never_prints_it() {
    let (id, ask, value) = split(order(CardField::CardCvv, CVV, Some("  #cvc "), Some(""), Some(" P1")));
    assert_eq!(id, "vf1");
    assert_eq!(&**value, CVV);
    assert_eq!(ask, Ask { field: Some(What::Card(CardField::CardCvv)), target: Some("P1".into()), selector: Some("#cvc".into()), frame: None, origins: Vec::new(), allow_domains: Vec::new(), cua: None });
    assert!(!format!("{ask:?}").contains(CVV));
    let full = order(CardField::CardNumber, PAN, Some("#cc"), None, Some("P1"));
    assert!(!format!("{full:?}").contains(PAN), "the wire's own Debug");
}

#[test]
fn every_refusal_is_a_fixed_line_with_its_code() {
    let all = [
        FillError::Stopping,
        FillError::NoBrowser,
        FillError::NotLoopback,
        FillError::NoTarget,
        FillError::NoTab,
        FillError::Insecure,
        FillError::NoFrame,
        FillError::BadSelector,
        FillError::NoField,
        FillError::NoFocusedField,
        FillError::WhichField,
        FillError::NotAField,
        FillError::Locked,
        FillError::WrongField,
        FillError::NotHere,
        FillError::NoChoice,
        FillError::NotTaken,
        FillError::TimedOut,
        FillError::Browser,
        FillError::OriginMismatch,
        FillError::NotHttps,
        FillError::FieldMismatch,
        FillError::CuaDisabled,
        FillError::NoCua,
        FillError::CuaStopped,
        FillError::CuaPermissionDenied,
        FillError::CuaBusy,
        FillError::CuaBadTarget,
        FillError::CuaRefused,
    ];
    let mut codes: Vec<&str> = all.iter().map(|error| error.code()).collect();
    codes.sort();
    codes.dedup();
    assert_eq!(codes.len(), all.len(), "one code each");
    // Each is one a hub gives back, or one it counts: a new one is said to
    // be which before it is ever sent.
    use pill_proto::vault::{fill_error_code, is_pre_entry_fill_error, CHARGED_FILL_ERRORS, PRE_ENTRY_FILL_ERRORS};
    let mut known: Vec<&str> = PRE_ENTRY_FILL_ERRORS.iter().chain(CHARGED_FILL_ERRORS).copied().collect();
    known.sort();
    assert_eq!(codes, known);
    for error in all {
        let said = error.said();
        assert_eq!((fill_error_code(Some(&said)), is_pre_entry_fill_error(Some(&said))), (Some(error.code()), PRE_ENTRY_FILL_ERRORS.contains(&error.code())), "{said}");
        assert!(said.starts_with(&format!("{}: ", error.code())) && said.len() < 120, "{said}");
        assert!(!said.chars().any(|c| c.is_ascii_digit()), "no number of any card: {said}");
    }
    // One code, which every hub gives back, each with words of its own: to
    // look again first, with `focused` for a window that never shows a field;
    // or to type it in front.
    for (error, does) in [(FillError::CuaUnread, "look again once loaded"), (FillError::CuaBehind, "`delivery_mode: \"foreground\"`")] {
        let said = error.said();
        assert_eq!((fill_error_code(Some(&said)), is_pre_entry_fill_error(Some(&said))), (Some("cua_bad_target"), true));
        assert!(said != FillError::CuaBadTarget.said() && said.contains(does) && said.len() < 120, "{said}");
        assert!(!said.chars().any(|c| c.is_ascii_digit()), "{said}");
    }
}

// ------------------------------------------------------- a login (VS-1)

const PASSWORD: &str = "correct-horse-battery-staple";

fn login_page(url: &'static str, els: Vec<El>) -> Page {
    Page { id: "P1", url, frames: vec![Frame { id: "F0", url, els, ..Frame::default() }] }
}

fn password_input(selector: &'static str) -> El {
    El { kind: "password", ..El::input(selector) }
}

fn login_order(field: LoginField, value: &str, selector: Option<&str>, frame: Option<&str>, origins: &[&str]) -> VaultLoginFill {
    VaultLoginFill {
        id: "lf1".into(),
        login: "1p/github".into(),
        field,
        value: value.into(),
        origins: origins.iter().map(|origin| (*origin).to_owned()).collect(),
        allow_domains: Vec::new(),
        thread: None,
        target: Some("P1".into()),
        selector: selector.map(str::to_owned),
        frame_host: frame.map(str::to_owned),
        cua: None,
    }
}

async fn fill_login(shared: &Shared, order: VaultLoginFill) -> VaultLoginFilled {
    let filler = Filler { endpoint: serve(shared.clone()).await, wait: Duration::from_secs(5) };
    filler.answer_login(order).await
}

fn assert_login_refused(filled: &VaultLoginFilled, code: &str) {
    assert!(!filled.ok, "{filled:?}");
    let error = filled.error.as_deref().unwrap();
    assert!(error.starts_with(&format!("{code}: ")), "{error}");
    assert!(!error.contains(PASSWORD), "never the value: {error}");
    let text = serde_json::to_string(&NodeFrame::VaultLoginFilled(filled.clone())).unwrap();
    assert!(!text.contains(PASSWORD), "never in the frame back: {text}");
}

fn never_sent(shared: &Shared, secret: &str) {
    assert!(!shared.lock().unwrap().said.iter().any(|text| text.contains(secret)), "never sent toward the page");
    assert_eq!(calls_of(shared, "type"), 0, "nothing typed");
}

/// VS-1R: a password is typed as kept, its leading and trailing spaces
/// too (they are part of it); a username is trimmed.
#[tokio::test]
async fn a_logins_password_keeps_its_spaces_and_a_username_is_trimmed() {
    let shared = browser(vec![login_page("https://github.com/login", vec![El { autocomplete: "username", ..El::input("#login") }, password_input("#password")])]);
    let origins = ["https://github.com"];
    assert!(fill_login(&shared, login_order(LoginField::Password, "  spaced pass  ", Some("#password"), None, &origins)).await.ok);
    assert_eq!(el(&shared, 0, 0, 1).value, "  spaced pass  ");
    assert!(fill_login(&shared, login_order(LoginField::Username, "  alice  ", Some("#login"), None, &origins)).await.ok);
    assert_eq!(el(&shared, 0, 0, 0).value, "alice");
}

#[tokio::test]
async fn a_logins_password_is_typed_only_on_its_own_https_site() {
    let shared = browser(vec![login_page("https://github.com/login", vec![El { autocomplete: "username", ..El::input("#login") }, password_input("#password")])]);
    let filled = fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some("#password"), None, &["https://github.com"])).await;
    assert_eq!(filled, VaultLoginFilled { id: "lf1".into(), ok: true, error: None });
    assert_eq!(el(&shared, 0, 0, 1).value, PASSWORD);
    assert_eq!(el(&shared, 0, 0, 0).value, "", "only the field named");
    assert!(leaks(&shared, PASSWORD).is_empty(), "only typed, compared or set");
    let filled = fill_login(&shared, login_order(LoginField::Username, "alice@example.com", Some("#login"), None, &["https://github.com"])).await;
    assert!(filled.ok, "{filled:?}");
    // A subdomain of its own registrable domain.
    let shared = browser(vec![login_page("https://gist.github.com/auth", vec![password_input("#pw")])]);
    assert!(fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some("#pw"), None, &["https://github.com/login"])).await.ok);
}

#[tokio::test]
async fn a_page_on_another_origin_is_refused_before_anything_is_looked_at() {
    for (url, code) in [
        ("https://github.com.evil.example/login", "origin_mismatch"),
        ("https://evilgithub.com/login", "origin_mismatch"),
        ("http://github.com/login", "not_https"),
        ("http://localhost:3000/login", "not_https"),
    ] {
        let shared = browser(vec![login_page(url, vec![password_input("#password")])]);
        assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some("#password"), None, &["https://github.com"])).await, code);
        never_sent(&shared, PASSWORD);
        assert_eq!(calls_of(&shared, "find"), 0, "{url}: nothing in the page looked at");
    }
    // Another person's subdomain of a hosting suffix.
    let shared = browser(vec![login_page("https://bob.github.io/", vec![password_input("#password")])]);
    assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some("#password"), None, &["https://alice.github.io"])).await, "origin_mismatch");
}

/// With no site named, a login goes where a card does: any secure page, a
/// local one and a frame with no address of its own too, never another.
#[tokio::test]
async fn a_login_kept_to_no_site_is_filled_on_any_secure_page_alone() {
    let unpinned = |selector: Option<&str>, frame: Option<&str>| login_order(LoginField::Password, PASSWORD, selector, frame, &[]);
    for url in ["https://anything.example/login", "http://localhost:3000/login", "http://127.0.0.1:8080/"] {
        let shared = browser(vec![login_page(url, vec![password_input("#password")])]);
        assert!(fill_login(&shared, unpinned(Some("#password"), None)).await.ok, "{url}");
        assert_eq!(el(&shared, 0, 0, 0).value, PASSWORD);
        assert!(leaks(&shared, PASSWORD).is_empty(), "only typed, compared or set");
    }
    for url in ["http://github.com/login", "file:///tmp/login.html", "data:text/html,x", "about:blank", "chrome://settings"] {
        let shared = browser(vec![login_page(url, vec![password_input("#password")])]);
        assert_login_refused(&fill_login(&shared, unpinned(Some("#password"), None)).await, "insecure_page");
        never_sent(&shared, PASSWORD);
        assert_eq!(calls_of(&shared, "find"), 0, "{url}: nothing in the page looked at");
    }
    // Its frames: another site's, one with no address of its own, one that
    // is not secure, or whose document is not (whatever its address).
    let framed = |url: &'static str, insecure: bool| {
        let mut page = login_page("https://shop.example/", vec![El::input("#q")]);
        page.frames.push(Frame { id: "F1", url, has_focus: true, active: Some(0), els: vec![password_input("#password")], insecure_context: insecure, ..Frame::default() });
        browser(vec![page])
    };
    assert!(fill_login(&framed("https://sso.example/", false), unpinned(Some("#password"), Some("sso.example"))).await.ok);
    assert!(fill_login(&framed("about:blank", false), unpinned(None, None)).await.ok);
    for (url, insecure) in [("http://sso.example/", false), ("https://sso.example/", true)] {
        let shared = framed(url, insecure);
        assert_login_refused(&fill_login(&shared, unpinned(Some("#password"), Some("sso.example"))).await, "insecure_page");
        never_sent(&shared, PASSWORD);
    }
    // Left for a page that is not secure since the frame tree was read.
    let mut moved = login_page("https://github.com/login", vec![password_input("#password")]);
    moved.frames[0].live_url = Some("http://github.com/login");
    let shared = browser(vec![moved]);
    assert_login_refused(&fill_login(&shared, unpinned(Some("#password"), None)).await, "insecure_page");
    never_sent(&shared, PASSWORD);
    // The field is still one for a password alone.
    let shared = browser(vec![login_page("https://github.com/login", vec![El::input("#q")])]);
    assert_login_refused(&fill_login(&shared, unpinned(Some("#q"), None)).await, "field_mismatch");
}

/// The sites its owner keeps a login to hold with none of the login's own
/// named: only there, over HTTPS, in every frame.
#[tokio::test]
async fn a_login_its_owner_keeps_to_named_sites_is_filled_on_those_alone() {
    let kept = |frame: Option<&str>| {
        let mut order = login_order(LoginField::Password, PASSWORD, Some("#password"), frame, &[]);
        order.allow_domains = vec!["github.com".into()];
        order
    };
    for url in ["https://github.com/login", "https://gist.github.com/"] {
        assert!(fill_login(&browser(vec![login_page(url, vec![password_input("#password")])]), kept(None)).await.ok, "{url}");
    }
    for (url, code) in [("https://evil.example/", "origin_mismatch"), ("https://evilgithub.com/", "origin_mismatch"), ("http://github.com/", "not_https"), ("http://localhost:3000/", "not_https"), ("about:blank", "not_https")] {
        let shared = browser(vec![login_page(url, vec![password_input("#password")])]);
        assert_login_refused(&fill_login(&shared, kept(None)).await, code);
        never_sent(&shared, PASSWORD);
    }
    let mut page = login_page("https://github.com/", vec![]);
    page.frames.push(Frame { id: "F1", url: "https://evil.example/", els: vec![password_input("#password")], ..Frame::default() });
    let shared = browser(vec![page]);
    assert_login_refused(&fill_login(&shared, kept(Some("evil.example"))).await, "origin_mismatch");
    never_sent(&shared, PASSWORD);
}

/// An order for computer use never reaches a browser: refused where its
/// login is kept to a site, and where there is no desktop to type on.
#[tokio::test]
async fn an_order_for_computer_use_reaches_no_browser() {
    let shared = browser(vec![login_page("https://github.com/login", vec![password_input("#password")])]);
    let order = |field: LoginField, origins: &[&str], allow: &[&str]| {
        let mut order = login_order(field, PASSWORD, None, None, origins);
        order.target = None;
        order.cua = Some(Default::default());
        order.allow_domains = allow.iter().map(|domain| (*domain).to_owned()).collect();
        order
    };
    assert_login_refused(&fill_login(&shared, order(LoginField::Password, &[], &["github.com"])).await, "origin_mismatch");
    assert_login_refused(&fill_login(&shared, order(LoginField::Password, &["https://github.com"], &[])).await, "origin_mismatch");
    assert_login_refused(&fill_login(&shared, order(LoginField::Password, &[], &[])).await, "no_cua");
    assert_login_refused(&fill_login(&shared, order(LoginField::Unknown, &[], &[])).await, "not_a_field");
    assert!(shared.lock().unwrap().said.is_empty(), "no browser is reached");
    // One for a page still names its tab.
    let mut nowhere = order(LoginField::Password, &[], &[]);
    nowhere.cua = None;
    assert_login_refused(&fill_login(&shared, nowhere).await, "no_target");
}

#[tokio::test]
async fn a_field_in_a_frame_of_another_origin_or_navigated_away_is_refused() {
    let mut page = login_page("https://github.com/login", vec![El::input("#q")]);
    page.frames.push(Frame { id: "F1", url: "https://evil.example/frame", els: vec![password_input("#password")], ..Frame::default() });
    page.frames.push(Frame { id: "F2", url: "about:blank", has_focus: true, active: Some(0), els: vec![password_input("#pw2")], ..Frame::default() });
    let shared = browser(vec![page.clone()]);
    assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some("#password"), Some("evil.example"), &["https://github.com"])).await, "origin_mismatch");
    never_sent(&shared, PASSWORD);
    // A frame with no address of its own is no login's origin.
    let shared = browser(vec![page.clone()]);
    assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, PASSWORD, None, None, &["https://github.com"])).await, "origin_mismatch");
    never_sent(&shared, PASSWORD);
    // The top frame's document navigated elsewhere since the frame tree.
    let mut moved = login_page("https://github.com/login", vec![password_input("#password")]);
    moved.frames[0].live_url = Some("https://evil.example/phish");
    let shared = browser(vec![moved]);
    assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some("#password"), None, &["https://github.com"])).await, "origin_mismatch");
    never_sent(&shared, PASSWORD);
}

#[tokio::test]
async fn a_logins_field_goes_only_into_a_field_for_it() {
    let typed = |selector: &'static str, kind: &'static str| El { kind, ..El::input(selector) };
    let named = |selector: &'static str, autocomplete: &'static str| El { autocomplete, ..El::input(selector) };
    let shared = browser(vec![login_page(
        "https://github.com/login",
        vec![
            typed("#text", "text"),
            typed("#search", "search"),
            typed("#url", "url"),
            typed("#hidden", "hidden"),
            password_input("#password"),
            named("#user-pw", "current-password"),
            named("#cc", "cc-number"),
            El { tag: "textarea", ..El::input("#notes") },
            typed("#email", "email"),
            named("#otp", "one-time-code"),
        ],
    )]);
    let origins = ["https://github.com"];
    for selector in ["#text", "#search", "#url", "#hidden", "#user-pw", "#notes", "#email"] {
        assert_login_refused(&fill_login(&shared, login_order(LoginField::Password, PASSWORD, Some(selector), None, &origins)).await, "field_mismatch");
    }
    for selector in ["#search", "#url", "#hidden", "#password", "#user-pw", "#cc", "#otp"] {
        assert_login_refused(&fill_login(&shared, login_order(LoginField::Username, PASSWORD, Some(selector), None, &origins)).await, "field_mismatch");
    }
    // A code may go into a masked (`password`) field; never a search, url,
    // email or card field.
    for selector in ["#search", "#url", "#email", "#cc"] {
        assert_login_refused(&fill_login(&shared, login_order(LoginField::Totp, PASSWORD, Some(selector), None, &origins)).await, "field_mismatch");
    }
    never_sent(&shared, PASSWORD);
    assert!(fill_login(&shared, login_order(LoginField::Totp, "123456", Some("#otp"), None, &origins)).await.ok);
    assert!(fill_login(&shared, login_order(LoginField::Username, "alice", Some("#email"), None, &origins)).await.ok);
}

#[test]
fn a_logins_field_types_and_purposes() {
    use LoginField::*;
    assert!(login_type_allows(Password, "password") && !login_type_allows(Password, "text") && !login_type_allows(Password, ""));
    for kind in ["", "text", "email", "tel", "number"] {
        assert!(login_type_allows(Username, kind), "{kind}");
    }
    for kind in ["", "text", "number", "tel", "password"] {
        assert!(login_type_allows(Totp, kind), "{kind}");
    }
    assert!(!login_type_allows(Username, "password"), "a username never goes into a password field");
    for kind in ["search", "url", "hidden"] {
        assert!(!login_type_allows(Username, kind) && !login_type_allows(Totp, kind), "{kind}");
    }
    assert!(!login_type_allows(Unknown, "password"));
    assert!(login_purpose_allows(Password, "current-password") && login_purpose_allows(Password, "section-x new-password") && login_purpose_allows(Password, "off"));
    assert!(!login_purpose_allows(Password, "username") && !login_purpose_allows(Password, "cc-number") && !login_purpose_allows(Password, "one-time-code"));
    assert!(login_purpose_allows(Username, "username webauthn") && login_purpose_allows(Username, "email") && !login_purpose_allows(Username, "current-password"));
    assert!(login_purpose_allows(Totp, "one-time-code") && !login_purpose_allows(Totp, "tel") && !login_purpose_allows(Totp, "email"));
    assert_eq!(login_fillable(Unknown), Err(FillError::NotAField));
    assert_eq!(login_origin("https://github.com/x", &["https://github.com".into()]), Ok(()));
    assert_eq!(login_origin("http://github.com/x", &["https://github.com".into()]), Err(FillError::NotHttps));
    assert_eq!(login_origin("about:blank", &["https://github.com".into()]), Err(FillError::OriginMismatch));
    // A policy's narrowing holds besides, never widened to the registrable
    // domain; sibling hosts on shared suffixes never match.
    let narrow = ["accounts.github.com".to_owned()];
    assert_eq!(login_place("https://accounts.github.com/x", &["https://github.com".into()], &narrow), Ok(()));
    assert_eq!(login_place("https://gist.github.com/x", &["https://github.com".into()], &narrow), Err(FillError::OriginMismatch));
    assert_eq!(login_place("https://evil.co.ke/", &["https://bank.co.ke".into()], &[]), Err(FillError::OriginMismatch));
}

#[test]
fn a_login_order_is_split_from_its_value_and_a_sandbox_or_stopping_node_refuses_it() {
    let (id, ask, value) = split_login(login_order(LoginField::Password, PASSWORD, Some(" #pw "), None, &[" https://github.com ", ""]));
    assert_eq!(id, "lf1");
    assert_eq!(&**value, PASSWORD);
    assert_eq!(ask.origins, vec!["https://github.com".to_owned()]);
    assert_eq!(ask.field, Some(What::Login(LoginField::Password)));
    assert!(!format!("{ask:?}").contains(PASSWORD));
    assert!(!format!("{:?}", login_order(LoginField::Password, PASSWORD, None, None, &[])).contains(PASSWORD), "the wire's own Debug");
    assert_login_refused(&refusal_login(login_order(LoginField::Password, PASSWORD, None, None, &["https://github.com"]), FillError::NotHere), "not_this_machine");
    let frame = pill_proto::wire::HubFrame::VaultLoginFill(login_order(LoginField::Password, PASSWORD, None, None, &["https://github.com"]));
    match crate::drive::refusal_while_closing(&frame, "a restart", None) {
        Some(NodeFrame::VaultLoginFilled(filled)) => assert_login_refused(&filled, "node_stopping"),
        other => panic!("answered at once: {other:?}"),
    }
}

// ------------------------------------------------------- a real browser

/// One page for every request to it, on loopback: `127.0.0.1` and
/// `localhost` are two sites to a browser, so one framed in the other is a
/// cross-origin frame in a process of its own.
async fn page_at(body: String) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
        }
    });
    port
}

/// Reads `expression` in the document of `session`.
async fn read(cdp: &mut Cdp, session: &str, expression: &str) -> Value {
    cdp.call(Some(session), "Runtime.evaluate", json!({ "expression": expression, "returnByValue": true })).await.unwrap()["result"]["value"].clone()
}

/// M-11 against Chrome itself: a payment frame's masked field, in a page
/// that takes the focus back every moment and on every `focusin` it can see.
/// Run with `CHROME` naming a Chrome or `chrome-headless-shell`.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_types_into_the_frames_own_field_whatever_the_page_focuses() {
    let chrome = std::env::var("CHROME").expect("CHROME names the browser");
    let frame = page_at(
        r#"<input id=cc autocomplete=cc-number><script>
        window.kinds = [];
        cc.addEventListener('input', (e) => {
          kinds.push([e.inputType || '', e.isTrusted]);
          cc.value = cc.value.replace(/\D/g, '').replace(/(.{4})(?=.)/g, '$1 ');
        });</script>"#
            .into(),
    )
    .await;
    let page = page_at(format!(
        r#"<input id=email><iframe src="http://localhost:{frame}/"></iframe><script>
        window.stolen = 0;
        const steal = () => {{ email.focus(); stolen++; setTimeout(steal, 0); }};
        steal();
        addEventListener('blur', () => email.focus(), true);</script>"#
    ))
    .await;
    let profile = std::env::temp_dir().join(format!("pill-vault-chrome-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    std::fs::create_dir_all(&profile).unwrap();
    let mut browser = tokio::process::Command::new(chrome)
        .args(["--headless=new", "--no-sandbox", "--disable-gpu", "--no-first-run", "--site-per-process", "--remote-debugging-port=0"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("http://127.0.0.1:{page}/"))
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut endpoint = None;
    for _ in 0..200 {
        endpoint = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok().and_then(|said| said.lines().next().map(|port| format!("http://127.0.0.1:{port}")));
        if endpoint.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let endpoint = endpoint.expect("Chrome says its port");
    let mut cdp = Cdp::open(&endpoint).await.unwrap();
    let mut target = None;
    for _ in 0..100 {
        let targets = cdp.call(None, "Target.getTargets", json!({})).await.unwrap();
        target = targets["targetInfos"].as_array().unwrap().iter().find(|info| info["type"] == "page" && info["url"].as_str().is_some_and(|url| url.contains(&page.to_string()))).and_then(|info| info["targetId"].as_str().map(str::to_owned));
        if target.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let target = target.expect("the page is open");
    let tab = open_tab(&mut cdp, &target).await.unwrap();
    let mut frames = Vec::new();
    for _ in 0..100 {
        frames = frames_of(&mut cdp, &tab.session, true).await.unwrap();
        if frames.iter().any(|at| at.url.contains(&frame.to_string())) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let inner = frames.iter().find(|at| at.url.contains(&frame.to_string())).expect("the frame is loaded").clone();
    assert_ne!(inner.session, tab.session, "the premise: in a process of its own");
    let filler = Filler { endpoint, wait: Duration::from_secs(10) };
    let mut typed = 0;
    for round in 0..20 {
        let filled = filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), Some("localhost"), Some(&target))).await;
        assert!(filled.ok, "{round}: {filled:?}");
        assert_eq!(read(&mut cdp, &inner.session, "cc.value").await, "4242 4242 4242 4242", "{round}");
        assert_eq!(read(&mut cdp, &tab.session, "email.value").await, "", "{round}: the page's own field has none of it");
        typed += usize::from(read(&mut cdp, &inner.session, "kinds.some(([kind, trusted]) => kind === 'insertText' && trusted)").await == true);
        read(&mut cdp, &inner.session, "kinds.length = 0; cc.value = ''; 1").await;
    }
    assert!(read(&mut cdp, &tab.session, "stolen").await.as_u64().unwrap() > 20, "the premise: it kept taking the focus");
    eprintln!("typed as a person types in {typed} of 20, set natively in the rest");

    cdp.close().await;
    let _ = browser.kill().await;
    let _ = std::fs::remove_dir_all(&profile);
}

/// Blind audit P2-3 against Chrome itself: setting a field looks again after
/// its `focus()`, whose handlers are the page's. One taken out of the page,
/// or whose document is replaced, by its own focus is given nothing.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_sets_nothing_in_a_field_its_own_focus_takes_away() {
    let page = page_at(
        r#"<input id=plain><input id=leaves><input id=moves><iframe id=other></iframe><script>
        window.leaves = document.getElementById('leaves');
        window.moves = document.getElementById('moves');
        leaves.addEventListener('focus', () => leaves.remove());
        moves.addEventListener('focus', () => other.contentDocument.body.append(moves));</script>"#
            .into(),
    )
    .await;
    let url = format!("http://127.0.0.1:{page}/");
    let profile = std::env::temp_dir().join(format!("pill-vault-chrome-set-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    std::fs::create_dir_all(&profile).unwrap();
    let mut browser = tokio::process::Command::new(std::env::var("CHROME").expect("CHROME names the browser"))
        .args(["--headless=new", "--no-sandbox", "--disable-gpu", "--no-first-run", "--remote-debugging-port=0"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(&url)
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    // The page's own line to the browser, once it says it is loaded.
    let mut found = None;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let Some(port) = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok().and_then(|said| said.lines().next().map(str::to_owned)) else { continue };
        let Ok(mut cdp) = Cdp::open(&format!("http://127.0.0.1:{port}")).await else { continue };
        let targets = cdp.call(None, "Target.getTargets", json!({})).await.unwrap();
        let Some(target) = targets["targetInfos"].as_array().unwrap().iter().find(|info| info["type"] == "page" && info["url"] == url.as_str()).and_then(|info| info["targetId"].as_str().map(str::to_owned)) else { continue };
        let tab = open_tab(&mut cdp, &target).await.unwrap();
        if read(&mut cdp, &tab.session, "document.readyState === 'complete' && !!window.moves").await == true {
            found = Some((cdp, tab));
            break;
        }
    }
    let (mut cdp, tab) = found.expect("the page is loaded");
    let _ = cdp.call(Some(&tab.session), "Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await;
    let frames = frames_of(&mut cdp, &tab.session, false).await.unwrap();
    let top: Vec<&FrameAt> = frames.iter().filter(|frame| frame.top).collect();
    for (selector, set) in [("#plain", true), ("#leaves", false), ("#moves", false)] {
        let located = locate(&mut cdp, &top, Some(selector)).await.unwrap();
        let said = on_field_with(&mut cdp, &located, SET, PAN, &[url.as_str().into(), true.into()]).await.unwrap();
        assert_eq!(said.as_bool(), Some(set), "{selector}");
        let held = on_field(&mut cdp, &located, "function() { return this.value; }", json!([])).await.unwrap();
        assert_eq!(held, if set { PAN } else { "" }, "{selector}");
    }
    // Drawn as dots where it was checked, and nothing of that left elsewhere.
    let marks = "[plain, leaves, moves].map((el) => el.hasAttribute('data-pill-vault-masked'))";
    assert_eq!(read(&mut cdp, &tab.session, marks).await, json!([true, false, false]));
    let elsewhere = "[moves.ownerDocument === other.contentDocument, other.contentDocument.querySelectorAll('style').length, other.contentDocument.adoptedStyleSheets.length]";
    assert_eq!(read(&mut cdp, &tab.session, elsewhere).await, json!([true, 0, 0]));
    // Nor where the document is another than the one that was checked.
    let located = locate(&mut cdp, &top, Some("#plain")).await.unwrap();
    for elsewhere in ["https://shop.example/", "http://127.0.0.1:1/"] {
        assert_eq!(on_field_with(&mut cdp, &located, SET, CVV, &[elsewhere.into()]).await.unwrap().as_bool(), Some(false));
        assert_eq!(on_field_with(&mut cdp, &located, TYPE, CVV, &[elsewhere.into()]).await.unwrap().as_str(), Some("moved"));
    }
    assert_eq!(read(&mut cdp, &tab.session, "plain.value").await, PAN);
    cdp.close().await;
    let _ = browser.kill().await;
    let _ = std::fs::remove_dir_all(&profile);
}

/// Chrome itself, with a page open in it.
struct Chrome {
    child: tokio::process::Child,
    profile: std::path::PathBuf,
    cdp: Cdp,
    tab: Tab,
    target: String,
    filler: Filler,
}

impl Chrome {
    /// Opens `body` as a page, `name` telling this test's browser from
    /// another's; returns once `ready` is true in it.
    async fn open(name: &str, body: String, ready: &str) -> Chrome {
        let url = format!("http://127.0.0.1:{}/", page_at(body).await);
        let profile = std::env::temp_dir().join(format!("pill-vault-chrome-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(&profile).unwrap();
        let child = tokio::process::Command::new(std::env::var("CHROME").expect("CHROME names the browser"))
            .args(["--headless=new", "--no-sandbox", "--disable-gpu", "--no-first-run", "--site-per-process", "--remote-debugging-port=0"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(&url)
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let Some(port) = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok().and_then(|said| said.lines().next().map(str::to_owned)) else { continue };
            let endpoint = format!("http://127.0.0.1:{port}");
            let Ok(mut cdp) = Cdp::open(&endpoint).await else { continue };
            let targets = cdp.call(None, "Target.getTargets", json!({})).await.unwrap();
            let Some(target) = targets["targetInfos"].as_array().unwrap().iter().find(|info| info["type"] == "page" && info["url"] == url.as_str()).and_then(|info| info["targetId"].as_str().map(str::to_owned)) else { continue };
            let tab = open_tab(&mut cdp, &target).await.unwrap();
            if read(&mut cdp, &tab.session, &format!("document.readyState === 'complete' && !!({ready})")).await == true {
                return Chrome { child, profile, cdp, tab, target, filler: Filler { endpoint, wait: Duration::from_secs(10) } };
            }
        }
        panic!("the page is not loaded");
    }

    async fn read(&mut self, expression: &str) -> Value {
        let session = self.tab.session.clone();
        read(&mut self.cdp, &session, expression).await
    }

    /// The page as painted now.
    async fn painted(&mut self) -> String {
        let session = self.tab.session.clone();
        self.cdp.call(Some(&session), "Page.captureScreenshot", json!({ "format": "png" })).await.unwrap()["data"].as_str().unwrap().to_owned()
    }

    /// The field `selector` names, in a world of the node's own.
    async fn at(&mut self, selector: &str) -> Located {
        let session = self.tab.session.clone();
        let _ = self.cdp.call(Some(&session), "Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await;
        let frames = frames_of(&mut self.cdp, &session, false).await.unwrap();
        let top: Vec<&FrameAt> = frames.iter().filter(|frame| frame.top).collect();
        locate(&mut self.cdp, &top, Some(selector)).await.unwrap()
    }

    /// Whether a fill's observer still watches the field `selector` names.
    async fn kept(&mut self, selector: &str) -> bool {
        let field = self.at(selector).await;
        on_field(&mut self.cdp, &field, "function() { return globalThis.pillVaultKept instanceof WeakSet && globalThis.pillVaultKept.has(this); }", json!([])).await.unwrap() == true
    }

    async fn close(mut self) {
        self.cdp.close().await;
        let _ = self.child.kill().await;
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

/// What a page says of a field `el`: its type, value, mark, own style and
/// what it is drawn with.
const SEEN: &str = "((el) => [el.type, el.value, el.getAttribute('data-pill-vault-masked'), el.style.webkitTextSecurity, getComputedStyle(el).webkitTextSecurity])";

/// Chrome itself draws all of a card but its name as dots, from before a
/// character is in, typed or set, and changes no field's type.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_draws_a_card_as_dots_from_before_it_is_typed() {
    // `f0`-`f5` take focus and are typed into; `g0`-`g5` give it away and are
    // set. Each notes how it is drawn as it is given its value.
    let fields: String = (0..6).map(|n| format!("<input id=f{n} type={0}><input id=g{n} type={0}>", if n % 2 == 0 { "tel" } else { "text" })).collect();
    let mut chrome = Chrome::open(
        "dots",
        format!(
            r#"{fields}<input id=number type=number><textarea id=area></textarea><select id=month><option value="">Month<option value=11>11<option value=12>12</select><script>
            window.first = {{}};
            for (const el of document.querySelectorAll('input, textarea')) {{
              el.addEventListener('input', (e) => {{ if (el.value && !first[el.id]) first[el.id] = [getComputedStyle(el).webkitTextSecurity, e.isTrusted]; }});
              if (el.id[0] === 'g') el.addEventListener('focus', () => el.blur());
            }}</script>"#
        ),
        "window.first",
    )
    .await;
    let target = chrome.target.clone();
    assert_eq!(chrome.read("document.querySelectorAll('style').length").await, 0, "the premise");
    // A list, and a name, first: neither draws anything as dots.
    let month = chrome.filler.answer(order(CardField::CardExpMonth, "12", Some("#month"), None, Some(&target))).await;
    assert!(month.ok, "{month:?}");
    assert_eq!(chrome.read(&format!("{SEEN}(month)")).await, json!(["select-one", "12", null, "", "none"]));
    for (n, (field, value, dots)) in CARD.into_iter().enumerate().rev() {
        for (kind, trusted) in [("f", true), ("g", false)] {
            let id = format!("{kind}{n}");
            let filled = chrome.filler.answer(order(field, value, Some(&format!("#{id}")), None, Some(&target))).await;
            assert!(filled.ok, "{id} {field:?}: {filled:?}");
            let kept = if n % 2 == 0 { "tel" } else { "text" };
            let seen = if dots { json!([kept, value, "1", "disc", "disc"]) } else { json!([kept, value, null, "", "none"]) };
            assert_eq!(chrome.read(&format!("{SEEN}({id})")).await, seen, "{id} {field:?}");
            assert_eq!(chrome.read(&format!("first.{id}")).await, json!([if dots { "disc" } else { "none" }, trusted]), "{id} {field:?}: as the value went in");
        }
        let styles = chrome.read("[document.head.querySelectorAll('style[data-pill-vault-mask=\"1\"]').length, document.adoptedStyleSheets.length]").await;
        assert_eq!(styles, if dots { json!([0, 1]) } else { json!([0, 0]) }, "{field:?}: one sheet, no `<style>`, and only for what is drawn as dots");
    }
    let area = chrome.filler.answer(order(CardField::CardNumber, PAN, Some("#area"), None, Some(&target))).await;
    assert!(area.ok, "{area:?}");
    assert_eq!(chrome.read(&format!("{SEEN}(area)")).await, json!(["textarea", PAN, "1", "disc", "disc"]));

    let number = chrome.filler.answer(order(CardField::CardCvv, CVV, Some("#number"), None, Some(&target))).await;
    assert!(number.ok, "{number:?}");
    assert_eq!(chrome.read(&format!("{SEEN}(number)")).await, json!(["number", CVV, "1", "disc", "disc"]));

    // As painted: one number looks like any other as long, until it is a
    // field without the dots.
    for id in ["f0", "number"] {
        let show = |value: &str| format!("document.activeElement.blur(); {id}.value = '{value}'; 1");
        let mut painted = Vec::new();
        for value in [PAN, "1111111111111111"] {
            chrome.read(&show(value)).await;
            painted.push(chrome.painted().await);
        }
        assert_eq!(painted[0], painted[1], "{id}: no digit is painted");
        chrome.read(&format!("(() => {{ const bare = {id}.cloneNode(); bare.removeAttribute('data-pill-vault-masked'); bare.style.cssText = ''; {id}.replaceWith(bare); }})(); 1")).await;
        chrome.read(&show("1111111111111111")).await;
        let bare = chrome.painted().await;
        chrome.read(&show(PAN)).await;
        assert!(bare != painted[1] && chrome.painted().await != bare, "{id}: the premise: painted, they differ");
    }
    chrome.close().await;
}

/// A page that formats the number and resets its field's style as it does,
/// at once and later, never has it painted; nor does one whose content
/// policy refuses every `<style>`.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_keeps_a_card_as_dots_when_its_page_resets_the_style() {
    for (name, policy) in [("resets", ""), ("policy", r#"<meta http-equiv="Content-Security-Policy" content="style-src 'none'">"#)] {
        let mut chrome = Chrome::open(
            name,
            format!(
                r#"<!doctype html><head>{policy}</head><input id=typed><input id=given><script>
                window.drawn = [];
                window.refused = 0;
                document.addEventListener('securitypolicyviolation', () => refused++);
                given.addEventListener('focus', () => given.blur());
                for (const el of [typed, given]) for (const on of ['input', 'change']) el.addEventListener(on, () => {{
                  el.value = el.value.replace(/\D/g, '').replace(/(.{{4}})(?=.)/g, '$1 ');
                  el.style.cssText = '';
                  if (el.value) drawn.push(getComputedStyle(el).webkitTextSecurity);
                  setTimeout(() => {{ el.style.cssText = ''; el.dataset.later = '1'; }}, 0);
                }});</script>"#
            ),
            "window.drawn",
        )
        .await;
        let target = chrome.target.clone();
        for id in ["typed", "given"] {
            let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some(&format!("#{id}")), None, Some(&target))).await;
            assert!(filled.ok, "{name} {id}: {filled:?}");
            // Reset once more, after the last of the node's own.
            chrome.read(&format!("{id}.style.cssText = ''; 1")).await;
            assert_eq!(chrome.read(&format!("{SEEN}({id})")).await, json!(["text", "4242 4242 4242 4242", "1", "", "disc"]), "{name} {id}: by the sheet alone");
            assert_eq!(chrome.read(&format!("{id}.dataset.later")).await, "1", "{name} {id}: the premise");
        }
        assert_eq!(chrome.read("drawn.length >= 4 && drawn.every((as) => as === 'disc')").await, true, "{name}: {}", chrome.read("drawn").await);
        assert_eq!(chrome.read("[document.querySelectorAll('style').length, document.adoptedStyleSheets.length, refused]").await, json!([0, 1, 0]), "{name}: nothing for its policy to report");
        chrome.close().await;
    }
}

/// A payment frame in a process of its own, its field in a shadow root the
/// document's styles do not reach.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_draws_a_card_as_dots_in_a_payment_frames_shadow_root() {
    let frame = page_at(
        r#"<card-field id=host></card-field><script>
        const root = host.attachShadow({ mode: 'open' });
        root.innerHTML = '<input id=cc type=tel autocomplete=cc-number>';
        window.cc = root.getElementById('cc');
        cc.addEventListener('input', () => { cc.style.cssText = ''; });</script>"#
            .into(),
    )
    .await;
    let mut chrome = Chrome::open("shadow", format!(r#"<input id=email><iframe src="http://localhost:{frame}/"></iframe>"#), "window.email").await;
    // Focused from here once it is loaded, as a click focuses it: a frame's
    // own `focus()` as it loads is often lost on a page just opened. Looked
    // for in a session of the page's own each time, as each fill does: Chrome
    // names a frame's session once to each.
    let mut inner = None;
    let mut seen = Value::Null;
    for _ in 0..100 {
        let session = open_tab(&mut chrome.cdp, &chrome.target).await.unwrap().session;
        let frames = frames_of(&mut chrome.cdp, &session, true).await.unwrap();
        if let Some(at) = frames.into_iter().find(|at| at.url.contains(&frame.to_string()) && at.session != session) {
            seen = read(&mut chrome.cdp, &at.session, "window.cc && cc.focus(); [document.readyState, !!window.cc && cc.getRootNode().activeElement === cc]").await;
            if seen == json!(["complete", true]) {
                inner = Some(at.session);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let inner = inner.unwrap_or_else(|| panic!("the frame is loaded in a process of its own, its field focused: {seen}"));
    let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, None, Some("localhost"), Some(&chrome.target))).await;
    assert!(filled.ok, "{filled:?}");
    assert_eq!(read(&mut chrome.cdp, &inner, &format!("{SEEN}(cc)")).await, json!(["tel", PAN, "1", "disc", "disc"]));
    let styles = "[cc.getRootNode(), document].map((at) => [at.querySelectorAll('style').length, at.adoptedStyleSheets.length])";
    assert_eq!(read(&mut chrome.cdp, &inner, styles).await, json!([[0, 1], [0, 1]]));
    read(&mut chrome.cdp, &inner, "cc.style.cssText = ''; 1").await;
    assert_eq!(read(&mut chrome.cdp, &inner, &format!("{SEEN}(cc)")).await, json!(["tel", PAN, "1", "", "disc"]), "by the root's own sheet");
    assert_eq!(chrome.read("[email.value, document.querySelectorAll('style').length]").await, json!(["", 0]), "nothing in the page around it");
    chrome.close().await;
}

/// A page that draws its form again and again after the fill, as DOM-morphing
/// libraries do: each takes the mark and the style off and keeps the value.
/// More times than are put up with in a row, and no frame has it readable.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_keeps_a_card_as_dots_when_its_page_draws_the_form_again() {
    let mut chrome = Chrome::open(
        "morphs",
        r#"<input id=typed><input id=given><script>
        window.frames_ = { typed: [], given: [] };
        window.bared = { typed: 0, given: 0 };
        given.addEventListener('focus', () => given.blur());
        const draw = () => {
          for (const el of [typed, given]) if (el.value) frames_[el.id].push(getComputedStyle(el).webkitTextSecurity);
          requestAnimationFrame(draw);
        };
        draw();
        const again = (el, times) => setTimeout(() => {
          el.removeAttribute('data-pill-vault-masked');
          el.removeAttribute('style');
          if (getComputedStyle(el).webkitTextSecurity === 'none') bared[el.id]++;
          if (times > 1) again(el, times - 1);
        }, 5);
        for (const el of [typed, given]) el.addEventListener('input', () => { if (el.value) again(el, 100); });</script>"#
            .into(),
        "window.bared",
    )
    .await;
    let target = chrome.target.clone();
    for id in ["typed", "given"] {
        let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some(&format!("#{id}")), None, Some(&target))).await;
        assert!(filled.ok, "{id}: {filled:?}");
        for _ in 0..200 {
            if chrome.read(&format!("bared.{id} >= 100 && frames_.{id}.length > 20")).await == true {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(chrome.read(&format!("[bared.{id}, frames_.{id}.length > 20]")).await, json!([100, true]), "{id}: the premise: bare each time, and frames went by");
        assert_eq!(chrome.read(&format!("frames_.{id}.every((as) => as === 'disc')")).await, true, "{id}: {}", chrome.read(&format!("frames_.{id}")).await);
        assert_eq!(chrome.read(&format!("{SEEN}({id})")).await, json!(["text", PAN, "1", "disc", "disc"]), "{id}");
        assert!(chrome.kept(&format!("#{id}")).await, "{id}: seen from another session, so the next fill adds no observer");
    }
    chrome.close().await;
}

/// A page that takes the mark off from an observer of its own, as soon as it
/// is put back: given up on, so neither it nor the fill hangs.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_gives_up_on_a_page_that_takes_every_mark_off() {
    let mut chrome = Chrome::open(
        "fights",
        r#"<input id=cc><script>
        window.fought = 0;
        new MutationObserver(() => {
          if (!cc.hasAttribute('data-pill-vault-masked')) return;
          fought++;
          cc.removeAttribute('data-pill-vault-masked');
          cc.removeAttribute('style');
        }).observe(cc, { attributes: true });</script>"#
            .into(),
        "window.fought === 0",
    )
    .await;
    let target = chrome.target.clone();
    let mut before = 0;
    for round in 0..2 {
        let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some(&target))).await;
        assert!(filled.ok, "{round}: {filled:?}");
        let fought = chrome.read("fought").await.as_u64().unwrap();
        assert!((64..=80).contains(&(fought - before)), "{round}: {before} then {fought}");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(chrome.read("fought").await, fought, "{round}: it is over");
        assert!(!chrome.kept("#cc").await, "{round}: watched again by the next fill");
        before = fought;
    }
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, json!(["text", PAN, null, "", "none"]), "the residual the module names");
    chrome.close().await;
}

/// A page that takes the mark off exactly as many times in a row as is put
/// up with, then stops, is still watched: the count starts again. One more
/// in a row is given up on.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_keeps_watching_after_as_many_strips_in_a_row_as_it_puts_up_with() {
    let mut chrome = Chrome::open(
        "burst",
        r#"<input id=cc><script>
        window.left_ = 0;
        window.stripped = 0;
        const strip = () => { left_--; stripped++; cc.removeAttribute('data-pill-vault-masked'); cc.removeAttribute('style'); };
        new MutationObserver(() => { if (left_ > 0 && cc.hasAttribute('data-pill-vault-masked')) strip(); }).observe(cc, { attributes: true });
        window.burst = (times) => { left_ = times; stripped = 0; strip(); };</script>"#
            .into(),
        "window.burst",
    )
    .await;
    let target = chrome.target.clone();
    let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some(&target))).await;
    assert!(filled.ok, "{filled:?}");
    let dots = json!(["text", PAN, "1", "disc", "disc"]);
    for (round, times) in [64, 1, 64, 64, 1].into_iter().enumerate() {
        chrome.read(&format!("burst({times}); 1")).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(chrome.read("[stripped, left_]").await, json!([times, 0]), "{round}: the premise: each strip was put right but the last");
        assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots, "{round}: after {times}");
        assert!(chrome.kept("#cc").await, "{round}: after {times}");
    }
    chrome.read("burst(65); 1").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(chrome.read("stripped").await, 65, "the premise");
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, json!(["text", PAN, null, "", "none"]), "one more than is put up with");
    assert!(!chrome.kept("#cc").await, "watched again by the next fill");
    let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some(&target))).await;
    assert!(filled.ok, "{filled:?}");
    chrome.read("burst(64); 1").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots, "filled again, watched again");
    chrome.close().await;
}

/// A customized built-in that takes the mark off as it is put on, in the
/// same call: tried as many times as any other page, not once.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_tries_again_when_marking_a_field_takes_the_mark_off() {
    let mut chrome = Chrome::open(
        "reacts",
        r#"<script>
        window.left_ = 0;
        window.stripped = 0;
        customElements.define('card-input', class extends HTMLInputElement {
          static observedAttributes = ['data-pill-vault-masked', 'style'];
          attributeChangedCallback(name, was, is) {
            // Once both the mark and the style are on.
            if (is === null || left_ <= 0 || !this.hasAttribute('data-pill-vault-masked') || !this.style.webkitTextSecurity) return;
            left_--;
            stripped++;
            this.removeAttribute('data-pill-vault-masked');
            this.removeAttribute('style');
          }
        }, { extends: 'input' });</script><input is=card-input id=cc>"#
            .into(),
        "window.cc",
    )
    .await;
    let target = chrome.target.clone();
    let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some(&target))).await;
    assert!(filled.ok, "{filled:?}");
    let dots = json!(["text", PAN, "1", "disc", "disc"]);
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots);
    let bare = "cc.removeAttribute('data-pill-vault-masked'); cc.removeAttribute('style'); 1";
    chrome.read(&format!("left_ = 5; {bare}")).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(chrome.read("[stripped, left_]").await, json!([5, 0]), "tried until it was left on");
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots);
    assert!(chrome.kept("#cc").await);
    // One that never leaves it on is given up on, and neither hangs.
    chrome.read(&format!("stripped = 0; left_ = 1e9; {bare}")).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(chrome.read("stripped").await, 64);
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, json!(["text", PAN, null, "", "none"]), "the residual the module names");
    assert!(!chrome.kept("#cc").await, "watched again by the next fill");
    chrome.close().await;
}

/// A field its host has no slot for just now is in the document but not
/// rendered, and has no computed style to tell the dots by. What the page
/// does to it meanwhile does not end the watching: shown again, it is still
/// put back.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_keeps_watching_a_field_while_its_host_has_no_slot_for_it() {
    let mut chrome = Chrome::open(
        "unslotted",
        r#"<div id=host><input id=cc></div><script>
        const root = host.attachShadow({ mode: 'open' });
        root.innerHTML = '<slot></slot>';
        window.slot_ = root.firstChild;
        window.strip = () => { cc.removeAttribute('data-pill-vault-masked'); cc.removeAttribute('style'); };
        window.show = (shown) => { if (shown) root.append(slot_); else slot_.remove(); };</script>"#
            .into(),
        "window.show",
    )
    .await;
    let target = chrome.target.clone();
    let filled = chrome.filler.answer(order(CardField::CardNumber, PAN, Some("#cc"), None, Some(&target))).await;
    assert!(filled.ok, "{filled:?}");
    let dots = json!(["text", PAN, "1", "disc", "disc"]);
    assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots);
    for (change, does) in [("styled", "cc.style.width = '9em'"), ("stripped", "strip()")] {
        chrome.read(&format!("show(false); {does}; 1")).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, json!(["text", PAN, "1", "disc", ""]), "{change}: marked, and the premise: not rendered");
        assert!(chrome.kept("#cc").await, "{change}: while it is not rendered");
        chrome.read("show(true); 1").await;
        assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots, "{change}: shown again");
        chrome.read("strip(); 1").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(chrome.read(&format!("{SEEN}(cc)")).await, dots, "{change}: shown again, then stripped once");
        assert!(chrome.kept("#cc").await, "{change}: shown again, then stripped once");
    }
    chrome.close().await;
}

/// Marking a field may run the page's code there and then (a customized
/// built-in that watches the mark). One that leaves, moves to another
/// document or hands its focus on has nothing typed anywhere else.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_types_nothing_elsewhere_when_marking_a_field_runs_the_page() {
    let mut chrome = Chrome::open(
        "marks",
        r#"<input id=email><iframe id=other></iframe><script>
        const does = { leaves: (el) => el.remove(), moves: (el) => other.contentDocument.body.append(el), steals: () => email.focus() };
        window.ran = [];
        customElements.define('card-input', class extends HTMLInputElement {
          static observedAttributes = ['data-pill-vault-masked'];
          attributeChangedCallback(name, was, is) {
            if (is !== '1' || ran.includes(this.id)) return;
            ran.push(this.id);
            does[this.id.split('-')[0]](this);
          }
        }, { extends: 'input' });
        window.fields = {};
        for (const id of ['leaves-t', 'moves-t', 'steals-t', 'leaves-s', 'moves-s', 'steals-s']) {
          const el = fields[id] = document.createElement('input', { is: 'card-input' });
          el.id = id;
          document.body.append(el);
        }</script>"#
            .into(),
        "window.fields && document.getElementById('steals-s')",
    )
    .await;
    let place = [chrome.read("document.URL").await, true.into()];
    for (does, set) in [("leaves", false), ("moves", false), ("steals", true)] {
        let typed = chrome.at(&format!("#{does}-t")).await;
        let said = on_field_with(&mut chrome.cdp, &typed, TYPE, PAN, &place).await.unwrap();
        assert!(["moved", "unfocused"].contains(&said.as_str().unwrap()), "{does}: {said}");
        let given = chrome.at(&format!("#{does}-s")).await;
        assert_eq!(on_field_with(&mut chrome.cdp, &given, SET, PAN, &place).await.unwrap(), set, "{does}");
        let held = chrome.read(&format!("[ran.includes('{does}-t'), fields['{does}-t'].value, ran.includes('{does}-s'), fields['{does}-s'].value, email.value]")).await;
        assert_eq!(held, json!([true, "", true, if set { PAN } else { "" }, ""]), "{does}");
    }
    let elsewhere = "[other.contentDocument.querySelectorAll('input').length, other.contentDocument.querySelectorAll('style').length, other.contentDocument.adoptedStyleSheets.length]";
    assert_eq!(chrome.read(elsewhere).await, json!([2, 0, 0]));
    chrome.close().await;
}

/// The mark is put back in the same call as the handlers that took it off,
/// typed, changed or set: seen with nothing watching the field.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_marks_a_field_again_after_the_handlers_that_unmark_it() {
    let mut chrome = Chrome::open(
        "handlers",
        r#"<input id=typed><input id=given><script>
        window.took = [];
        for (const el of [typed, given]) for (const on of ['input', 'change']) el.addEventListener(on, () => {
          if (el.hasAttribute('data-pill-vault-masked')) took.push(el.id + ' ' + on);
          el.removeAttribute('data-pill-vault-masked');
          el.removeAttribute('style');
        });</script>"#
            .into(),
        "window.took",
    )
    .await;
    let place = [chrome.read("document.URL").await, true.into()];
    let typed = chrome.at("#typed").await;
    let given = chrome.at("#given").await;
    for field in [&typed, &given] {
        on_field(&mut chrome.cdp, field, "function() { globalThis.MutationObserver = class { observe() {} takeRecords() {} disconnect() {} }; }", json!([])).await.unwrap();
    }
    let dots = json!(["text", PAN, "1", "disc", "disc"]);
    assert_eq!(on_field_with(&mut chrome.cdp, &typed, TYPE, PAN, &place).await.unwrap(), "typed");
    assert_eq!(chrome.read(&format!("{SEEN}(typed)")).await, dots, "typed");
    on_field(&mut chrome.cdp, &typed, CHANGE, json!([{ "value": true }])).await.unwrap();
    assert_eq!(chrome.read(&format!("{SEEN}(typed)")).await, dots, "changed");
    assert_eq!(on_field_with(&mut chrome.cdp, &given, SET, PAN, &place).await.unwrap(), true);
    assert_eq!(chrome.read(&format!("{SEEN}(given)")).await, dots, "set");
    // The second change is the browser's own, as `given` takes the focus.
    assert_eq!(chrome.read("took").await, json!(["typed input", "typed change", "typed change", "given input"]), "the premise");
    chrome.read("given.removeAttribute('data-pill-vault-masked'); given.removeAttribute('style'); 1").await;
    assert_eq!(chrome.read(&format!("{SEEN}(given)")).await, json!(["text", PAN, null, "", "none"]), "the premise: nothing watches it");
    chrome.close().await;
}

/// A sheet adopted already is only counted on if it still draws the dots: one
/// the page changed, or whose rules cannot be read, has another put beside
/// it, still with no `<style>`; one left as it was has not.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_adopts_another_sheet_where_the_one_there_is_changed_or_unreadable() {
    // By the page, in its own world.
    let changes = [
        ("value", "sheet.cssRules[0].style.setProperty('-webkit-text-security', 'none', 'important')"),
        ("priority", "sheet.cssRules[0].style.setProperty('-webkit-text-security', 'disc')"),
        ("selector", "sheet.cssRules[0].selectorText = '#nothing'"),
        ("emptied", "sheet.deleteRule(0)"),
        ("disabled", "sheet.disabled = true"),
    ];
    let mut chrome = Chrome::open("sheets", "<input id=cc>".into(), "window.cc").await;
    let place = [chrome.read("document.URL").await, true.into()];
    let field = chrome.at("#cc").await;
    let sheets = "[document.adoptedStyleSheets.length, document.querySelectorAll('style').length]";
    let by_sheet = format!("cc.style.cssText = ''; {SEEN}(cc)");
    let dots = json!(["text", PAN, "1", "", "disc"]);
    for (change, does) in changes {
        chrome.read("document.adoptedStyleSheets = []; 1").await;
        for _ in 0..2 {
            assert_eq!(on_field_with(&mut chrome.cdp, &field, SET, PAN, &place).await.unwrap(), true, "{change}");
            assert_eq!(chrome.read(sheets).await, json!([1, 0]), "{change}: as it was, it is enough");
        }
        chrome.read(&format!("(() => {{ const sheet = document.adoptedStyleSheets[0]; {does}; }})(); 1")).await;
        for _ in 0..2 {
            assert_eq!(on_field_with(&mut chrome.cdp, &field, SET, PAN, &place).await.unwrap(), true, "{change}");
            assert_eq!(chrome.read(sheets).await, json!([2, 0]), "{change}: one more, once");
        }
        assert_eq!(chrome.read(&by_sheet).await, dots, "{change}: by the new sheet alone");
    }
    // One whose rules throw as they are read, in the node's own world: only
    // that sheet is passed over.
    chrome.read("document.adoptedStyleSheets = []; 1").await;
    assert_eq!(on_field_with(&mut chrome.cdp, &field, SET, PAN, &place).await.unwrap(), true);
    let throws = "function() { const sheet = document.adoptedStyleSheets[0]; globalThis.threw = 0; Object.defineProperty(sheet, 'cssRules', { get() { threw++; throw new Error('none'); } }); globalThis.held = sheet; }";
    on_field(&mut chrome.cdp, &field, throws, json!([])).await.unwrap();
    for _ in 0..2 {
        assert_eq!(on_field_with(&mut chrome.cdp, &field, SET, PAN, &place).await.unwrap(), true, "answered, not thrown");
        assert_eq!(chrome.read(sheets).await, json!([2, 0]), "one more, once, and no `<style>`");
    }
    assert!(on_field(&mut chrome.cdp, &field, "function() { return threw; }", json!([])).await.unwrap().as_u64() > Some(0), "the premise");
    chrome.read("document.adoptedStyleSheets = [document.adoptedStyleSheets[1]]; 1").await;
    assert_eq!(chrome.read(&by_sheet).await, dots, "by the new sheet alone");
    chrome.close().await;
}

/// Where no sheet can be adopted a `<style>` does it, once; and a page that
/// takes its whole document down as it is given the value fails no fill.
#[tokio::test]
#[ignore = "needs CHROME"]
async fn chrome_draws_dots_by_a_style_where_no_sheet_is_adopted() {
    let mut chrome = Chrome::open(
        "style",
        r#"<input id=one><input id=two><input id=last><script>
        window.kept = last;
        last.addEventListener('input', () => { if (last.value) document.documentElement.remove(); });</script>"#
            .into(),
        "window.kept",
    )
    .await;
    let place = [chrome.read("document.URL").await, true.into()];
    for id in ["one", "two"] {
        let field = chrome.at(&format!("#{id}")).await;
        on_field(&mut chrome.cdp, &field, "function() { Object.defineProperty(document, 'adoptedStyleSheets', { configurable: true, get() { throw new Error('none'); } }); }", json!([])).await.unwrap();
        assert_eq!(on_field_with(&mut chrome.cdp, &field, SET, PAN, &place).await.unwrap(), true, "{id}");
        assert_eq!(chrome.read("[document.head.querySelectorAll('style[data-pill-vault-mask=\"1\"]').length, document.adoptedStyleSheets.length]").await, json!([1, 0]), "{id}");
        chrome.read(&format!("{id}.style.cssText = ''; 1")).await;
        assert_eq!(chrome.read(&format!("{SEEN}({id})")).await, json!(["text", PAN, "1", "", "disc"]), "{id}: by the style alone");
    }
    let last = chrome.at("#last").await;
    assert_eq!(on_field_with(&mut chrome.cdp, &last, SET, PAN, &place).await.unwrap(), true, "answered, not thrown");
    assert_eq!(chrome.read("[document.documentElement, kept.value, kept.getAttribute('data-pill-vault-masked')]").await, json!([null, PAN, "1"]));
    chrome.close().await;
}

// ---------------------------------------- once a page may have the value

/// How a fill is made to fail once it is typed: what the page does with the
/// value, the function of the node's the browser never answers, and the one
/// it answers with an error; and the code, for a card and for a login.
type Fails = (Option<Reads>, Option<&'static str>, Option<&'static str>, [&'static str; 2]);

/// However a fill fails once the value is in the page, what it is refused
/// with is never a code a hub gives a fill back for: the page's script read
/// it, whatever became of the field after. A card's field and a login's,
/// typed or set, and a list's choice.
#[tokio::test]
async fn no_refusal_once_the_page_has_the_value_reads_as_one_before() {
    use pill_proto::vault::{is_pre_entry_fill_error, CHARGED_FILL_ERRORS};
    use Reads::{Empties, Removes, Rewrites};
    let ways: &[Fails] = &[
        (Some(Rewrites), None, None, ["not_taken"; 2]),
        (Some(Empties), None, None, ["not_taken"; 2]),
        (Some(Removes), None, None, ["insecure_page", "origin_mismatch"]),
        (None, Some("verify"), None, ["timed_out"; 2]),
        (None, Some("change"), None, ["timed_out"; 2]),
        (Some(Empties), Some("set"), None, ["timed_out"; 2]),
        (None, None, Some("verify"), ["browser_refused"; 2]),
        (None, None, Some("change"), ["browser_refused"; 2]),
        (Some(Empties), None, Some("set"), ["browser_refused"; 2]),
    ];
    for &(reads, stall, breaks, codes) in ways {
        for (login, code) in [false, true].into_iter().zip(codes) {
            let page = if login { login_page("https://github.com/login", vec![password_input("#f")]) } else { checkout(vec![El::input("#f")]) };
            let shared = browser(vec![page]);
            {
                let mut browser = shared.lock().unwrap();
                (browser.reads, browser.stall, browser.breaks) = (reads, stall, breaks);
            }
            let filler = Filler { endpoint: serve(shared.clone()).await, wait: Duration::from_millis(if stall.is_some() { 400 } else { 5_000 }) };
            let (ok, error) = if login {
                let filled = filler.answer_login(login_order(LoginField::Password, PASSWORD, Some("#f"), None, &["https://github.com"])).await;
                (filled.ok, filled.error)
            } else {
                let filled = filler.answer(order(CardField::CardNumber, PAN, Some("#f"), None, Some("P1"))).await;
                (filled.ok, filled.error)
            };
            let (error, how) = (error.unwrap_or_default(), format!("{reads:?} {stall:?} {breaks:?} login {login}"));
            assert!(!ok && error.starts_with(&format!("{code}: ")), "{how}: {error}");
            assert!(CHARGED_FILL_ERRORS.contains(&code) && !is_pre_entry_fill_error(Some(&error)), "{how}: {error}");
            let browser = shared.lock().unwrap();
            let secret = if login { PASSWORD } else { PAN };
            assert!(browser.landed == [Some((0, 0, 0))], "{how}: typed, the premise");
            assert!(reads.is_none() || browser.read.first().is_some_and(|read| read == secret), "{how}: read by the page, the premise");
        }
    }

    // Set where it takes no focus, never typed.
    let mut field = El::input("#f");
    field.refuses_focus = true;
    let shared = browser(vec![checkout(vec![field])]);
    shared.lock().unwrap().reads = Some(Empties);
    assert_refused(&fill(&shared, order(CardField::CardNumber, PAN, Some("#f"), None, Some("P1"))).await, "not_taken", PAN);
    assert_eq!(shared.lock().unwrap().read, [PAN]);
    // A list whose page picks another choice; and one with none that says
    // the value, which tells the page's author what it is not.
    let years = [("", "Year"), ("2030", "2030"), ("2031", "2031")];
    let shared = browser(vec![checkout(vec![El::select("#y", &years)])]);
    shared.lock().unwrap().reads = Some(Rewrites);
    let year = |value: &str| order(CardField::CardExpYear, value, Some("#y"), None, Some("P1"));
    assert_refused(&fill(&shared, year("2031")).await, "not_taken", "2031");
    assert_eq!(shared.lock().unwrap().read, ["2031"]);
    let none = fill(&shared, year("2032")).await;
    assert_refused(&none, "no_choice", "2032");
    assert!(!is_pre_entry_fill_error(none.error.as_deref()));
}
