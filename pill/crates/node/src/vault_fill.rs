//! A vaulted card's field typed into a page on this machine
//! ([`HubFrame::VaultCardFill`], VC-4): the hub opens one field of a card
//! (`secret.card_fill`) and sends its value here, for this fill alone; the
//! node types it into a tab of the browser on this machine (Dia, or any
//! Chromium) over the Chrome DevTools Protocol and answers
//! [`NodeFrame::VaultCardFilled`] under the order's id: whether the field
//! took it, never the value.
//!
//! - **The value** is taken out of the order at once into a buffer wiped
//!   when dropped ([`Zeroizing`]). It is never logged, never in a `Debug`,
//!   never in what is said back, never on disk. Every reason said back is
//!   one of [`FillError`]'s fixed lines: nothing the browser or the page
//!   said is ever passed on. The order's raw text is wiped where it is
//!   taken (`link`, `drive`), a frame that cannot be read included. Best
//!   effort: the WebSocket library's own buffers (the message handed to it
//!   is moved, not copied, out of a wiped buffer) are not wiped.
//! - **The browser** is reached over CDP on this machine alone:
//!   `PILL_VAULT_CDP_ENDPOINT`, else `DIA_CDP_ENDPOINT`, else
//!   `http://127.0.0.1:$DIA_CDP_PORT` (9222), as the Dia bridge finds Dia.
//!   An endpoint (or the WebSocket it names) that is not loopback is
//!   refused before anything is sent; `localhost` is dialled as
//!   `127.0.0.1`, never resolved; `/json/version` is never followed through
//!   a redirect and read to at most 64 KiB.
//! - **One at a time**: a node fills one field at a time ([`FILLS`]), so
//!   parallel fills (number, expiry and CVV asked at once) never interleave
//!   their focus and typing. What is refused without a browser (a field
//!   not filled here, no target, an endpoint elsewhere) is refused before
//!   waiting on another fill.
//! - **The tab**: only the order's `target` (a CDP target id), the agent's
//!   own tab: an order naming none is refused before the browser is
//!   reached, so a tab in front or a window a person is using is never
//!   filled for want of a name.
//! - **Secure pages only**: the page must be `https://` (or `http://` on
//!   loopback, a local page), and so must the field's frame (or have no
//!   address of its own, `about:blank`/`about:srcdoc`). Checked on the
//!   frame tree before the page is read, and again on the field's own live
//!   document (`document.URL`, and `isSecureContext` over every frame
//!   above it) just before the value goes in.
//! - **The frame**: with `frame`, every frame whose host is it or ends with
//!   `.` and it (never its path or query), cross-origin frames in their own
//!   process (OOPIFs: Stripe, Adyen, Braintree, Checkout.com) included,
//!   found by auto-attaching to the page's frame targets
//!   (`Target.setAutoAttach`, flattened sessions). Frames of different
//!   origins that each hold the selector: refused, `which_field`. Without
//!   `frame`, a `selector` is looked for in the top frame; with neither,
//!   the focused field is looked for in every frame.
//! - **The field's purpose**: a field for something else is refused,
//!   `wrong_field`: an `email`, `search` or `url` input, or one whose
//!   `autocomplete` names another purpose (`email`, `username`, a password,
//!   an address, a contradicting `cc-*`). A matching `cc-*`, `on`, `off`,
//!   none, or a word that names no purpose is taken, as many checkouts set.
//! - **The field**: everything the page sees runs in an isolated world of
//!   its frame (`Page.createIsolatedWorld`), never the page's own, so the
//!   page's scripts never see the node's functions or their arguments. A
//!   text field (`<input>`, `<textarea>`) is focused (`DOM.focus`, focus
//!   emulated so a window in the background takes it), cleared and
//!   selected. It is typed into as a person types (as
//!   masked fields such as Stripe Elements, IMask and Cleave need) only
//!   once its own frame confirms it holds focus (`document.hasFocus()` and
//!   the active element, through shadow roots, is the field). The typing is
//!   the frame's own (`insertText`, [`TYPE`]), never the tab's
//!   (`Input.insertText` goes wherever the tab's focus is by then): one call
//!   in the field's document looks again at its address and its focus and
//!   types, and no script of any page runs between the two. So the value
//!   goes into that document or nowhere: another frame's script that takes
//!   the focus takes nothing with it. A field focus never reached is set
//!   with the native prototype setter alone, `input` and `change`
//!   dispatched, as React, Vue and Angular's controlled fields need. What
//!   the field then holds is compared with the value, spaces and separators
//!   aside; a typed field that holds something else is cleared and set
//!   natively, never typed twice. A field that still does not hold it is
//!   cleared and refused, so no part of a value is left in a page.
//!   Residual: the field's own document may move focus to another of its
//!   fields as it is typed into; it is the page the value is for.
//! - **Never on screen**: checkouts take a card's number, expiry and CVV in
//!   `text` or `tel` inputs, which paint what they hold. Such a field is
//!   drawn as dots (`-webkit-text-security`, `mask!`) in the same turn of
//!   its document as the value goes in, before it does and again after the
//!   page's handlers ran, and watched from then on: a page that draws its
//!   form again and takes the mark and style off has them put back before
//!   its next frame is painted, long after the fill is answered. Its `type`
//!   is never changed: formatting, `inputmode` and the caret of the page's
//!   own field depend on it. The cardholder's name and a list are left as
//!   they are. A field emptied and refused (`not_taken`) stays drawn as
//!   dots, whatever is put in it next; so does a filled one its page reuses
//!   for another field (cosmetic: it only hides too much). Residual: a page
//!   that copies the value elsewhere, or puts another field in its place,
//!   paints that itself; one that takes the mark off each time it is put
//!   back, from an observer of its own, is given up on after 64 in a row
//!   (else neither would let the page go on) and ends with it readable,
//!   until it is filled again; and one that resets the field's style, then
//!   drops the adopted sheet, changes nothing of the field's that is
//!   watched.
//! - **A list** (`<select>`, as expiry months and years often are): its
//!   choices are read and matched here ([`pick_choice`]: `01`, `1`,
//!   `01 - January`, `Jan`; `2028` or `28`; a zero-based month list), and
//!   the one picked by its index: the value is never sent to the page.
//! - **Bounded**: the whole fill within [`FILL_WAIT`], less than the hub's
//!   own wait for its answer, in a task of its own beside the hub line.
//! - **Never in a sandbox**: a cloud sandbox neither says
//!   `vault_card_fill` nor fills one it is sent (`not_this_machine`).
//!
//!
//! **A vaulted login's field** ([`HubFrame::VaultLoginFill`], VS-1) goes
//! the same way, through the same one-at-a-time lock, loopback-only CDP,
//! isolated world and fixed refusals. Its owner allows it anywhere, or on
//! the sites he names alone: an order that names none (`allow_domains`, nor
//! the login's own `origins`, which a hub sends a node from before) is
//! filled as a card's is, into any secure page. One that names some is
//! pinned to them besides: the page's top frame, the field's frame as the
//! frame tree says it, and the field's live document (`document.URL`,
//! `isSecureContext`) each must be on `https://`, on a host of
//! `allow_domains` or under one, and on one of `origins` (or share one's
//! registrable domain, `pill_vault_sync::domain::origin_allowed`), else
//! `origin_mismatch` (`not_https`) before anything is typed: no loopback
//! `http://` exception, no `about:blank` frame. A password goes only into a
//! `password` input, a username only into a text or email one, a TOTP code
//! only into a text, number or tel one, never one whose `autocomplete`
//! names another purpose (`field_mismatch`).
//!
//! One whose order says so (`cua`) goes into no page: computer use types it
//! into the app or the prompt named ([`crate::cua::secret_fill`]). A login
//! kept to named sites never does.
//!
//! [`HubFrame::VaultCardFill`]: pill_proto::wire::HubFrame::VaultCardFill
//! [`HubFrame::VaultLoginFill`]: pill_proto::wire::HubFrame::VaultLoginFill

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use pill_proto::vault::{CardField, LoginField, VaultLoginCuaTarget};
use pill_proto::wire::{NodeFrame, VaultCardFill, VaultCardFilled, VaultLoginFill, VaultLoginFilled};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use zeroize::{Zeroize, Zeroizing};

use crate::cua::CuaRuntime;
use crate::node::Node;

/// How long a whole fill may take: less than the hub's wait for its answer
/// (20 s), so a slow browser is answered `timed_out`, never left silent.
pub const FILL_WAIT: Duration = Duration::from_secs(15);
/// Where the browser's DevTools endpoint is, named for Pill alone.
pub const ENDPOINT_ENV: &str = "PILL_VAULT_CDP_ENDPOINT";
/// Where the Dia bridge finds Dia's (`pill-dia-mcp`'s `cdp.js`).
pub const DIA_ENDPOINT_ENV: &str = "DIA_CDP_ENDPOINT";
pub const DIA_PORT_ENV: &str = "DIA_CDP_PORT";
pub const DEFAULT_PORT: u16 = 9222;
/// The most frame sessions attached in one page, and how deep frames in
/// frames are followed.
const MOST_SESSIONS: usize = 16;
const MOST_DEPTH: usize = 3;
/// How long the browser has, once it answered an auto-attach, to say the
/// frames it attached.
const ATTACH_QUIET: Duration = Duration::from_millis(150);
/// The most of a list's choices read.
const MOST_CHOICES: usize = 500;
/// Events kept while waiting for an answer.
const MOST_EVENTS: usize = 256;
/// The isolated world's name, in every frame it is made in.
const WORLD: &str = "pill-vault-fill";
/// The most of `/json/version` read.
const MOST_DISCOVERY: usize = 64 << 10;

/// One fill at a time on this node: held across a whole fill, so parallel
/// orders never interleave their focus and typing in one browser.
pub static FILLS: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

/// Why a fill did not happen: a fixed line each, with nothing in it the
/// order, the page or the browser said. No variant carries data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillError {
    /// The node is stopping.
    Stopping,
    /// No DevTools endpoint answered.
    NoBrowser,
    /// The endpoint, or the WebSocket it named, is not on this machine.
    NotLoopback,
    /// No tab named: only the agent's own tab, named, is ever filled.
    NoTarget,
    /// No page target with the id asked for.
    NoTab,
    /// The page, or the field's frame, is not served over HTTPS.
    Insecure,
    /// No frame whose address holds the text asked for.
    NoFrame,
    /// The selector is not valid CSS.
    BadSelector,
    /// Nothing matches the selector.
    NoField,
    /// No field holds focus.
    NoFocusedField,
    /// Several frames each hold a focused field, none in front.
    WhichField,
    /// The element takes neither text nor a choice.
    NotAField,
    /// The field is disabled or read-only.
    Locked,
    /// The field is for something else (its type, or its `autocomplete`).
    WrongField,
    /// A cloud sandbox: no card is filled here.
    NotHere,
    /// No choice of the list matches the card's field.
    NoChoice,
    /// The field did not hold the value once typed and set.
    NotTaken,
    /// The fill took longer than [`FILL_WAIT`].
    TimedOut,
    /// The browser refused a step, or the line to it broke.
    Browser,
    /// A login's page (or its field's frame) is on no origin of the
    /// login's own.
    OriginMismatch,
    /// A login's page is not on `https://`.
    NotHttps,
    /// The field is not one for the login's field (a password into no
    /// `password` input, a username into a search box).
    FieldMismatch,
    /// Computer use is off here, or not this thread's to use.
    CuaDisabled,
    /// No computer-use driver, or it did not start.
    NoCua,
    /// The member stopped the thread's computer use before it was typed.
    CuaStopped,
    /// The system does not let computer use type.
    CuaPermissionDenied,
    /// Another thread has the desktop, or the driver is at another step.
    CuaBusy,
    /// What the order names is not there, or takes no typing now.
    CuaBadTarget,
    /// The window the order names could not be read whole, so its field was
    /// not looked for: it is loading or gone, or it draws its own and has none
    /// to tell (a terminal), which the driver cannot tell apart. Said with
    /// [`FillError::CuaBadTarget`]'s code, which every hub gives back: one of
    /// its own would count on an older one.
    CuaUnread,
    /// The window takes no typing while others are in front of it (a WPF
    /// password box, on Windows): nothing was typed, and in front it would
    /// be. Said with [`FillError::CuaBadTarget`]'s code, as
    /// [`FillError::CuaUnread`] is.
    CuaBehind,
    /// A person took the desktop over from the thread: nothing was typed. Said
    /// with [`FillError::CuaBusy`]'s code, which every hub gives back.
    CuaHumanInControl,
    /// The driver was given the value, and did not say it typed it.
    CuaRefused,
}

impl FillError {
    pub fn code(self) -> &'static str {
        match self {
            FillError::Stopping => "node_stopping",
            FillError::NoBrowser => "no_browser",
            FillError::NotLoopback => "not_loopback",
            FillError::NoTarget => "no_target",
            FillError::NoTab => "no_tab",
            FillError::Insecure => "insecure_page",
            FillError::NoFrame => "no_frame",
            FillError::BadSelector => "bad_selector",
            FillError::NoField => "no_field",
            FillError::NoFocusedField => "no_focused_field",
            FillError::WhichField => "which_field",
            FillError::NotAField => "not_a_field",
            FillError::Locked => "field_locked",
            FillError::WrongField => "wrong_field",
            FillError::NotHere => "not_this_machine",
            FillError::NoChoice => "no_choice",
            FillError::NotTaken => "not_taken",
            FillError::TimedOut => "timed_out",
            FillError::Browser => "browser_refused",
            FillError::OriginMismatch => "origin_mismatch",
            FillError::NotHttps => "not_https",
            FillError::FieldMismatch => "field_mismatch",
            FillError::CuaDisabled => "cua_disabled",
            FillError::NoCua => "no_cua",
            FillError::CuaStopped => "cua_stopped",
            FillError::CuaPermissionDenied => "cua_permission_denied",
            FillError::CuaBusy | FillError::CuaHumanInControl => "cua_busy",
            FillError::CuaBadTarget | FillError::CuaUnread | FillError::CuaBehind => "cua_bad_target",
            FillError::CuaRefused => "cua_refused",
        }
    }

    fn words(self) -> &'static str {
        match self {
            FillError::Stopping => "the node is stopping: ask again once it is back",
            FillError::NoBrowser => "no browser answered on this machine: open Dia (or Chrome) with its debugging port",
            FillError::NotLoopback => "the browser's debugging endpoint is not on this machine",
            FillError::NoTarget => "name the agent's own tab to fill (`target`): no other is ever filled",
            FillError::NoTab => "no such tab is open (`target`)",
            FillError::Insecure => "the page is not served over HTTPS: nothing of the vault is filled there",
            FillError::NoFrame => "no frame of the tab has a host that is, or ends with, `frame`",
            FillError::BadSelector => "the selector is not valid CSS",
            FillError::NoField => "nothing in the page matches the selector",
            FillError::NoFocusedField => "no field is focused: name one (`selector`)",
            FillError::WhichField => "several frames could hold that field: name one (`frame`, `selector`)",
            FillError::NotAField => "that element takes neither text nor a choice",
            FillError::Locked => "the field is disabled or read-only",
            FillError::WrongField => "that field is for something else (its type or autocomplete): name the card's own field",
            FillError::NotHere => "this machine is a cloud sandbox: nothing of the vault is filled in one",
            FillError::NoChoice => "no choice in that list matches the card's field",
            FillError::NotTaken => "the field did not take the value (masked or limited): it was cleared",
            FillError::TimedOut => "the browser did not finish in time",
            FillError::Browser => "the browser refused a step of the fill",
            FillError::OriginMismatch => "the page is on none of the sites this login may be filled on",
            FillError::NotHttps => "the page is not served over HTTPS: a login is never filled there",
            FillError::FieldMismatch => "that field is not one for the login's field (its type or autocomplete): name the login's own field",
            FillError::CuaDisabled => "computer use is off on this machine, or this thread may not use it",
            FillError::NoCua => "computer use is not available on this machine: its driver was not found, or did not start",
            FillError::CuaStopped => "the person stopped this thread's computer use: don't try again until they ask",
            FillError::CuaPermissionDenied => "the system does not let computer use type (Accessibility): raise a computer_use ask",
            FillError::CuaBusy => "the desktop is in use, by another thread or another step: try again",
            FillError::CuaBadTarget => "nothing typed: look again and name its password field (`control`), or `focused` for a prompt",
            FillError::CuaUnread => "nothing typed: window gone or not read whole: look again once loaded; `focused` only if no fields",
            FillError::CuaBehind => "nothing typed: this window takes no background typing: use `delivery_mode: \"foreground\"`",
            FillError::CuaHumanInControl => "a person is in control of this screen: nothing typed: wait for them to hand it back",
            FillError::CuaRefused => "computer use did not say it typed it: check the field before you try again",
        }
    }

    /// What is said back: `code: words`.
    pub fn said(self) -> String {
        format!("{}: {}", self.code(), self.words())
    }
}

/// What is filled: a card's field, or a login's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Card(CardField),
    Login(LoginField),
}

impl What {
    fn as_str(self) -> &'static str {
        match self {
            What::Card(field) => field.as_str(),
            What::Login(field) => field.as_str(),
        }
    }
}

/// Everything of an order but its value, its texts trimmed and an empty
/// one taken as none. A login's carries the sites it is kept to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub field: Option<What>,
    pub target: Option<String>,
    pub selector: Option<String>,
    pub frame: Option<String>,
    /// The login's own sites, and the only ones (none: any).
    pub origins: Vec<String>,
    /// The only sites its owner lets it be filled on: the live host is one
    /// of these or under one, besides being on `origins` (none: any).
    pub allow_domains: Vec<String>,
    /// Typed by computer use, into what this names.
    pub cua: Option<VaultLoginCuaTarget>,
}

fn given(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// Take an order apart: its value, moved (never copied) into a buffer
/// wiped when dropped; the rest of it. Every field is taken, never moved
/// out, so the wire type may wipe itself when dropped.
pub fn split(mut order: VaultCardFill) -> (String, Ask, Zeroizing<String>) {
    let value = Zeroizing::new(std::mem::take(&mut order.value));
    let ask = Ask { field: Some(What::Card(order.field)), target: given(order.target.take()), selector: given(order.selector.take()), frame: given(order.frame_host.take()), ..Ask::default() };
    (std::mem::take(&mut order.id), ask, value)
}

/// As [`split`], a login's order: its origins kept beside the rest.
pub fn split_login(mut order: VaultLoginFill) -> (String, Ask, Zeroizing<String>) {
    let value = Zeroizing::new(std::mem::take(&mut order.value));
    let origins = std::mem::take(&mut order.origins).into_iter().map(|origin| origin.trim().to_owned()).filter(|origin| !origin.is_empty()).collect();
    let allow_domains = std::mem::take(&mut order.allow_domains).into_iter().map(|domain| domain.trim().to_owned()).filter(|domain| !domain.is_empty()).collect();
    let ask = Ask { field: Some(What::Login(order.field)), target: given(order.target.take()), selector: given(order.selector.take()), frame: given(order.frame_host.take()), origins, allow_domains, cua: order.cua.take() };
    (std::mem::take(&mut order.id), ask, value)
}

/// Take a login's fill order off the hub line: done in a task of its own,
/// answered by its own frame.
pub fn take_login(node: &Arc<Node>, order: VaultLoginFill) {
    if node.closing.load(std::sync::atomic::Ordering::Acquire) {
        refuse_login(node, order, FillError::Stopping);
        return;
    }
    let node = node.clone();
    let filler = Filler::from_env();
    tokio::spawn(async move {
        let filled = filler.answer_login_on(Some(node.shared.cua.as_ref()), order).await;
        node.link.send(NodeFrame::VaultLoginFilled(filled));
    });
}

/// Answer a login's order at once, refused, its value dropped unread.
pub fn refuse_login(node: &Arc<Node>, order: VaultLoginFill, error: FillError) {
    node.link.send(NodeFrame::VaultLoginFilled(refusal_login(order, error)));
}

/// What a refused login's order is answered.
pub fn refusal_login(order: VaultLoginFill, error: FillError) -> VaultLoginFilled {
    let (id, _, _) = split_login(order);
    VaultLoginFilled { id, ok: false, error: Some(error.said()) }
}

/// Take a fill order off the hub line: done in a task of its own, answered
/// by its own frame.
pub fn take(node: &Arc<Node>, order: VaultCardFill) {
    if node.closing.load(std::sync::atomic::Ordering::Acquire) {
        refuse(node, order, FillError::Stopping);
        return;
    }
    let node = node.clone();
    let filler = Filler::from_env();
    tokio::spawn(async move {
        let filled = filler.answer(order).await;
        node.link.send(NodeFrame::VaultCardFilled(filled));
    });
}

/// Answer an order at once, refused, its value dropped unread.
pub fn refuse(node: &Arc<Node>, order: VaultCardFill, error: FillError) {
    node.link.send(NodeFrame::VaultCardFilled(refusal(order, error)));
}

/// What a refused order is answered.
pub fn refusal(order: VaultCardFill, error: FillError) -> VaultCardFilled {
    let (id, _, _) = split(order);
    VaultCardFilled { id, ok: false, error: Some(error.said()) }
}

/// What types a login's field where no browser does, and whose step it is.
#[derive(Clone, Copy, Default)]
struct Typist<'a> {
    desktop: Option<&'a CuaRuntime>,
    thread: Option<&'a pill_proto::ThreadId>,
}

/// Where the browser is, and how long a fill may take.
#[derive(Clone, Debug)]
pub struct Filler {
    pub endpoint: String,
    pub wait: Duration,
}

impl Filler {
    /// As this process's environment says ([`endpoint_from`]).
    pub fn from_env() -> Filler {
        let var = |name| std::env::var(name).ok();
        Filler { endpoint: endpoint_from(var(ENDPOINT_ENV), var(DIA_ENDPOINT_ENV), var(DIA_PORT_ENV)), wait: FILL_WAIT }
    }

    /// Refused at once what needs no browser: never behind another fill.
    /// Then one at a time, the wait for the one before counted in the
    /// bound. The value is dropped (wiped) before this returns.
    async fn run(&self, ask: &Ask, value: Zeroizing<String>, by: Typist<'_>) -> Result<(), FillError> {
        let done = match (self.ready(ask), &ask.cua, ask.field) {
            (Err(error), ..) => Err(error),
            // Bounded, and one at a time, where it is typed: it waits for
            // the desktop, never for a browser.
            (Ok(()), Some(target), Some(What::Login(field))) => match by.desktop {
                Some(desktop) => desktop.type_secret(by.thread, field, target, &value, self.wait).await,
                None => Err(FillError::NoCua),
            },
            (Ok(()), ..) => {
                let one = async {
                    let _turn = FILLS.lock().await;
                    self.fill(ask, &value).await
                };
                match tokio::time::timeout(self.wait, one).await {
                    Ok(done) => done,
                    Err(_) => Err(FillError::TimedOut),
                }
            }
        };
        drop(value);
        done
    }

    /// [`Filler::answer_login_on`], with no desktop to type on.
    pub async fn answer_login(&self, order: VaultLoginFill) -> VaultLoginFilled {
        self.answer_login_on(None, order).await
    }

    /// Fill a login's field as `order` asks, within [`Filler::wait`], only
    /// where it may be, into a page or, on `desktop`, through computer use,
    /// and say how it went: never the value.
    pub async fn answer_login_on(&self, desktop: Option<&CuaRuntime>, order: VaultLoginFill) -> VaultLoginFilled {
        let login = order.login.clone();
        let thread = order.thread.clone();
        let (id, ask, value) = split_login(order);
        let started = Instant::now();
        let done = self.run(&ask, value, Typist { desktop, thread: thread.as_ref() }).await;
        let field = ask.field.map(What::as_str).unwrap_or_default();
        let ms = started.elapsed().as_millis() as u64;
        match done {
            Ok(()) => {
                tracing::info!(id = %id, login = %login, field, thread = ?thread, ms, "a login's field was filled");
                VaultLoginFilled { id, ok: true, error: None }
            }
            Err(error) => {
                tracing::info!(id = %id, login = %login, field, thread = ?thread, ms, error = error.code(), "a login's field was not filled");
                VaultLoginFilled { id, ok: false, error: Some(error.said()) }
            }
        }
    }

    /// Fill as `order` asks, within [`Filler::wait`], and say how it went.
    pub async fn answer(&self, order: VaultCardFill) -> VaultCardFilled {
        let card = order.card.clone();
        let thread = order.thread.clone();
        let (id, ask, value) = split(order);
        let started = Instant::now();
        let done = self.run(&ask, value, Typist::default()).await;
        let field = ask.field.map(What::as_str).unwrap_or_default();
        let ms = started.elapsed().as_millis() as u64;
        match done {
            Ok(()) => {
                tracing::info!(id = %id, card = %card, field, thread = ?thread, ms, "a card's field was filled in the browser");
                VaultCardFilled { id, ok: true, error: None }
            }
            Err(error) => {
                tracing::info!(id = %id, card = %card, field, thread = ?thread, ms, error = error.code(), "a card's field was not filled");
                VaultCardFilled { id, ok: false, error: Some(error.said()) }
            }
        }
    }

    /// What is refused before waiting on another fill or reaching the
    /// browser: a field this node does not fill, no target, an endpoint
    /// that is not on this machine. For computer use, which needs neither: a
    /// login kept to named sites, or to its own, for an app is on none (the
    /// hub refused it first).
    pub fn ready(&self, ask: &Ask) -> Result<(), FillError> {
        let field = what_fillable(ask.field.ok_or(FillError::NotAField)?)?;
        if ask.cua.is_some() {
            return match field {
                What::Card(_) => Err(FillError::NotAField),
                What::Login(_) if !ask.allow_domains.is_empty() || !ask.origins.is_empty() => Err(FillError::OriginMismatch),
                What::Login(_) => Ok(()),
            };
        }
        ask.target.as_deref().ok_or(FillError::NoTarget)?;
        pinned(Url::parse(&self.endpoint).map_err(|_| FillError::NoBrowser)?).map(drop)
    }

    /// The fill itself, unbounded: [`Filler::answer`] bounds it.
    pub async fn fill(&self, ask: &Ask, value: &Zeroizing<String>) -> Result<(), FillError> {
        let field = what_fillable(ask.field.ok_or(FillError::NotAField)?)?;
        // Only the tab the agent names: never the one in front, never a
        // window a person is using.
        let target = ask.target.as_deref().ok_or(FillError::NoTarget)?;
        let mut cdp = Cdp::open(&self.endpoint).await?;
        let done = fill_in(&mut cdp, ask, target, field, value).await;
        cdp.close().await;
        done
    }
}

/// The endpoint, from Pill's own variable, else the Dia bridge's endpoint,
/// else its port on loopback (9222 when unset or not a port).
pub fn endpoint_from(pill: Option<String>, dia: Option<String>, port: Option<String>) -> String {
    if let Some(endpoint) = given(pill).or_else(|| given(dia)) {
        return endpoint;
    }
    let port = port.and_then(|port| port.trim().parse::<u16>().ok()).filter(|port| *port > 0).unwrap_or(DEFAULT_PORT);
    format!("http://{}:{port}", Ipv4Addr::LOCALHOST)
}

/// The address dialled for `url`: on loopback, `localhost` as
/// `127.0.0.1` (never resolved, so no name can lead elsewhere).
pub fn pinned(mut url: Url) -> Result<Url, FillError> {
    if !is_loopback(&url) {
        return Err(FillError::NotLoopback);
    }
    if url.host_str().is_some_and(|host| host.eq_ignore_ascii_case("localhost")) {
        url.set_host(Some("127.0.0.1")).map_err(|_| FillError::NoBrowser)?;
    }
    Ok(url)
}

/// Whether an address is on this machine: `localhost` or a loopback IP.
pub fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let bare = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')).unwrap_or(host);
    host.eq_ignore_ascii_case("localhost") || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

// ------------------------------------------------------------------ CDP

/// One line to the browser's DevTools, its sessions flattened onto it.
/// Calls are made one at a time; events that come meanwhile are kept.
struct Cdp {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next: u64,
    events: VecDeque<Value>,
}

impl Cdp {
    /// The browser's own WebSocket: `ws://` as given, or the one an
    /// `http://` endpoint names at `/json/version`. Both on loopback.
    async fn open(endpoint: &str) -> Result<Cdp, FillError> {
        let url = pinned(Url::parse(endpoint).map_err(|_| FillError::NoBrowser)?)?;
        let socket = match url.scheme() {
            "ws" | "wss" => url,
            "http" | "https" => {
                // Never redirected (off this machine, or anywhere), and read
                // to at most `MOST_DISCOVERY`.
                let client = reqwest::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(Duration::from_secs(3))
                    .build()
                    .map_err(|_| FillError::NoBrowser)?;
                let version = url.join("/json/version").map_err(|_| FillError::NoBrowser)?;
                let mut answer = client.get(version).send().await.map_err(|_| FillError::NoBrowser)?;
                if !answer.status().is_success() {
                    return Err(FillError::NoBrowser);
                }
                let mut body = Vec::new();
                while let Some(piece) = answer.chunk().await.map_err(|_| FillError::NoBrowser)? {
                    if body.len() + piece.len() > MOST_DISCOVERY {
                        return Err(FillError::NoBrowser);
                    }
                    body.extend_from_slice(&piece);
                }
                let said: Value = serde_json::from_slice(&body).map_err(|_| FillError::NoBrowser)?;
                let named = said.get("webSocketDebuggerUrl").and_then(Value::as_str).ok_or(FillError::NoBrowser)?;
                pinned(Url::parse(named).map_err(|_| FillError::NoBrowser)?)?
            }
            _ => return Err(FillError::NoBrowser),
        };
        let (ws, _) = tokio_tungstenite::connect_async(socket.as_str()).await.map_err(|_| FillError::NoBrowser)?;
        Ok(Cdp { ws, next: 0, events: VecDeque::new() })
    }

    async fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<Value, FillError> {
        let params = Zeroizing::new(params.to_string());
        self.call_text(session, method, &params).await
    }

    /// A call whose params are given as JSON text: a value's own calls
    /// build theirs in a wiped buffer, never in a [`Value`].
    async fn call_text(&mut self, session: Option<&str>, method: &str, params: &str) -> Result<Value, FillError> {
        self.next += 1;
        let id = self.next;
        let mut text = Zeroizing::new(String::with_capacity(params.len() + 128));
        text.push_str("{\"id\":");
        text.push_str(&id.to_string());
        text.push_str(",\"method\":");
        text.push_str(&Value::from(method).to_string());
        if let Some(session) = session {
            text.push_str(",\"sessionId\":");
            text.push_str(&Value::from(session).to_string());
        }
        text.push_str(",\"params\":");
        text.push_str(params);
        text.push('}');
        self.ws.send(Message::Text(std::mem::take(&mut *text))).await.map_err(|_| FillError::Browser)?;
        loop {
            let message = self.ws.next().await.ok_or(FillError::Browser)?.map_err(|_| FillError::Browser)?;
            let Message::Text(mut said) = message else { continue };
            let parsed = serde_json::from_str::<Value>(&said);
            said.zeroize();
            let Ok(mut said) = parsed else { continue };
            if said.get("id").and_then(Value::as_u64) == Some(id) {
                if said.get("error").is_some() {
                    return Err(FillError::Browser);
                }
                return Ok(said.get_mut("result").map(Value::take).unwrap_or(Value::Null));
            }
            if said.get("method").is_some() {
                if self.events.len() >= MOST_EVENTS {
                    self.events.pop_front();
                }
                self.events.push_back(said);
            }
        }
    }

    /// Keep what the browser says until it is quiet for `quiet`.
    async fn settle(&mut self, quiet: Duration) {
        while let Ok(Some(Ok(message))) = tokio::time::timeout(quiet, self.ws.next()).await {
            if let Message::Text(said) = message
                && let Ok(said) = serde_json::from_str::<Value>(&said)
                && said.get("method").is_some()
            {
                if self.events.len() >= MOST_EVENTS {
                    self.events.pop_front();
                }
                self.events.push_back(said);
            }
        }
    }

    /// Frames the browser attached under `session` since last asked.
    fn attached_under(&mut self, session: &str) -> Vec<(String, String)> {
        let mut found = Vec::new();
        self.events.retain(|event| {
            let attached = event.get("method").and_then(Value::as_str) == Some("Target.attachedToTarget") && event.get("sessionId").and_then(Value::as_str) == Some(session);
            if attached {
                let params = &event["params"];
                if params["targetInfo"]["type"].as_str() == Some("iframe")
                    && let Some(child) = params["sessionId"].as_str()
                {
                    found.push((child.to_owned(), params["targetInfo"]["targetId"].as_str().unwrap_or_default().to_owned()));
                }
            }
            !attached
        });
        found
    }

    /// Ends the line: every session on it is detached with it.
    async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_millis(500), self.ws.close(None)).await;
    }
}

// -------------------------------------------------------- the page's side

/// What runs in the page, each in the frame's isolated world. Each starts
/// with a marker (`/*pill:…*/`) a test's browser knows it by. None takes
/// the value but [`TYPE`], [`VERIFY`] and [`SET`]; none ever gives it back.
const FIND: &str = r#"function(selector, strict) { /*pill:find*/
  let el = null;
  if (selector) {
    el = document.querySelector(selector);
  } else {
    if (strict && !document.hasFocus()) return null;
    el = document.activeElement;
    while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
    if (!el) return null;
    const tag = String(el.tagName || '').toUpperCase();
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') return null;
  }
  return el || null;
}"#;

const DESCRIBE: &str = r#"function() { /*pill:describe*/
  const el = this;
  const doc = el.ownerDocument || document;
  const win = doc.defaultView || window;
  return {
    tag: String(el.tagName || '').toLowerCase(),
    type: String(el.type || '').toLowerCase(),
    disabled: !!el.disabled,
    readOnly: !!el.readOnly,
    maxLength: typeof el.maxLength === 'number' ? el.maxLength : -1,
    multiple: !!el.multiple,
    autocomplete: String(el.getAttribute('autocomplete') || '').toLowerCase(),
    url: String(doc.URL || ''),
    secureContext: !!(win && win.isSecureContext)
  };
}"#;

const CLEAR: &str = r#"function() { /*pill:clear*/
  const el = this;
  try { el.focus(); } catch (e) {}
  const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const set = Object.getOwnPropertyDescriptor(proto, 'value').set;
  if (el.value !== '') {
    set.call(el, '');
    el.dispatchEvent(new Event('input', { bubbles: true }));
  }
  try { el.select(); } catch (e) {}
  let active = document.activeElement;
  while (active && active.shadowRoot && active.shadowRoot.activeElement) active = active.shadowRoot.activeElement;
  return document.hasFocus() && active === el;
}"#;

/// Whether a field's document is still the one that was checked, for the
/// functions that put a value in it: `here()`, over their `el` and `url`. The
/// field is in its document, which is where `url` says (the same origin, or
/// for one with none the same address), and a secure context.
macro_rules! here {
    () => {
        r#"
  const at = (u) => { try { const o = new URL(u).origin; return o === 'null' ? String(u) : o; } catch (e) { return String(u); } };
  const here = () => el.isConnected && el.ownerDocument === document && at(document.URL) === at(url) && window.isSecureContext;
"#
    };
}

/// Draws a field as dots, for the functions that put a value in it: `mask()`,
/// over their `el`. On the field's own style, which its handlers may reset,
/// and by a sheet adopted in its shadow root, if in one, and its document;
/// only where none can be adopted by a `<style>`, which a page's content
/// policy refuses and reports. What is there already is not added again.
/// `keep()`, before a value goes in, has it put back whenever the page takes
/// it off: one observer to a field, however often it is filled (a browser
/// gives every fill of a document the same world, by its name). 64 times
/// without letting the page go on, then no more until it is filled again.
/// Neither throws, whatever the page made of its document. `mask()` may run
/// the page's own code (an element that watches its attributes): look
/// [`here`] again after it.
macro_rules! mask {
    () => {
        r#"
  const mark = 'data-pill-vault-masked';
  const dots = () => el.getAttribute(mark) === '1' && (el.isConnected ? getComputedStyle(el) : el.style).webkitTextSecurity === 'disc';
  const keep = () => {
    try {
      // The page's own `id`s are globals here too: only a set is ours.
      if (!(globalThis.pillVaultKept instanceof WeakSet)) globalThis.pillVaultKept = new WeakSet();
      const kept = globalThis.pillVaultKept;
      if (kept.has(el)) return;
      let left = 64;
      const watch = new MutationObserver(() => {
        if (dots()) return;
        if (left === 0) { kept.delete(el); return watch.disconnect(); }
        if (left === 64) setTimeout(() => { left = 64; }, 0);
        left -= 1;
        mask();
        // Ours alone, unless marking it had the page take it off again. Not
        // `dots()`: a field that is not rendered (its host has no slot for
        // it now) has no computed style, so each of ours would count as one
        // more of the page's.
        if (el.getAttribute(mark) === '1' && el.style.webkitTextSecurity === 'disc') watch.takeRecords();
      });
      watch.observe(el, { attributes: true, attributeFilter: ['style', mark] });
      kept.add(el);
    } catch (e) {}
  };
  const mask = () => {
    const marked = '[' + mark + '="1"]';
    const rule = marked + ' { -webkit-text-security: disc !important; text-security: disc !important; }';
    const ours = (sheet) => {
      try {
        const said = sheet.cssRules.length === 1 && !sheet.disabled && sheet.cssRules[0];
        return !!said && said.selectorText === marked && said.style.getPropertyValue('-webkit-text-security') === 'disc'
          && said.style.getPropertyPriority('-webkit-text-security') === 'important';
      } catch (e) { return false; }
    };
    // Looked up first: marking it may have the page move it elsewhere.
    const doc = el.ownerDocument;
    const root = el.getRootNode();
    try {
      el.setAttribute(mark, '1');
      el.style.setProperty('-webkit-text-security', 'disc', 'important');
      el.style.setProperty('text-security', 'disc', 'important');
    } catch (e) {}
    for (const scope of root !== doc && root.host ? [root, doc] : [doc]) {
      try {
        if (!scope.adoptedStyleSheets.some(ours)) {
          const sheet = new CSSStyleSheet();
          sheet.replaceSync(rule);
          scope.adoptedStyleSheets = [...scope.adoptedStyleSheets, sheet];
        }
        continue;
      } catch (e) {}
      try {
        const into = scope === doc ? doc.head || doc.documentElement : scope;
        if (into && !Array.from(scope.querySelectorAll('style[data-pill-vault-mask="1"]')).some((s) => s.textContent === rule)) {
          const style = doc.createElement('style');
          style.setAttribute('data-pill-vault-mask', '1');
          style.textContent = rule;
          into.appendChild(style);
        }
      } catch (e) {}
    }
  };
"#
    };
}

/// Types `text` where [`CLEAR`] left the field focused, all in one turn of
/// the document's own: it is still the one checked ([`here`]), and the field
/// is what it has focused, or nothing is typed. `focus()` and `select()` run the
/// page's own handlers, so the focus is looked at after them. `masked`: drawn
/// as dots (`mask!`) before it is typed, and again after its handlers; only
/// in the document checked, so looked at before that as well as after.
const TYPE: &str = concat!(r#"function(text, url, masked) { /*pill:type*/
  const el = this;"#, here!(), mask!(), r#"  if (!here()) return 'moved';
  try { el.focus(); } catch (e) {}
  try { el.select(); } catch (e) {}
  if (!here()) return 'moved';
  if (masked) { keep(); mask(); }
  let active = document.activeElement;
  while (active && active.shadowRoot && active.shadowRoot.activeElement) active = active.shadowRoot.activeElement;
  if (active !== el) return 'unfocused';
  if (!here()) return 'moved';
  const typed = document.execCommand('insertText', false, text);
  if (masked) mask();
  return typed ? 'typed' : 'unfocused';
}"#);

const VERIFY: &str = r#"function(expected) { /*pill:verify*/
  const norm = (s) => String(s == null ? '' : s).toLowerCase().replace(/[\s\/.\-]/g, '');
  const got = norm(this.value);
  if (!got) return 'empty';
  return got === norm(expected) ? 'same' : 'other';
}"#;

/// Sets the field, its document still the one checked ([`here`]): looked at
/// before its `focus()`, whose handlers are the page's own, and again right
/// before the value goes in. `masked`: as [`TYPE`].
const SET: &str = concat!(r#"function(text, url, masked) { /*pill:set*/
  const el = this;"#, here!(), mask!(), r#"  if (!here()) return false;
  const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const set = Object.getOwnPropertyDescriptor(proto, 'value').set;
  try { el.focus(); } catch (e) {}
  if (!here()) return false;
  if (masked) { keep(); mask(); }
  if (!here()) return false;
  set.call(el, text);
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  if (masked) mask();
  return true;
}"#);

const CHANGE: &str = concat!(r#"function(masked) { /*pill:change*/
  const el = this;"#, mask!(), r#"  el.dispatchEvent(new Event('change', { bubbles: true }));
  if (masked) mask();
  return true;
}"#);

const OPTIONS: &str = r#"function(most) { /*pill:options*/
  return Array.from(this.options || []).slice(0, most).map((o) => ({
    value: String(o.value == null ? '' : o.value),
    label: String(o.label || o.text || '').trim(),
    disabled: !!o.disabled
  }));
}"#;

const PICK: &str = r#"function(index) { /*pill:pick*/
  const el = this;
  const opt = el.options[index];
  if (!opt) return false;
  try { el.focus(); } catch (e) {}
  const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set;
  set.call(el, opt.value);
  el.selectedIndex = index;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  return el.selectedIndex === index;
}"#;

/// A page target: its id and session once attached.
#[derive(Clone, Debug)]
struct Tab {
    session: String,
}

/// A frame of the tab, and the session that owns it (the page's, or a
/// cross-origin frame's own).
#[derive(Clone, Debug, PartialEq, Eq)]
struct FrameAt {
    session: String,
    id: String,
    url: String,
    top: bool,
}

/// A field found in a frame: its object in that frame's isolated world,
/// and the frame's address.
#[derive(Clone, Debug)]
struct Located {
    session: String,
    object: String,
    url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Described {
    tag: String,
    #[serde(rename = "type")]
    kind: String,
    disabled: bool,
    read_only: bool,
    max_length: i64,
    multiple: bool,
    autocomplete: String,
    url: String,
    secure_context: bool,
}

/// A choice of a `<select>`, as its page says it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub disabled: bool,
}

async fn fill_in(cdp: &mut Cdp, ask: &Ask, target: &str, field: What, value: &Zeroizing<String>) -> Result<(), FillError> {
    let tab = open_tab(cdp, target).await?;
    // Frames in their own process are looked for only where a frame is
    // named, or the focused field may be in one.
    let wide = ask.frame.is_some() || ask.selector.is_none();
    let frames = frames_of(cdp, &tab.session, wide).await?;
    let candidates: Vec<&FrameAt> = match (&ask.frame, &ask.selector) {
        (Some(wanted), _) => frames.iter().filter(|frame| frame_matches(&frame.url, wanted)).collect(),
        (None, Some(_)) => frames.iter().filter(|frame| frame.top).collect(),
        (None, None) => frames.iter().collect(),
    };
    if candidates.is_empty() {
        return Err(FillError::NoFrame);
    }
    // The page itself must be secure before anything in it is looked at.
    let top = frames.iter().find(|frame| frame.top).ok_or(FillError::Browser)?;
    if let What::Login(_) = field {
        // A login's page is held to the sites it may be filled on before
        // anything in it is looked at; so is the frame its field is in, once
        // found.
        login_place(&top.url, &ask.origins, &ask.allow_domains)?;
    } else if !secure_page(&top.url) {
        return Err(FillError::Insecure);
    }
    let located = locate(cdp, &candidates, ask.selector.as_deref()).await?;
    match field {
        What::Login(_) => login_frame(&located.url, &ask.origins, &ask.allow_domains)?,
        What::Card(_) if !secure_frame(&located.url) => return Err(FillError::Insecure),
        What::Card(_) => {}
    }
    put(cdp, &tab, &located, ask.frame.as_deref(), (ask.origins.as_slice(), ask.allow_domains.as_slice()), field, value).await
}

/// Whether a login may be filled into a page at `url`. With `allow` (the
/// only sites its owner lets it be filled on): on `https://`, its host one of
/// these or under one, never widened to its registrable domain; with
/// `origins`, besides or alone, as [`login_origin`]. With neither, any
/// secure page, as a card's ([`secure_page`]).
pub fn login_place(url: &str, origins: &[String], allow: &[String]) -> Result<(), FillError> {
    if allow.is_empty() && origins.is_empty() {
        return if secure_page(url) { Ok(()) } else { Err(FillError::Insecure) };
    }
    if !allow.is_empty() {
        if !Url::parse(url).is_ok_and(|url| url.scheme() == "https") {
            return Err(FillError::NotHttps);
        }
        if !pill_vault_sync::domain::host_within(url, allow) {
            return Err(FillError::OriginMismatch);
        }
    }
    if origins.is_empty() { Ok(()) } else { login_origin(url, origins) }
}

/// As [`login_place`], of a frame in such a page: where no site is named,
/// one with no address of its own too ([`secure_frame`]).
pub fn login_frame(url: &str, origins: &[String], allow: &[String]) -> Result<(), FillError> {
    if allow.is_empty() && origins.is_empty() {
        return if secure_frame(url) { Ok(()) } else { Err(FillError::Insecure) };
    }
    login_place(url, origins, allow)
}

/// Whether a page is on one of a login's own sites (`origins`, or one's
/// registrable domain): on `https://`. Never a loopback `http://` page,
/// never a frame with no address of its own.
pub fn login_origin(url: &str, origins: &[String]) -> Result<(), FillError> {
    pill_vault_sync::domain::origin_allowed(url, origins).map_err(|refused| match refused {
        pill_vault_sync::domain::OriginRefusal::NotHttps => FillError::NotHttps,
        pill_vault_sync::domain::OriginRefusal::OriginMismatch => FillError::OriginMismatch,
    })
}

/// Whether a page may be filled: `https://`, or `http://` on this machine
/// (a local page, a test's).
pub fn secure_page(url: &str) -> bool {
    match Url::parse(url) {
        Ok(url) if url.scheme() == "https" => true,
        Ok(url) if url.scheme() == "http" => is_loopback(&url),
        _ => false,
    }
}

/// Whether a frame of a secure page may be filled: as a page, or one with
/// no address of its own (`about:blank`, `about:srcdoc`), which is its
/// parent's origin.
pub fn secure_frame(url: &str) -> bool {
    secure_page(url) || url == "about:blank" || url == "about:srcdoc"
}

/// Whether the document the field lives in, as it is now, may be filled:
/// its own address secure (or none of its own), and the browser's own word
/// that it is a secure context (`isSecureContext`, over the whole chain of
/// frames above it, which no embedder can mask as it can
/// `location.ancestorOrigins`).
pub fn secure_live(url: &str, secure_context: bool) -> bool {
    secure_context && (secure_page(url) || url == "about:blank" || url == "about:srcdoc")
}

/// Whether a frame's host is `wanted`, or ends with `.` and it, case
/// aside: never its path, query or fragment. `wanted` may be given as a
/// whole address, its host then taken.
pub fn frame_matches(url: &str, wanted: &str) -> bool {
    let wanted = wanted.trim();
    let wanted = match Url::parse(wanted) {
        Ok(given) if given.host_str().is_some() => given.host_str().unwrap_or_default().to_ascii_lowercase(),
        _ => wanted.trim_start_matches('.').to_ascii_lowercase(),
    };
    if wanted.is_empty() {
        return false;
    }
    let Some(host) = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_ascii_lowercase)) else { return false };
    host == wanted || host.strip_suffix(&wanted).is_some_and(|head| head.ends_with('.'))
}

/// A frame's origin, for telling frames apart: its scheme, host and port.
fn origin_of(url: &str) -> String {
    Url::parse(url).map(|url| url.origin().ascii_serialization()).unwrap_or_else(|_| url.to_owned())
}

async fn attach(cdp: &mut Cdp, target: &str) -> Result<String, FillError> {
    let attached = cdp.call(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true })).await?;
    attached.get("sessionId").and_then(Value::as_str).map(str::to_owned).ok_or(FillError::Browser)
}

/// Attach to the page target named (a CDP target id), and nothing else.
async fn open_tab(cdp: &mut Cdp, target: &str) -> Result<Tab, FillError> {
    let listed = cdp.call(None, "Target.getTargets", json!({})).await?;
    let page = listed["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|info| info["type"].as_str() == Some("page"))
        .filter_map(|info| info["targetId"].as_str())
        .find(|page| page.eq_ignore_ascii_case(target))
        .map(str::to_owned)
        .ok_or(FillError::NoTab)?;
    Ok(Tab { session: attach(cdp, &page).await? })
}

/// Every frame of the tab: the page's own frame tree and, when `wide`,
/// the frames each cross-origin frame's own session holds (a frame owned
/// by its own session is taken from there, never from its parent's tree).
async fn frames_of(cdp: &mut Cdp, page: &str, wide: bool) -> Result<Vec<FrameAt>, FillError> {
    let mut sessions: Vec<(String, usize)> = vec![(page.to_owned(), 0)];
    if wide {
        let mut at = 0;
        while at < sessions.len() {
            let (session, depth) = sessions[at].clone();
            at += 1;
            if depth >= MOST_DEPTH {
                continue;
            }
            if cdp.call(Some(&session), "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true })).await.is_err() {
                continue;
            }
            cdp.settle(ATTACH_QUIET).await;
            for (child, _) in cdp.attached_under(&session) {
                if sessions.len() < MOST_SESSIONS {
                    sessions.push((child, depth + 1));
                }
            }
        }
    }
    let mut frames: Vec<FrameAt> = Vec::new();
    for (index, (session, _)) in sessions.iter().enumerate() {
        let tree = match cdp.call(Some(session), "Page.getFrameTree", json!({})).await {
            Ok(tree) => tree,
            Err(error) if index == 0 => return Err(error),
            Err(_) => continue,
        };
        let mut found = Vec::new();
        flatten_tree(&tree["frameTree"], &mut found);
        for (position, (id, url)) in found.into_iter().enumerate() {
            let frame = FrameAt { session: session.clone(), id, url, top: index == 0 && position == 0 };
            // A frame's own session holds it (its root): it wins over the
            // parent's tree, where it cannot be reached.
            match frames.iter_mut().find(|known| known.id == frame.id) {
                Some(known) if index > 0 && position == 0 => *known = frame,
                Some(_) => {}
                None => frames.push(frame),
            }
        }
    }
    Ok(frames)
}

fn flatten_tree(tree: &Value, found: &mut Vec<(String, String)>) {
    if let Some(id) = tree["frame"]["id"].as_str() {
        found.push((id.to_owned(), tree["frame"]["url"].as_str().unwrap_or_default().to_owned()));
    }
    if let Some(children) = tree["childFrames"].as_array() {
        for child in children {
            flatten_tree(child, found);
        }
    }
}

async fn world(cdp: &mut Cdp, frame: &FrameAt) -> Result<i64, FillError> {
    let made = cdp.call(Some(&frame.session), "Page.createIsolatedWorld", json!({ "frameId": frame.id, "worldName": WORLD, "grantUniveralAccess": false })).await?;
    made.get("executionContextId").and_then(Value::as_i64).ok_or(FillError::Browser)
}

/// Find the field: by selector in the frames that have it (all of one
/// origin, the first of them; of several origins, refused), or the one
/// focused (in the frame whose document has focus; else the one frame that
/// holds a focused field).
async fn locate(cdp: &mut Cdp, frames: &[&FrameAt], selector: Option<&str>) -> Result<Located, FillError> {
    let passes: &[bool] = if selector.is_some() { &[true] } else { &[true, false] };
    for &strict in passes {
        let mut found = Vec::new();
        for frame in frames {
            let Ok(context) = world(cdp, frame).await else { continue };
            let params = json!({
                "functionDeclaration": FIND,
                "executionContextId": context,
                "arguments": [{ "value": selector }, { "value": strict }],
                "returnByValue": false,
            });
            let Ok(said) = cdp.call(Some(&frame.session), "Runtime.callFunctionOn", params).await else { continue };
            if said.get("exceptionDetails").is_some() {
                if selector.is_some() {
                    return Err(FillError::BadSelector);
                }
                continue;
            }
            if let Some(object) = said["result"]["objectId"].as_str() {
                let located = Located { session: frame.session.clone(), object: object.to_owned(), url: frame.url.clone() };
                if selector.is_none() && strict {
                    return Ok(located);
                }
                found.push(located);
            }
        }
        // By selector: every frame that holds it, all of one origin, or
        // refused: never the first of several origins.
        if selector.is_some() {
            let mut origins: Vec<String> = found.iter().map(|located| origin_of(&located.url)).collect();
            origins.sort();
            origins.dedup();
            return match (found.len(), origins.len()) {
                (0, _) => Err(FillError::NoField),
                (_, 1) => Ok(found.remove(0)),
                _ => Err(FillError::WhichField),
            };
        }
        if !strict {
            return match found.len() {
                0 => Err(FillError::NoFocusedField),
                1 => Ok(found.remove(0)),
                _ => Err(FillError::WhichField),
            };
        }
    }
    Err(if selector.is_some() { FillError::NoField } else { FillError::NoFocusedField })
}

/// Call one of the page's functions on the field, its arguments given.
async fn on_field(cdp: &mut Cdp, field: &Located, declaration: &str, arguments: Value) -> Result<Value, FillError> {
    let params = json!({ "functionDeclaration": declaration, "objectId": field.object, "arguments": arguments, "returnByValue": true });
    let said = cdp.call(Some(&field.session), "Runtime.callFunctionOn", params).await?;
    if said.get("exceptionDetails").is_some() {
        return Err(FillError::Browser);
    }
    Ok(said["result"]["value"].clone())
}

/// As [`on_field`], its first argument the value (or text made of it), then
/// `rest`, none of it secret: the call's text built in a wiped buffer.
async fn on_field_with(cdp: &mut Cdp, field: &Located, declaration: &str, secret: &str, rest: &[Value]) -> Result<Value, FillError> {
    let quoted = Zeroizing::new(serde_json::to_string(secret).map_err(|_| FillError::Browser)?);
    let declared = Value::from(declaration).to_string();
    let rest: String = rest.iter().map(|value| format!("}},{{\"value\":{value}")).collect();
    // Room for all of it, so it is never copied out of a smaller one.
    let mut params = Zeroizing::new(String::with_capacity(quoted.len() + declared.len() + field.object.len() * 2 + rest.len() + 160));
    params.push_str("{\"functionDeclaration\":");
    params.push_str(&declared);
    params.push_str(",\"objectId\":");
    params.push_str(&Value::from(field.object.as_str()).to_string());
    params.push_str(",\"arguments\":[{\"value\":");
    params.push_str(&quoted);
    params.push_str(&rest);
    params.push_str("}],\"returnByValue\":true}");
    let said = cdp.call_text(Some(&field.session), "Runtime.callFunctionOn", &params).await?;
    if said.get("exceptionDetails").is_some() {
        return Err(FillError::Browser);
    }
    Ok(said["result"]["value"].clone())
}

/// The input types a card's field may be typed into: never `email`,
/// `search` or `url`, whose text goes to autosave, search and analytics.
fn takes_text(kind: &str) -> bool {
    matches!(kind, "" | "text" | "tel" | "number" | "password")
}

/// The `autocomplete` purposes a card's field answers to.
fn card_purposes(field: CardField) -> &'static [&'static str] {
    match field {
        CardField::CardNumber => &["cc-number"],
        CardField::Cardholder => &["cc-name", "cc-given-name", "cc-additional-name", "cc-family-name", "name"],
        CardField::CardExpiry => &["cc-exp"],
        CardField::CardExpMonth => &["cc-exp-month", "cc-exp"],
        CardField::CardExpYear => &["cc-exp-year", "cc-exp"],
        CardField::CardCvv => &["cc-csc"],
        // Refused before the browser is reached ([`fillable`]).
        CardField::Unknown => &[],
    }
}

/// The card's fields this node fills, each named: one the wire adds (a
/// newer hub's) is refused before the browser is reached, `not_a_field`,
/// and must be named here before it compiles.
pub fn fillable(field: CardField) -> Result<CardField, FillError> {
    match field {
        CardField::CardNumber | CardField::CardCvv | CardField::Cardholder | CardField::CardExpiry | CardField::CardExpMonth | CardField::CardExpYear => Ok(field),
        CardField::Unknown => Err(FillError::NotAField),
    }
}

/// The login's fields this node fills, each named: one the wire adds is
/// refused before the browser is reached, `not_a_field`.
pub fn login_fillable(field: LoginField) -> Result<LoginField, FillError> {
    match field {
        LoginField::Username | LoginField::Password | LoginField::Totp => Ok(field),
        LoginField::Unknown => Err(FillError::NotAField),
    }
}

/// Whether what is typed for a card's `field` is drawn as dots: all of it
/// but the name on it.
fn masked(field: CardField) -> bool {
    match field {
        CardField::CardNumber | CardField::CardCvv | CardField::CardExpiry | CardField::CardExpMonth | CardField::CardExpYear => true,
        CardField::Cardholder => false,
        // Refused before the browser is reached ([`fillable`]).
        CardField::Unknown => true,
    }
}

fn what_fillable(field: What) -> Result<What, FillError> {
    match field {
        What::Card(card) => fillable(card).map(What::Card),
        What::Login(login) => login_fillable(login).map(What::Login),
    }
}

/// Whether an `<input>` of type `kind` may take a login's `field`: a
/// password only a `password` input; a username a text or email one; a
/// TOTP code a text, number or tel one. Never `search`, `url` or `hidden`.
pub fn login_type_allows(field: LoginField, kind: &str) -> bool {
    match field {
        LoginField::Password => kind == "password",
        // A phone number is a username too.
        LoginField::Username => matches!(kind, "" | "text" | "email" | "tel" | "number"),
        // Some sites mask a one-time code as a password field.
        LoginField::Totp => matches!(kind, "" | "text" | "number" | "tel" | "password"),
        LoginField::Unknown => false,
    }
}

/// The `autocomplete` purposes a login's field answers to.
fn login_purposes(field: LoginField) -> &'static [&'static str] {
    match field {
        LoginField::Username => &["username", "email"],
        LoginField::Password => &["current-password", "new-password"],
        LoginField::Totp => &["one-time-code"],
        LoginField::Unknown => &[],
    }
}

/// Whether a field whose `autocomplete` says `autocomplete` may take a
/// login's `field`: none, `on`, `off`, a word naming no purpose, or a
/// purpose of that field; any card's or other purpose, no.
pub fn login_purpose_allows(field: LoginField, autocomplete: &str) -> bool {
    let words: Vec<&str> = autocomplete.split_ascii_whitespace().collect();
    let Some(purpose) = words.iter().rev().find(|word| **word != "webauthn").copied() else { return true };
    let purpose = purpose.to_ascii_lowercase();
    if matches!(purpose.as_str(), "on" | "off") {
        return true;
    }
    if login_purposes(field).contains(&purpose.as_str()) {
        return true;
    }
    !(purpose.starts_with("cc-") || OTHER_PURPOSES.contains(&purpose.as_str()))
}

/// Autofill purposes (HTML's) that are no card's field.
const OTHER_PURPOSES: &[&str] = &[
    "name", "honorific-prefix", "given-name", "additional-name", "family-name", "honorific-suffix", "nickname", "username", "new-password", "current-password", "one-time-code",
    "organization-title", "organization", "street-address", "address-line1", "address-line2", "address-line3", "address-level4", "address-level3", "address-level2", "address-level1",
    "country", "country-name", "postal-code", "transaction-currency", "transaction-amount", "language", "bday", "bday-day", "bday-month", "bday-year", "sex", "url", "photo", "tel",
    "tel-country-code", "tel-national", "tel-area-code", "tel-local", "tel-local-prefix", "tel-local-suffix", "tel-extension", "email", "impp",
];

/// Whether a field whose `autocomplete` says `autocomplete` may take the
/// card's `field`: none, `on`, `off`, a word naming no purpose, or a
/// purpose of that field. Another card field's, or any other purpose, no.
pub fn purpose_allows(field: CardField, autocomplete: &str) -> bool {
    let words: Vec<&str> = autocomplete.split_ascii_whitespace().collect();
    let Some(purpose) = words.iter().rev().find(|word| **word != "webauthn").copied() else { return true };
    let purpose = purpose.to_ascii_lowercase();
    if matches!(purpose.as_str(), "on" | "off") {
        return true;
    }
    if card_purposes(field).contains(&purpose.as_str()) {
        return true;
    }
    !(purpose.starts_with("cc-") || OTHER_PURPOSES.contains(&purpose.as_str()))
}

async fn put(cdp: &mut Cdp, tab: &Tab, located: &Located, frame: Option<&str>, place: (&[String], &[String]), what: What, value: &Zeroizing<String>) -> Result<(), FillError> {
    let described: Described = serde_json::from_value(on_field(cdp, located, DESCRIBE, json!([])).await?).map_err(|_| FillError::Browser)?;
    let field = match what {
        What::Card(field) => field,
        What::Login(login) => return put_login(cdp, tab, located, frame, place, login, &described, value).await,
    };
    let typed = match described.tag.as_str() {
        "select" if !described.multiple => false,
        "input" if takes_text(&described.kind) => true,
        "input" if matches!(described.kind.as_str(), "email" | "search" | "url") => return Err(FillError::WrongField),
        "textarea" => true,
        _ => return Err(FillError::NotAField),
    };
    // The document as it is now, not as the frame tree said it was: it may
    // have navigated since.
    if !secure_live(&described.url, described.secure_context) {
        return Err(FillError::Insecure);
    }
    if let Some(wanted) = frame
        && !frame_matches(&described.url, wanted)
    {
        return Err(FillError::NoFrame);
    }
    if !purpose_allows(field, &described.autocomplete) {
        return Err(FillError::WrongField);
    }
    if described.disabled || described.read_only {
        return Err(FillError::Locked);
    }
    if !typed {
        let choices: Vec<Choice> = serde_json::from_value(on_field(cdp, located, OPTIONS, json!([{ "value": MOST_CHOICES }])).await?).map_err(|_| FillError::Browser)?;
        let index = pick_choice(field, value, &choices).ok_or(FillError::NoChoice)?;
        let picked = on_field(cdp, located, PICK, json!([{ "value": index }])).await?;
        return if picked.as_bool() == Some(true) { Ok(()) } else { Err(FillError::NotTaken) };
    }
    let text = text_for(field, value, described.max_length);
    if !secure_page(&top_url(cdp, tab).await?) {
        return Err(FillError::Insecure);
    }
    type_in(cdp, tab, located, &described.url, FillError::Insecure, &text, masked(field)).await
}

/// Where the tab's top document is now, asked of the browser again just
/// before a value is typed. (A frame ends with the page it is in: one still
/// there to be typed into is still in the page it was found in.)
async fn top_url(cdp: &mut Cdp, tab: &Tab) -> Result<String, FillError> {
    let tree = cdp.call(Some(&tab.session), "Page.getFrameTree", json!({})).await?;
    tree["frameTree"]["frame"]["url"].as_str().map(str::to_owned).ok_or(FillError::Browser)
}

/// A login's field: its live document one it may be filled in and a secure
/// context, its input of a type and purpose for the field, then typed in as
/// a card's text field is.
#[allow(clippy::too_many_arguments)]
async fn put_login(cdp: &mut Cdp, tab: &Tab, located: &Located, frame: Option<&str>, (origins, allow): (&[String], &[String]), field: LoginField, described: &Described, value: &Zeroizing<String>) -> Result<(), FillError> {
    // The document as it is now: it may have navigated since.
    login_frame(&described.url, origins, allow)?;
    if !described.secure_context {
        return Err(FillError::Insecure);
    }
    if let Some(wanted) = frame
        && !frame_matches(&described.url, wanted)
    {
        return Err(FillError::NoFrame);
    }
    if described.tag != "input" {
        return Err(if matches!(described.tag.as_str(), "textarea" | "select") { FillError::FieldMismatch } else { FillError::NotAField });
    }
    if !login_type_allows(field, &described.kind) || !login_purpose_allows(field, &described.autocomplete) {
        return Err(FillError::FieldMismatch);
    }
    if described.disabled || described.read_only {
        return Err(FillError::Locked);
    }
    // Sized once, so no prefix of the value is left behind by a reallocation.
    let mut text = Zeroizing::new(String::with_capacity(value.len()));
    // A password is typed as kept, spaces and all (one with a leading or
    // trailing space is still the password); a username or a code trimmed.
    if field == LoginField::Password {
        text.push_str(value);
    } else {
        text.push_str(value.trim());
    }
    login_place(&top_url(cdp, tab).await?, origins, allow)?;
    let moved = if origins.is_empty() && allow.is_empty() { FillError::Insecure } else { FillError::OriginMismatch };
    // A password's input draws dots of its own; a username or a code is shown.
    type_in(cdp, tab, located, &described.url, moved, &text, false).await
}

/// Type `text` into a text field as a person types, once its own frame
/// says it holds focus; else set it natively. A field that does not hold
/// it after is cleared and refused. `url`: where the field's document was
/// when it was checked; anywhere else, `moved` is answered and nothing of
/// the value is in it. `masked`: drawn as dots from before it is in.
async fn type_in(cdp: &mut Cdp, tab: &Tab, located: &Located, url: &str, moved: FillError, text: &Zeroizing<String>, masked: bool) -> Result<(), FillError> {
    // Focus emulated, so a window in the background takes it; then focused
    // as a click focuses, cleared and selected. It is typed only once the
    // field's own frame says the field holds focus, which the typing looks
    // at again as it types ([`TYPE`]); else the value is set natively.
    for session in [&tab.session, &located.session] {
        let _ = cdp.call(Some(session), "Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await;
    }
    let place = [Value::from(url), Value::from(masked)];
    let focused = cdp.call(Some(&located.session), "DOM.focus", json!({ "objectId": located.object })).await.is_ok();
    let confirmed = on_field(cdp, located, CLEAR, json!([])).await?.as_bool() == Some(true);
    let said = if focused && confirmed {
        let typed = on_field_with(cdp, located, TYPE, text, &place).await?;
        match typed.as_str() {
            Some("moved") => return Err(moved),
            Some("typed") => on_field_with(cdp, located, VERIFY, text, &[]).await?,
            _ => typed,
        }
    } else {
        Value::from("unfocused")
    };
    if said.as_str() == Some("same") {
        on_field(cdp, located, CHANGE, json!([{ "value": masked }])).await?;
        return Ok(());
    }
    // Never focused, took nothing, or something else: cleared, then set as
    // a controlled field needs. Never typed a second time.
    on_field(cdp, located, CLEAR, json!([])).await?;
    if on_field_with(cdp, located, SET, text, &place).await?.as_bool() != Some(true) {
        return Err(moved);
    }
    if on_field_with(cdp, located, VERIFY, text, &[]).await?.as_str() == Some("same") {
        return Ok(());
    }
    let _ = on_field(cdp, located, CLEAR, json!([])).await;
    Err(FillError::NotTaken)
}

/// What is typed for `field` into a text field of at most `max_length`
/// characters (`-1`, or `0`, for no limit): a year's last two digits where
/// two are taken, an expiry's four digits where four are.
fn text_for(field: CardField, value: &str, max_length: i64) -> Zeroizing<String> {
    // Sized once, so no prefix of the value is left behind by a reallocation.
    let digits = || {
        let mut digits = Zeroizing::new(String::with_capacity(value.len()));
        digits.extend(value.chars().filter(char::is_ascii_digit));
        digits
    };
    // Every field named: a field added to the wire is handled here before
    // it compiles, never typed as plain text by default.
    match field {
        CardField::CardExpYear if (1..=3).contains(&max_length) => {
            let all = digits();
            Zeroizing::new(all[all.len().saturating_sub(2)..].to_owned())
        }
        CardField::CardExpiry if max_length == 4 => digits(),
        CardField::CardNumber | CardField::CardCvv | CardField::Cardholder | CardField::CardExpiry | CardField::CardExpMonth | CardField::CardExpYear => Zeroizing::new(value.to_owned()),
        // Refused before the browser is reached ([`fillable`]): nothing.
        CardField::Unknown => Zeroizing::new(String::new()),
    }
}

// --------------------------------------------------------------- choices

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

enum Wanted {
    Month(u32),
    Year(u32),
    /// Lowercased, spaces and separators taken out, in a wiped buffer.
    Text(Zeroizing<String>),
}

/// `text` lowercased, spaces and `/`, `.`, `-` taken out.
fn squashed(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace() && !matches!(c, '/' | '.' | '-'))
}

impl Wanted {
    fn of(field: CardField, value: &str) -> Option<Wanted> {
        let number = || value.trim().parse::<u32>().ok();
        match field {
            CardField::CardExpMonth => number().filter(|month| (1..=12).contains(month)).map(Wanted::Month),
            CardField::CardExpYear => number().map(|year| if year < 100 { 2000 + year } else { year }).map(Wanted::Year),
            CardField::CardNumber | CardField::CardCvv | CardField::Cardholder | CardField::CardExpiry => {
                // Sized once, so no prefix of the value is left behind by a
                // reallocation.
                let mut text = Zeroizing::new(String::with_capacity(value.len()));
                text.extend(squashed(value));
                Some(text).filter(|text| !text.is_empty()).map(Wanted::Text)
            }
            // Refused before the browser is reached ([`fillable`]).
            CardField::Unknown => None,
        }
    }

    /// Whether a choice's text says it; `zero_based`: a month list numbered
    /// from 0. The value is never copied for a choice.
    fn matches(&self, text: &str, zero_based: bool) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        if let Wanted::Text(wanted) = self {
            return squashed(text).eq(wanted.chars());
        }
        let text = text.trim().to_lowercase();
        let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
        let first_number = words.first().filter(|word| word.chars().all(|c| c.is_ascii_digit())).and_then(|word| word.parse::<u32>().ok().map(|n| (n, word.len())));
        match self {
            Wanted::Month(month) => {
                let numbered = if zero_based { month - 1 } else { *month };
                if let Some((number, _)) = first_number {
                    return number == numbered;
                }
                let name = MONTHS[(*month - 1) as usize];
                let short = &name[..3];
                words.iter().any(|word| *word == name || *word == short || (*month == 9 && *word == "sept"))
            }
            Wanted::Year(year) => match first_number {
                Some((number, 4)) => number == *year,
                Some((number, 2)) => (2000..2100).contains(year) && number == year % 100,
                _ => false,
            },
            Wanted::Text(_) => false,
        }
    }
}

/// The index of the choice of a list that says the card's `field` as
/// `value` says it: by the choices' values first, then by their labels;
/// never a disabled one. A month list numbered 0 to 11 is read so.
pub fn pick_choice(field: CardField, value: &str, choices: &[Choice]) -> Option<usize> {
    let wanted = Wanted::of(field, value)?;
    let numbers: Vec<u32> = choices.iter().filter_map(|choice| choice.value.trim().parse::<u32>().ok()).collect();
    let zero_based = matches!(wanted, Wanted::Month(_)) && numbers.contains(&0) && !numbers.contains(&12) && numbers.iter().all(|n| *n <= 11);
    for by_label in [false, true] {
        let found = choices.iter().position(|choice| {
            let text = if by_label { &choice.label } else { &choice.value };
            !choice.disabled && wanted.matches(text, zero_based && !by_label)
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

#[cfg(test)]
mod tests;
