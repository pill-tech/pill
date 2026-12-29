//! A vaulted login used anywhere its owner allows it: on any secure page, on
//! a machine's desktop through computer use, and as one job's variable. The
//! same grants, asks, unlocks and walls hold as on its own sites; one its
//! owner keeps to named sites goes nowhere else.
//!
//! Run with `cargo test -p pill-hub --test vault vault_password::anywhere::`.

use pill_proto::cua::{ComputerUseStatus, CUA_FEATURE};
use pill_proto::remote_cua::REMOTE_CUA_FEATURE;
use pill_proto::vault::{CuaDeliveryMode, LoginField, VaultLoginCuaTarget, VAULT_LOGIN_ANYWHERE_FEATURE};
use pill_proto::wire::VaultLoginFill;

use super::*;

const LOGIN_PASSWORD: &str = "hunter2-correct";
/// A machine beside [`MACHINE`].
const FILLER: &str = "nod_01JD0000000000000000000064";
/// [`LOGIN_PASSWORD`] as base64 writes it.
const LOGIN_PASSWORD_64: &str = "aHVudGVyMi1jb3JyZWN0";

/// A hub that offers it, as any hub does.
async fn start_hub(name: &str) -> Hubbed {
    start_hub_saying(name, None).await
}

/// A thread in its turn on a machine of its own, [`FILLER`], which it drives
/// [`MACHINE`]'s desktop from; and its project.
async fn at_work(h: &Hubbed) -> (StandIn, String, String) {
    let mut own = machine_saying(h, FILLER, &["durable_steer", VAULT_CARD_FILL_FEATURE]).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Trips", json!({ "harness": "a-harness" }));
    let thread = worker(&mut member, &mut own, &project).await;
    (own, project, thread.as_str().to_owned())
}

/// The owner's machine, up to date, its desktop open to threads elsewhere.
async fn desktop(h: &Hubbed) -> StandIn {
    let features = ["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_LOGIN_ANYWHERE_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE, JOB_ENV_FEATURE, CUA_FEATURE, REMOTE_CUA_FEATURE];
    let mut node = machine_saying(h, MACHINE, &features).await;
    node.send(&NodeFrame::Cua(ComputerUseStatus { available: true, ..Default::default() })).await;
    let mut member = h.client();
    wait("its computer use, told", SOON, || (member.get("row", json!({ "kind": "node", "id": MACHINE }))["row"]["computer_use"]["available"] == true).then_some(()));
    node
}

fn fill(login: &str, field: &str, extra: Value) -> Value {
    over(json!({ "login": login, "field": field, "node": MACHINE }), extra)
}

/// One fill of `thread`'s: what its machine is sent, answered with `error`
/// (none: filled), and what the thread is told; or why it was sent nothing.
async fn sent(h: &Hubbed, node: &mut StandIn, thread: &str, args: Value, error: Option<&str>) -> Result<(VaultLoginFill, Result<Value, String>), String> {
    let mut agent = h.thread(thread);
    let mut asked = tokio::task::spawn_blocking(move || agent.cmd("secret.login_fill", args));
    let order = node.until("the fill", |frame| if let HubFrame::VaultLoginFill(order) = frame { Some(order.clone()) } else { None });
    let order = tokio::select! {
        order = order => order,
        refused = &mut asked => return Err(said(refused.unwrap())),
    };
    node.send(&NodeFrame::VaultLoginFilled(VaultLoginFilled { id: order.id.clone(), ok: error.is_none(), error: error.map(str::to_owned) })).await;
    let told = match asked.await.unwrap() {
        Ok(told) => {
            assert!(!told.to_string().contains(LOGIN_PASSWORD), "never told what was typed: {told}");
            Ok(told)
        }
        refused => Err(said(refused)),
    };
    Ok((order, told))
}

/// An ask of `thread`'s to use `login`, approved by the owner in the app.
async fn approved(h: &Hubbed, thread: &str, login: &str, why: &str) -> String {
    let part = json!({ "id": "go", "kind": "approve", "action": format!("Use `{login}` to {why}."), "does": "Signs in once.", "where": "the shop", "undo": "Sign out." });
    let ask = raise(&mut h.thread(thread), part).unwrap();
    h.send("ask.answer", json!({ "ask": ask, "part": "go", "value": { "kind": "yes" }, "through": "the app" })).await.expect("approved");
    ask
}

async fn keep_login(h: &Hubbed, name: &str, urls: Value) {
    h.send("secret.save", json!({ "name": name, "kind": "password", "value": json!({ "username": "me", "password": LOGIN_PASSWORD, "urls": urls }).to_string() })).await.expect("kept");
}

async fn grant(h: &Hubbed, project: &str, name: &str, extra: Value) {
    h.send("secret.set_policy", over(json!({ "secret": name, "projects": { project: { "mode": "blanket" } } }), extra)).await.expect("granted");
}

/// A machine that can is told no site but those the owner names; one from
/// before is held to the login's own, as ever, and types into no app.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_goes_to_any_page_on_a_machine_that_can() {
    let h = start_hub("va-pages").await;
    let (project, thread) = h.project_and_thread();
    keep_login(&h, "GH_LOGIN", json!(["https://github.com", "http://plain.example.com"])).await;
    keep_login(&h, "BARE_LOGIN", json!([])).await;
    for name in ["GH_LOGIN", "BARE_LOGIN"] {
        grant(&h, &project, name, json!({})).await;
    }
    let tab = json!({ "target": "T1" });
    let mut older = machine(&h).await;
    let (order, told) = sent(&h, &mut older, &thread, fill("GH_LOGIN", "password", tab.clone()), None).await.unwrap();
    assert_eq!((order.origins.clone(), order.cua.clone(), told.is_ok()), (vec!["https://github.com".to_owned()], None, true));
    let refused = sent(&h, &mut older, &thread, fill("BARE_LOGIN", "password", tab.clone()), None).await.unwrap_err();
    assert!(refused.contains("names no https site") && refused.contains("update it"), "{refused}");
    let refused = sent(&h, &mut older, &thread, fill("GH_LOGIN", "password", json!({ "focused": true })), None).await.unwrap_err();
    assert!(refused.contains("cannot type a login into an app yet: update it"), "{refused}");
    older.close().await;

    let mut node = desktop(&h).await;
    for name in ["GH_LOGIN", "BARE_LOGIN"] {
        let (order, told) = sent(&h, &mut node, &thread, fill(name, "password", over(tab.clone(), json!({ "via": "browser" }))), None).await.unwrap();
        assert_eq!((order.value.as_str(), order.target.as_deref()), (LOGIN_PASSWORD, Some("T1")));
        assert!(order.origins.is_empty() && order.allow_domains.is_empty() && order.cua.is_none() && told.is_ok());
    }
    // Kept to a site it has no url under: that one alone, the machine told.
    grant(&h, &project, "BARE_LOGIN", json!({ "allow_domains": ["shop.example.com"] })).await;
    let (order, told) = sent(&h, &mut node, &thread, fill("BARE_LOGIN", "password", tab), Some("origin_mismatch: elsewhere")).await.unwrap();
    assert_eq!((order.origins.len(), order.allow_domains.clone()), (0, vec!["shop.example.com".to_owned()]));
    assert!(told.unwrap_err().contains("origin_mismatch"));
    node.close().await;
    h.hub.stop().await;
}

/// A hub told to leave it out: a login is filled on its
/// own sites alone, by a machine that could do more too; typed into no app
/// and given to no job; and no thread is told of either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_it_keeps_a_login_to_its_own_sites() {
    let h = start_hub_saying("va-left-out", Some("-vault_login_anywhere")).await;
    let (own, project, thread) = at_work(&h).await;
    h.stocked(&project).await;
    keep_login(&h, "BARE_LOGIN", json!([])).await;
    grant(&h, &project, "BARE_LOGIN", json!({})).await;
    let mut node = desktop(&h).await;
    let tab = json!({ "target": "T1" });
    let (order, told) = sent(&h, &mut node, &thread, fill("GH_LOGIN", "password", tab.clone()), None).await.unwrap();
    assert_eq!((order.origins.clone(), order.cua.clone(), told.is_ok()), (vec!["https://github.com".to_owned()], None, true));
    let refused = sent(&h, &mut node, &thread, fill("BARE_LOGIN", "password", tab), None).await.unwrap_err();
    assert!(refused.contains("names no https site it may be filled on") && !refused.contains("update"), "{refused}");
    let refused = sent(&h, &mut node, &thread, fill("GH_LOGIN", "password", json!({})), None).await.unwrap_err();
    assert!(refused.contains("name the tab it fills"), "{refused}");
    for beyond in [json!({ "via": "cua" }), json!({ "focused": true }), json!({ "pid": 7, "window_id": 9 }), json!({ "pid": 7, "window_id": 9, "control": "Password" }), json!({ "target": "T1", "pid": 7 })] {
        let refused = sent(&h, &mut node, &thread, fill("GH_LOGIN", "password", beyond.clone()), None).await.unwrap_err();
        assert!(refused.contains("into a browser page alone"), "{beyond}: {refused}");
    }

    // A job is given none, as it is given no other vaulted secret.
    let mut member = h.client();
    let job = member.created("job.start", json!({ "thread": thread, "command": "sign-in", "secrets": { "PW": "GH_LOGIN" } }));
    let end = wait("the job's end", SOON, || Some(member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))["result"].clone()).filter(|o| o["state"] == "failed"));
    let why = end["reason"].as_str().unwrap();
    assert!(why.contains("never handed on as a value") && !why.contains("job_start"), "{why}");
    h.enable().await;
    let refused = raise(&mut h.thread(&thread), unlock_part("GH_LOGIN", "secret_env")).unwrap_err();
    assert!(refused.contains("no `secret_env` use"), "{refused}");
    let next = read(&mut h.thread(&thread), json!({}))["next"].as_str().unwrap().to_owned();
    assert!(next.contains("vault_unlock") && !next.contains("secret_ask") && !next.contains("a login's password"), "{next}");
    own.close().await;
    node.close().await;
    h.hub.stop().await;
}

/// Through computer use: what it names goes to the machine as it is, a
/// malformed or doubled one to none; and each wall on the way holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_is_typed_by_computer_use_where_its_thread_may_drive() {
    let h = start_hub("va-cua").await;
    let (own, project, thread) = at_work(&h).await;
    keep_login(&h, "MAC_LOGIN", json!([])).await;
    let mut node = desktop(&h).await;
    let cua = |extra: Value| fill("MAC_LOGIN", "password", extra);

    let focused = json!({ "focused": true });

    // Neither a grant nor an ask: refused on that alone.
    assert!(sent(&h, &mut node, &thread, cua(focused.clone()), None).await.unwrap_err().contains("approved ask"));
    grant(&h, &project, "MAC_LOGIN", json!({})).await;
    for (args, why) in [
        (json!({}), "say where it goes"),
        (json!({ "via": "browser" }), "name the tab it fills"),
        (json!({ "selector": "#pw" }), "name the tab it fills"),
        (json!({ "via": "keyboard", "target": "T1" }), "`via` is"),
        (json!({ "target": "T1", "pid": 7 }), "never both"),
        (json!({ "via": "cua", "target": "T1" }), "never both"),
        (json!({ "via": "browser", "control": "Password" }), "never both"),
        (json!({ "frame": "example.com", "delivery_mode": "background" }), "never both"),
        (json!({ "pid": 7, "control": "Password" }), "name the window"),
        (json!({ "window_id": 9 }), "name the `pid`"),
        (json!({ "target": "T1", "focused": true }), "never both"),
        (json!({ "pid": 7, "window_id": 9, "control": "Password", "focused": true }), "never both"),
        (json!({ "pid": 7, "window_id": 9, "control": "  " }), "name the field"),
        (json!({ "focused": true, "delivery_mode": "background" }), "real keys"),
        // A password says where it goes, or that the focus does.
        (json!({ "via": "cua" }), "focused: true"),
        (json!({ "pid": 7 }), "focused: true"),
        (json!({ "delivery_mode": "foreground" }), "focused: true"),
    ] {
        let refused = sent(&h, &mut node, &thread, cua(args.clone()), None).await.unwrap_err();
        assert!(refused.contains(why), "{args}: {refused}");
    }

    let whole = json!({ "pid": 7, "window_id": 9, "control": " Password ", "delivery_mode": "foreground" });
    let (order, told) = sent(&h, &mut node, &thread, cua(whole), None).await.unwrap();
    let target = VaultLoginCuaTarget { pid: Some(7), window_id: Some(9), control: Some("Password".into()), focused: false, delivery_mode: Some(CuaDeliveryMode::Foreground) };
    assert_eq!((order.cua.clone(), order.value.as_str(), order.field), (Some(target), LOGIN_PASSWORD, LoginField::Password));
    assert!(order.target.is_none() && order.origins.is_empty() && order.allow_domains.is_empty() && order.thread.as_ref().map(ThreadId::as_str) == Some(thread.as_str()) && told.is_ok());
    let (order, _) = sent(&h, &mut node, &thread, cua(focused.clone()), None).await.unwrap();
    assert_eq!(order.cua, Some(VaultLoginCuaTarget { focused: true, ..Default::default() }), "what has the focus, in front");
    let (order, _) = sent(&h, &mut node, &thread, fill("MAC_LOGIN", "username", json!({ "via": "cua" })), None).await.unwrap();
    assert_eq!(order.cua, Some(VaultLoginCuaTarget::default()), "a username goes there as it is");

    // Kept to named sites, it is typed into no app: said before its ask is
    // looked at, so none of it is used; hidden, as one not kept is.
    let ask = approved(&h, &thread, "MAC_LOGIN", "unlock the Mac").await;
    let kept = |hidden: bool| json!({ "secret": "MAC_LOGIN", "allow_domains": ["example.com"], "allow_projects_list": !hidden });
    h.send("secret.set_policy", kept(false)).await.expect("kept to a site");
    let refused = sent(&h, &mut node, &thread, cua(json!({ "focused": true, "ask": ask })), None).await.unwrap_err();
    assert!(refused.contains("allow_domains") && refused.contains("no app"), "{refused}");
    h.send("secret.set_policy", kept(true)).await.expect("hidden");
    let hidden = sent(&h, &mut node, &thread, cua(json!({ "focused": true, "ask": ask })), None).await.unwrap_err();
    let missing = sent(&h, &mut node, &thread, fill("NO_LOGIN", "password", json!({ "focused": true, "ask": ask })), None).await.unwrap_err();
    assert_eq!(hidden.replace("MAC_LOGIN", "X"), missing.replace("NO_LOGIN", "X"));
    h.send("secret.set_policy", json!({ "secret": "MAC_LOGIN" })).await.expect("cleared");
    // What was typed into nothing is given back; what may have been counts.
    for _ in 0..12 {
        let (_, told) = sent(&h, &mut node, &thread, cua(json!({ "focused": true, "ask": ask })), Some("cua_busy: later")).await.unwrap();
        assert!(told.unwrap_err().contains("cua_busy"));
    }
    for _ in 0..10 {
        sent(&h, &mut node, &thread, cua(json!({ "focused": true, "ask": ask })), Some("cua_refused: maybe")).await.unwrap().1.unwrap_err();
    }
    assert!(sent(&h, &mut node, &thread, cua(json!({ "focused": true, "ask": ask })), None).await.unwrap_err().contains("used already"));

    // Where the thread's own computer use would not be let act, nor is this.
    grant(&h, &project, "MAC_LOGIN", json!({})).await;
    h.send("node.cua_configure", json!({ "node": MACHINE, "remote_enabled": false })).await.expect("set");
    let refused = sent(&h, &mut node, &thread, cua(focused.clone()), None).await.unwrap_err();
    assert!(refused.contains("computer use"), "{refused}");
    sent(&h, &mut node, &thread, cua(json!({ "target": "T1" })), None).await.expect("a page is no desktop").1.expect("filled");
    // Nor outside its turn, whatever its grant.
    h.send("node.cua_configure", json!({ "node": MACHINE, "remote_enabled": true })).await.expect("set");
    let idle = h.client().created("thread.create", json!({ "project": project, "title": "Has no turn" }));
    let refused = sent(&h, &mut node, &idle, cua(focused.clone()), None).await.unwrap_err();
    assert!(refused.contains("turn has ended"), "{refused}");
    sent(&h, &mut node, &thread, cua(focused), None).await.expect("in its turn").1.expect("filled");
    own.close().await;
    node.close().await;
    h.hub.stop().await;
}

/// A turn's first fill may be read well before its node's start of it is: it
/// is typed while the record runs that very turn, and not once the member
/// stopped its computer use, nor once the turn is over there, though no piece
/// will ever say so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_is_typed_ahead_of_its_turns_start_only_while_that_turn_runs() {
    let h = start_hub("va-ahead").await;
    let mut own = machine_saying(&h, FILLER, &["durable_steer", VAULT_CARD_FILL_FEATURE]).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Trips", json!({ "harness": "a-harness" }));
    keep_login(&h, "MAC_LOGIN", json!([])).await;
    grant(&h, &project, "MAC_LOGIN", json!({})).await;
    let mut node = desktop(&h).await;
    let cua = || fill("MAC_LOGIN", "password", json!({ "focused": true }));

    for stopped in [true, false] {
        let what = if stopped { "stopped by the member" } else { "over before it began" };
        let thread = member.created("thread.create", json!({ "title": what, "project": project, "harness": "a-harness" }));
        let t = thread_id(&thread);
        // No turn of it was sent: nothing to type in.
        let refused = sent(&h, &mut node, &thread, cua(), None).await.unwrap_err();
        assert!(refused.contains("turn has ended"), "{what}: {refused}");

        member.done("thread.send", json!({ "thread": thread, "text": "Sign in" }));
        let turn: StartTurn = own.until("a turn", |frame| match frame { HubFrame::StartTurn(turn) if turn.thread == t => Some(turn.clone()), _ => None }).await;
        if stopped {
            own.applied(&turn.id).await;
        }
        let (order, told) = sent(&h, &mut node, &thread, cua(), None).await.unwrap_or_else(|why| panic!("{what}: its turn runs, its start not taken: {why}"));
        assert_eq!((order.value.as_str(), order.thread.as_ref()), (LOGIN_PASSWORD, Some(&t)), "{what}");
        told.expect("filled");

        if stopped {
            member.done("thread.cua_stop", json!({ "thread": thread }));
            let refused = sent(&h, &mut node, &thread, cua(), None).await.unwrap_err();
            assert!(refused.contains("stopped this thread's computer use"), "{refused}");
            // And for the rest of the turn, once its start is taken too.
            own.send(&NodeFrame::Entry(mark_piece(&t, 1, started()))).await;
            own.until("the start, acknowledged", |frame| acked(frame, &t, 1)).await;
            let refused = sent(&h, &mut node, &thread, cua(), None).await.unwrap_err();
            assert!(refused.contains("stopped this thread's computer use"), "{refused}");
        } else {
            member.done("thread.interrupt", json!({ "thread": thread }));
            let stop = own.until("the stop", |frame| match frame { HubFrame::Interrupt(order) if order.thread == t => Some(order.id.clone()), _ => None }).await;
            own.send(&NodeFrame::Applied(pill_proto::wire::Applied { id: turn.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false })).await;
            own.applied(&stop).await;
            wait("its turn over in the record", SOON, || member.thread(&thread).0["turn"].is_null().then_some(()));
            let refused = sent(&h, &mut node, &thread, cua(), None).await.unwrap_err();
            assert!(refused.contains("turn has ended"), "{refused}");
        }
    }
    own.close().await;
    node.close().await;
    h.hub.stop().await;
}

/// With a Vault password on, one unlock is one sign-in: every field typed
/// into one window, and no other's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_is_one_windows_sign_in() {
    let h = start_hub("va-unlock").await;
    let (own, project, thread) = at_work(&h).await;
    h.stocked(&project).await;
    h.enable().await;
    let mut node = desktop(&h).await;
    let into = |field: &str, extra: Value| fill("GH_LOGIN", field, extra);
    let window = json!({ "pid": 7, "window_id": 9 });
    assert!(sent(&h, &mut node, &thread, into("password", window.clone()), None).await.unwrap_err().contains(LOCKED), "no grant opens it");
    let ask = raise(&mut h.thread(&thread), unlock_part("GH_LOGIN", "login_fill")).unwrap();
    h.unlock(&ask, "u").await;
    // One typed into nothing takes no window.
    sent(&h, &mut node, &thread, into("username", json!({ "pid": 8 })), Some("cua_bad_target: gone")).await.unwrap().1.unwrap_err();
    let at = |control: &str| over(window.clone(), json!({ "control": control }));
    assert_eq!(sent(&h, &mut node, &thread, into("username", at("User")), None).await.unwrap().0.value, "me");
    assert_eq!(sent(&h, &mut node, &thread, into("password", at("Password")), None).await.unwrap().0.value, LOGIN_PASSWORD, "another field of the same window");
    for elsewhere in [json!({ "pid": 7, "window_id": 10 }), json!({ "pid": 7, "focused": true }), json!({ "focused": true }), json!({ "target": "T1" })] {
        assert!(sent(&h, &mut node, &thread, into("password", elsewhere.clone()), None).await.unwrap_err().contains("the one tab"), "{elsewhere}");
    }
    own.close().await;
    node.close().await;
    h.hub.stop().await;
}

/// Computer use acts on a machine outside a VM: a thread in one types
/// nothing there, whatever its grant.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_types_on_no_desktop() {
    let h = start_hub("va-vm").await;
    let mut mac = vm_machine(&h).await;
    let (project, _) = h.project_and_thread();
    keep_login(&h, "MAC_LOGIN", json!([])).await;
    grant(&h, &project, "MAC_LOGIN", json!({})).await;
    let thread = h.client().created("thread.create", json!({ "project": project, "title": "In the VM", "target": in_the_vm() }));
    let refused = sent(&h, &mut mac, &thread, fill("MAC_LOGIN", "password", json!({ "focused": true })), None).await.unwrap_err();
    assert!(refused_in_a_vm(&refused), "{refused}");
    mac.close().await;
    h.hub.stop().await;
}

/// What a job of a thread on the machine was given, or why it never ran.
struct Runs {
    h: Hubbed,
    node: StandIn,
    member: Client,
    project: String,
    thread: ThreadId,
}

impl Runs {
    async fn new(name: &str) -> Runs {
        Runs::of(start_hub(name).await).await
    }

    async fn of(h: Hubbed) -> Runs {
        let mut node = machine(&h).await;
        let mut member = h.client();
        member.harness("a-harness");
        let (project, _) = member.project_with("Deploys", json!({ "harness": "a-harness" }));
        h.stocked(&project).await;
        let thread = worker(&mut member, &mut node, &project).await;
        Runs { h, node, member, project, thread }
    }

    fn start(&mut self, extra: Value) -> String {
        self.member.created("job.start", over(json!({ "thread": self.thread, "command": "sign-in", "secrets": { "PW": "GH_LOGIN" } }), extra))
    }

    fn output(&mut self, job: &str) -> Value {
        self.member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))["result"].clone()
    }

    async fn given(&mut self, extra: Value) -> (pill_proto::JobId, std::collections::BTreeMap<String, String>) {
        let job = self.start(extra);
        self.node.until("the job", |frame| if let HubFrame::RunJob(run) = frame { (run.job.as_str() == job).then(|| (run.job.clone(), run.env.clone())) } else { None }).await
    }

    fn refused(&mut self, extra: Value) -> String {
        let job = self.start(extra);
        let end = wait("the job's end", SOON, || Some(self.output(&job)).filter(|o| o["state"] == "failed"));
        end["reason"].as_str().unwrap_or_default().to_owned()
    }

    /// The job prints `text` and ends: what is shown of it.
    async fn printed(&mut self, job: &pill_proto::JobId, text: String) -> String {
        self.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
        self.prints(job, &[&text], JobOutKind::Ended { exit_code: Some(0), stopped: false }).await
    }

    /// Running already, it prints each of `pieces` and ends as `end` says.
    async fn prints(&mut self, job: &pill_proto::JobId, pieces: &[&str], end: JobOutKind) -> String {
        for text in pieces {
            self.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Printed { stream: JobStream::Stdout, text: (*text).to_owned() } })).await;
        }
        self.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: end })).await;
        let end = wait("the job's end", SOON, || Some(self.output(job.as_str())).filter(|o| !matches!(o["state"].as_str(), Some("queued" | "running"))));
        end.to_string()
    }

    async fn done(self) {
        self.node.close().await;
        self.h.hub.stop().await;
    }
}

/// A job is given a login's password as it is, never what it is sealed in,
/// on what a fill of it is; and none of it, however written, is shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_is_given_a_logins_password_alone_and_never_prints_it() {
    let mut r = Runs::new("va-job").await;
    let (job, env) = r.given(json!({ "secrets": { "PW": "GH_LOGIN", "SAME": "GH_LOGIN", "KEY": "DEPLOY_KEY" } })).await;
    assert_eq!(env, [("PW", LOGIN_PASSWORD), ("SAME", LOGIN_PASSWORD), ("KEY", API_KEY)].map(|(k, v)| (k.to_owned(), v.to_owned())).into());
    let shown = r.printed(&job, format!("using {LOGIN_PASSWORD} as {LOGIN_PASSWORD_64} and {API_KEY}\n")).await;
    assert!(shown.contains("using ") && ![LOGIN_PASSWORD, LOGIN_PASSWORD_64, API_KEY].iter().any(|secret| shown.contains(secret)), "{shown}");
    // No other typed secret is ever a variable.
    for name in ["TRAVEL_CARD", "OPS_TOTP"] {
        assert!(r.refused(json!({ "secrets": { "X": name } })).contains("never handed on as a value"), "{name}");
    }

    // Kept to named sites, or from the project's sight: given to no command.
    let project = r.project.clone();
    grant(&r.h, &project, "GH_LOGIN", json!({ "allow_domains": ["github.com"] })).await;
    let refused = r.refused(json!({}));
    assert!(refused.contains("allow_domains") && refused.contains("no command"), "{refused}");
    r.h.send("secret.set_policy", json!({ "secret": "GH_LOGIN", "allow_projects_list": false })).await.expect("hidden");
    let (hidden, missing) = (r.refused(json!({})), r.refused(json!({ "secrets": { "PW": "NO_LOGIN" } })));
    assert_eq!(hidden.replace("GH_LOGIN", "X"), missing.replace("NO_LOGIN", "X"));
    // With no grant, it waits on the owner.
    r.h.send("secret.set_policy", json!({ "secret": "GH_LOGIN" })).await.expect("cleared");
    let refused = r.refused(json!({}));
    assert!(refused.contains("approved ask") && refused.contains("secret_ask"), "{refused}");
    r.done().await;
}

/// The owner's yes to an ask is one use for each job it is given to: held
/// while the job is on its way, given back where it never went.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_ask_gives_a_job_its_password_and_is_given_back_unused() {
    let mut r = Runs::new("va-job-ask").await;
    r.h.send("secret.set_policy", json!({ "secret": "GH_LOGIN" })).await.expect("no grant");
    let thread = r.thread.as_str().to_owned();
    let ask = approved(&r.h, &thread, "GH_LOGIN", "deploy").await;
    let other = approved(&r.h, &thread, "ANOTHER_LOGIN", "deploy").await;
    assert!(r.refused(json!({ "secret_ask": other })).contains("approved ask"));
    let on = json!({ "secret_ask": ask });
    // Its machine away, it was used for nothing: its five minutes are not
    // begun.
    let away = std::mem::replace(&mut r.node, machine_saying(&r.h, FILLER, &["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE]).await);
    away.close().await;
    let id = NodeId::parse(MACHINE).unwrap();
    wait("the machine, away", SOON, || (!r.h.hub.nodes.says(&id, JOB_ENV_FEATURE)).then_some(()));
    let end = r.refused(on.clone());
    assert!(!end.contains("approved ask") && !end.contains(LOGIN_PASSWORD), "{end}");
    r.h.clock.advance(6 * MINUTE);
    std::mem::replace(&mut r.node, machine(&r.h).await).close().await;
    let (job, env) = r.given(on.clone()).await;
    assert_eq!(env.get("PW").map(String::as_str), Some(LOGIN_PASSWORD));
    let shown = r.printed(&job, format!("using {LOGIN_PASSWORD}\n")).await;
    assert!(shown.contains("using ") && !shown.contains(LOGIN_PASSWORD), "{shown}");
    // No thread is told which ask it was on.
    let told = r.h.thread(&thread).ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "jobs" } }));
    assert!(told.to_string().contains(job.as_str()) && !told.to_string().contains(&ask), "{told}");
    // Used, it lasts its five minutes.
    r.given(on.clone()).await;
    r.h.clock.advance(6 * MINUTE);
    assert!(r.refused(on).contains("used already"));
    r.done().await;
}

/// Running when the hub restarts, a job is hidden from as before where its
/// password can be read again with nothing asked anew: on a grant. On an
/// ask, used for that one job, it is shown nothing more, and none of the
/// ask is used for looking.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_outliving_a_restart_never_shows_its_password() {
    for granted in [true, false] {
        let mut r = Runs::new(if granted { "va-restart-grant" } else { "va-restart-ask" }).await;
        // Kept before it was asked for, not as it was.
        r.h.clock.advance(1000);
        let mut on = json!({});
        if !granted {
            r.h.send("secret.set_policy", json!({ "secret": "GH_LOGIN" })).await.expect("no grant");
            on = json!({ "secret_ask": approved(&r.h, r.thread.as_str(), "GH_LOGIN", "deploy").await });
        }
        let (job, _) = r.given(on).await;
        r.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
        wait("the job, running", SOON, || Some(r.output(job.as_str())).filter(|o| o["state"] == "running"));
        let Runs { h, node, member, project, thread } = r;
        node.close().await;
        drop(member);
        let h = h.again().await;
        let node = machine_running(&h, MACHINE, &["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE, JOB_ENV_FEATURE], std::slice::from_ref(&job)).await;
        let member = h.client();
        let mut r = Runs { h, node, member, project, thread };
        for out in [JobOutKind::Printed { stream: JobStream::Stdout, text: format!("later {LOGIN_PASSWORD}\n") }, JobOutKind::Ended { exit_code: Some(0), stopped: false }] {
            r.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out })).await;
        }
        let end = wait("the job's end", SOON, || Some(r.output(job.as_str())).filter(|o| o["state"] != "running")).to_string();
        assert!(!end.contains(LOGIN_PASSWORD) && end.contains("later") == granted, "granted {granted}: {end}");
        r.done().await;
    }
}

/// A password however short is never shown, as it is or as anything writes it:
/// one that can be hidden is, split between two pieces too; with a shorter one
/// nothing the job prints is, nor why it failed. So too once the hub starts
/// again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_short_password_is_never_shown() {
    // As it is, in base64, in a URL, in JSON, and after a name in base64 (as
    // `Basic` writes a sign-in).
    let four = ["q\"/z", "cSIveg==", "cSIveg", "q%22%2Fz", "q\\\"/z", "dTpxIi96", "dXNlcjpxIi96", "bWUyOnEiL3o="];
    let five = ["q\"/z7", "cSIvejc=", "cSIvejc", "q%22%2Fz7", "q\\\"/z7", "dTpxIi96Nw==", "dXNlcjpxIi96Nw==", "bWUyOnEiL3o3"];
    let three = ["q\"~", "cSJ+", "cSJ+", "q%22~", "q\\\"~", "dTpxIn4=", "dXNlcjpxIn4=", "bWUyOnEifg=="];
    for (name, forms, hidden) in [("va-four", four, true), ("va-five", five, true), ("va-three", three, false)] {
        let mut r = Runs::new(name).await;
        let project = r.project.clone();
        r.h.send("secret.save", json!({ "name": "SHORT", "kind": "password", "value": json!({ "username": "me", "password": forms[0], "urls": [] }).to_string() })).await.expect("kept");
        grant(&r.h, &project, "SHORT", json!({})).await;
        // Kept before it was asked for, not as it was.
        r.h.clock.advance(1000);
        let on = json!({ "secrets": { "PW": "SHORT" } });
        let told = |shown: &str| {
            let shown: Value = serde_json::from_str(shown).unwrap();
            format!("{} {}", shown["chunks"], shown["reason"]).replace("\\\\", "\\").replace("\\\"", "\"")
        };
        let clean = |shown: &str| {
            let told = told(shown);
            assert!(!forms.iter().any(|form| told.contains(form)), "{name}: {told}");
            assert_eq!(told.contains("before") && told.contains("after"), hidden, "{name}: {told}");
            assert_eq!(told.contains("too short to hide"), !hidden, "{name}: {told}");
        };
        let mut pieces: Vec<String> = vec!["before ".into()];
        for form in forms {
            let (start, rest) = form.split_at(2);
            pieces.extend([format!("{form} {start}"), format!("{rest} ")]);
        }
        pieces.push("after\n".into());
        let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();

        let (job, env) = r.given(on.clone()).await;
        assert_eq!(env.get("PW").map(String::as_str), Some(forms[0]));
        r.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
        clean(&r.prints(&job, &pieces, JobOutKind::Failed { reason: format!("no {} there", forms[0]) }).await);

        // Running as the hub starts again.
        let (job, _) = r.given(on).await;
        r.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
        wait("the job, running", SOON, || Some(r.output(job.as_str())).filter(|o| o["state"] == "running"));
        let Runs { h, node, member, project, thread } = r;
        node.close().await;
        drop(member);
        let h = h.again().await;
        let node = machine_running(&h, MACHINE, &["durable_steer", VAULT_CARD_FILL_FEATURE, VAULT_LOGIN_FILL_FEATURE, VAULT_FILL_FRAME_HOST_FEATURE, JOB_ENV_FEATURE], std::slice::from_ref(&job)).await;
        let member = h.client();
        let mut r = Runs { h, node, member, project, thread };
        clean(&r.prints(&job, &pieces, JobOutKind::Failed { reason: format!("no {} there", forms[0]) }).await);
        r.done().await;
    }
}

/// With a Vault password on, it is the owner's unlock for one job's variable
/// that gives it, by the ask the job names where it names one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_login_is_unlocked_for_one_job() {
    let mut r = Runs::new("va-job-lock").await;
    let project = r.project.clone();
    let (_, token) = r.h.enable().await;
    assert!(r.refused(json!({})).contains(LOCKED), "no grant opens it");
    let thread = r.thread.as_str().to_owned();
    // Asked for where it could be used: never for one kept to sites.
    grant(&r.h, &project, "GH_LOGIN", json!({ "allow_domains": ["github.com"], "settings_token": token })).await;
    assert!(raise(&mut r.h.thread(&thread), unlock_part("GH_LOGIN", "secret_env")).unwrap_err().contains("no command"));
    r.h.send("secret.set_policy", json!({ "secret": "GH_LOGIN", "settings_token": token })).await.expect("cleared");
    // One for a sign-in is none for a job.
    let sign_in = raise(&mut r.h.thread(&thread), unlock_part("GH_LOGIN", "login_fill")).unwrap();
    r.h.unlock(&sign_in, "u").await;
    assert!(r.refused(json!({})).contains(LOCKED));
    let ask = raise(&mut r.h.thread(&thread), unlock_part("GH_LOGIN", "secret_env")).unwrap();
    r.h.unlock(&ask, "u").await;
    assert!(r.refused(json!({ "secret_ask": sign_in })).contains(LOCKED), "another ask's");
    // Nor where its kind is not read: it is held to the ask it names still,
    // and given to none as a plain secret would be.
    let read_again = not_read(&r.h, "secret_meta", "kind", ("name", "GH_LOGIN"));
    assert!(r.refused(json!({ "secret_ask": sign_in })).contains(LOCKED), "another ask's, unread");
    let refused = r.refused(json!({ "secret_ask": ask }));
    assert!(refused.contains("could not be read"), "{refused}");
    read_again();
    // Beside a plain key, unlocked by an ask of its own.
    let key = raise(&mut r.h.thread(&thread), unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    r.h.unlock(&key, "u").await;
    let (job, env) = r.given(json!({ "secrets": { "PW": "GH_LOGIN", "KEY": "DEPLOY_KEY" }, "secret_ask": ask })).await;
    assert_eq!((env.get("PW").map(String::as_str), env.get("KEY").map(String::as_str)), (Some(LOGIN_PASSWORD), Some(API_KEY)));
    let shown = r.printed(&job, format!("using {LOGIN_PASSWORD} {LOGIN_PASSWORD_64}\n")).await;
    assert!(shown.contains("using ") && !shown.contains(LOGIN_PASSWORD) && !shown.contains(LOGIN_PASSWORD_64), "{shown}");
    assert!(r.refused(json!({ "secret_ask": ask })).contains(LOCKED), "used up");
    r.done().await;
}

/// The kinds the parts of `ask` were stamped with, in order.
async fn stamped(h: &Hubbed, ask: &str) -> Vec<Option<SecretKind>> {
    let id = ask.to_owned();
    let row = h.hub.record.read(move |store| store.find::<pill_proto::Ask>(&id)).await.unwrap().expect("the ask");
    let kind_of = |part: &pill_proto::Part| if let pill_proto::PartSpec::VaultUnlock { secret_kind, .. } = &part.spec { *secret_kind } else { panic!("an unlock: {part:?}") };
    row.parts.iter().map(kind_of).collect()
}

/// A job's variable may be a login's password or a key: the hub stamps
/// which on the ask as it is raised, so it is shown as what it is with the
/// vault shut. Nobody else says it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_is_stamped_with_its_items_kind_by_the_hub_alone() {
    let h = start_hub("va-kind").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut agent = h.thread(&thread);
    let mut asks = Vec::new();
    for (secret, action, kind) in [
        ("GH_LOGIN", "secret_env", SecretKind::Password),
        ("DEPLOY_KEY", "secret_env", SecretKind::ApiKey),
        ("GH_LOGIN", "totp", SecretKind::Password),
        ("OPS_TOTP", "use", SecretKind::Totp),
    ] {
        let ask = raise(&mut agent, unlock_part(secret, action)).unwrap();
        assert_eq!(stamped(&h, &ask).await, [Some(kind)], "{secret} {action}");
        asks.push(ask);
    }

    // Said by its asker, a kind is refused, the right one too: raised,
    // added or put in another's place, by a thread or the member.
    let says = |secret: &str, id: &str, kind: &str| over(unlock_part(secret, "secret_env"), json!({ "id": id, "secret_kind": kind }));
    let hubs_alone = "`secret_kind` is the hub's alone";
    for kind in ["api_key", "password"] {
        let refused = raise(&mut agent, says("GH_LOGIN", "u", kind)).unwrap_err();
        assert!(refused.contains(hubs_alone), "{refused}");
    }
    let raised = json!({ "title": "The vault", "context": "A job signs in with it.", "thread": thread, "parts": [says("GH_LOGIN", "u", "api_key")] });
    let refused = h.refused("ask.raise", raised).await;
    assert!(refused.contains(hubs_alone), "{refused}");
    let update = |change: Value| over(json!({ "ask": asks[0], "reason": "The key does it" }), change);
    for change in [json!({ "add_parts": [says("DEPLOY_KEY", "k", "password")] }), json!({ "replace_parts": [says("DEPLOY_KEY", "u", "password")] })] {
        let refused = said(agent.cmd("ask.update", update(change)));
        assert!(refused.contains(hubs_alone), "{refused}");
    }
    // Nor is one changed to another item under the kind it was stamped
    // with: the record takes no change of an unlock, only a new ask.
    let refused = said(agent.cmd("ask.update", update(json!({ "replace_parts": [unlock_part("DEPLOY_KEY", "secret_env")] }))));
    assert!(refused.contains("withdraw the ask and raise a new one"), "{refused}");
    assert_eq!(stamped(&h, &asks[0]).await, [Some(SecretKind::Password)], "as it was");
    h.hub.stop().await;
}

/// An unlock asked for again under its id is the same ask, though its item
/// was saved as another kind meanwhile: the kind is the hub's stamp, no part
/// of what its caller sent (`Command::as_sent`). Another item under that id
/// is a reused one still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_asked_again_under_its_id_is_the_same_ask_whatever_kind_its_item_is_now() {
    let h = start_hub("va-kind-again").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let actor = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
    let id = format!("idem:{thread}:ask.raise:the-deploy-key");
    let send = |secret: &str| {
        let args = json!({ "title": "A job needs a key", "context": "The booking needs an item the owner keeps locked in the vault.", "parts": [unlock_part(secret, "secret_env")] });
        h.hub.way.send(actor.clone(), Some(id.clone()), "ask.raise", args, vec![])
    };
    let ask_of = |applied: &Applied| serde_json::to_value(&applied.output).unwrap()["ask"]["id"].as_str().expect("an ask").to_owned();
    let first = send("DEPLOY_KEY").await.expect("raised");
    let ask = ask_of(&first);
    assert!(!first.replayed);
    assert_eq!(stamped(&h, &ask).await, [Some(SecretKind::ApiKey)]);

    h.send("secret.save", json!({ "name": "DEPLOY_KEY", "kind": "generic", "value": API_KEY, "replace": true, "settings_token": token })).await.expect("another kind");
    let again = send("DEPLOY_KEY").await.expect("the same ask");
    assert_eq!((again.replayed, ask_of(&again), again.revision), (true, ask.clone(), first.revision));
    assert_eq!(h.hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap().len(), 1, "no second ask");
    let fresh = raise(&mut h.thread(&thread), unlock_part("DEPLOY_KEY", "secret_env")).unwrap();
    assert_eq!(stamped(&h, &fresh).await, [Some(SecretKind::Generic)], "it is another kind now");

    let reused = send("GH_LOGIN").await.expect_err("another item");
    assert!(matches!(reused, Rejected::IdReused { .. }), "{reused:?}");
    h.hub.stop().await;
}

/// A kind its asker says is refused before anything else is looked at: in
/// the same words whether the item is there, hidden from its project or not
/// there at all, and whether a Vault password is on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kind_its_asker_says_is_refused_before_the_vault_is_looked_at() {
    let h = start_hub("va-kind-first").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.send("secret.save", json!({ "name": "KEPT_LOGIN", "kind": "password", "value": json!({ "username": "me", "password": LOGIN_PASSWORD, "urls": [] }).to_string() })).await.expect("kept");
    h.send("secret.set_policy", json!({ "secret": "KEPT_LOGIN", "allow_projects_list": false })).await.expect("hidden");
    let mut agent = h.thread(&thread);
    let mut refused = |secret: &str, says: Value| raise(&mut agent, over(unlock_part(secret, "secret_env"), says)).expect_err(secret);
    let named = ["GH_LOGIN", "KEPT_LOGIN", "NO_SUCH"];
    let hubs_alone = "`secret_kind` is the hub's alone: raise the part without it";
    // Off, one that says no kind is told that no Vault password is on.
    for secret in named {
        assert_eq!(refused(secret, json!({ "secret_kind": "password" })), hubs_alone, "{secret}, off");
        assert!(refused(secret, json!({})).contains("no Vault password is on"), "{secret}, off");
    }
    h.enable().await;
    for secret in named {
        assert_eq!(refused(secret, json!({ "secret_kind": "password" })), hubs_alone, "{secret}, on");
    }
    for secret in ["KEPT_LOGIN", "NO_SUCH"] {
        assert!(refused(secret, json!({})).contains("nothing is kept under"), "{secret}, on");
    }
    h.hub.stop().await;
}

/// An item saved as another kind while its unlock waits is shown as that
/// one, by whichever way it was saved: by its owner, as the hub was down, or
/// once the part was answered and that was taken back. Only the parts still
/// waiting that name it move, and none is a changed ask for it: a yes on its
/// way is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_unlock_is_shown_as_the_kind_its_item_is_now() {
    let h = start_hub("va-kind-moves").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    // Each for a job of its own: the very same ask raised again so soon is
    // the first one's retry.
    let [waiting, denied, other] = [("DEPLOY_KEY", "deploy"), ("DEPLOY_KEY", "roll-back"), ("GH_LOGIN", "deploy")]
        .map(|(secret, job)| raise(&mut agent, over(unlock_part(secret, "secret_env"), json!({ "target": job }))).unwrap());
    assert_ne!(waiting, denied, "two asks");
    let deny = json!({ "ask": denied, "part": "u", "deny": true });
    h.send("vault.unlock_for_ask", deny).await.expect("denied");
    let row = |h: &Hubbed, ask: &str| {
        let (record, id) = (h.hub.record.clone(), ask.to_owned());
        async move { record.read(move |store| store.find::<pill_proto::Ask>(&id)).await.unwrap().expect("the ask") }
    };
    let before = row(&h, &waiting).await;
    let save = |kind: &str| json!({ "name": "DEPLOY_KEY", "kind": kind, "value": API_KEY, "replace": true, "settings_token": token });

    h.send("secret.save", save("generic")).await.expect("another kind");
    shown_as(&h, &waiting, SecretKind::Generic).await;
    assert_eq!(stamped(&h, &denied).await, [Some(SecretKind::ApiKey)], "answered: as it was");
    assert_eq!(stamped(&h, &other).await, [Some(SecretKind::Password)], "another item's");
    let after = row(&h, &waiting).await;
    assert_eq!((after.parts[0].changed_rev(), after.updates.len()), (before.parts[0].changed_rev(), 0), "no newer a question");

    // Asked again, it is what its item is by now.
    h.send("ask.take_back", json!({ "ask": denied, "part": "u" })).await.expect("taken back");
    shown_as(&h, &denied, SecretKind::Generic).await;

    // Saved with the hub down (its file alone says so): seen as it starts.
    drop(agent);
    let Hubbed { hub, config, owner, clock, data, _scratch } = h;
    hub.stop().await;
    let kept = rusqlite::Connection::open(config.keys_path()).unwrap();
    assert_eq!(kept.execute("UPDATE secret_meta SET kind = 'api_key' WHERE name = 'DEPLOY_KEY'", []).unwrap(), 1);
    drop(kept);
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let h = Hubbed { hub, config, owner, clock, data, _scratch };
    for ask in [&waiting, &denied] {
        shown_as(&h, ask, SecretKind::ApiKey).await;
    }

    // Its owner's yes, to the part as it was first read.
    let yes = json!({ "ask": waiting, "part": "u", "password": PASSWORD, "expect_rev": before.rev });
    let unlocked = h.output("vault.unlock_for_ask", yes).await;
    assert!(unlocked["unlocked_until"].is_i64() || unlocked["unlocked_until"].is_u64(), "{unlocked}");
    h.hub.stop().await;
}

/// The kind an item was saved as is told on a waiting unlock only while its
/// asker may know of the item, as when it was raised: one given to another
/// project or to Home, hidden from projects' lists, let go, or let go and
/// another kept under its name elsewhere, behind a sealed wall or as the
/// hub's own sign-in, leaves the ask saying what it said. So it does as the
/// hub starts. Within reach again, it is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_unlock_never_tells_of_an_item_its_asker_may_not_know_of() {
    const ITEMS: [&str; 7] = ["GIVEN_KEY", "HOME_KEY", "REMADE_KEY", "SEALED_KEY", "HIDDEN_KEY", "SIGN_IN_KEY", "GONE_KEY"];
    /// The kind each is first: a policy, which keeps one from projects'
    /// lists, is a card's, a login's or a code's.
    fn was(name: &str) -> SecretKind {
        if name == "HIDDEN_KEY" { SecretKind::Password } else { SecretKind::ApiKey }
    }
    let h = start_hub("va-kind-walls").await;
    let (_, thread) = h.project_and_thread();
    let login = json!({ "username": "me", "password": LOGIN_PASSWORD, "urls": [] }).to_string();
    for name in ITEMS.into_iter().chain(["CANARY"]) {
        let value = if was(name) == SecretKind::Password { login.as_str() } else { API_KEY };
        h.send("secret.save", json!({ "name": name, "kind": was(name), "value": value })).await.expect("kept");
    }
    let (_, token) = h.enable().await;
    let mut member = h.client();
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let sealed = member.created("project.create", json!({ "name": "Client" }));
    let wall = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": sealed, "compartment": wall }));

    let mut agent = h.thread(&thread);
    let canary = raise(&mut agent, unlock_part("CANARY", "secret_env")).unwrap();
    let asks: Vec<(&str, String)> = ITEMS.into_iter().map(|name| (name, raise(&mut agent, unlock_part(name, "secret_env")).unwrap())).collect();
    for (name, ask) in &asks {
        assert_eq!(stamped(&h, ask).await, [Some(was(name))], "{name}");
    }

    let with = |args: Value| over(args, json!({ "settings_token": token }));
    let generic = |name: &str, extra: Value| with(over(json!({ "name": name, "kind": "generic", "value": API_KEY, "replace": true }), extra));
    h.send("secret.set_owner", with(json!({ "name": "GIVEN_KEY", "owner": format!("project:{elsewhere}") }))).await.expect("given");
    h.send("secret.set_owner", with(json!({ "name": "HOME_KEY", "owner": "home" }))).await.expect("Home's");
    h.send("secret.set_policy", with(json!({ "secret": "HIDDEN_KEY", "allow_projects_list": false }))).await.expect("hidden");
    for name in ["REMADE_KEY", "SEALED_KEY", "SIGN_IN_KEY", "GONE_KEY"] {
        h.send("secret.delete", with(json!({ "name": name }))).await.expect("let go");
    }
    for (name, extra) in [
        ("GIVEN_KEY", json!({})),
        ("HOME_KEY", json!({})),
        ("HIDDEN_KEY", json!({})),
        ("REMADE_KEY", json!({ "owner": format!("project:{elsewhere}") })),
        ("SEALED_KEY", json!({ "owner": format!("project:{sealed}") })),
    ] {
        h.send("secret.save", generic(name, extra)).await.expect("another kind");
    }
    h.hub.keys.put_secret("SIGN_IN_KEY", &json!({ "pill_sign_in": 1, "access": "an-access-token" }).to_string(), T0).unwrap();
    for name in ITEMS {
        let now = h.hub.keys.secret_typed(name).map(|typed| typed.kind);
        assert_eq!(now, (name != "GONE_KEY").then_some(SecretKind::Generic), "the premise: {name} is another kind, or gone");
    }
    listened(&h, &canary, &token).await;
    for (name, ask) in &asks {
        assert_eq!(stamped(&h, ask).await, [Some(was(name))], "{name}: as it was");
    }

    // Nor as the hub looks them all over, starting.
    drop((agent, member));
    let Hubbed { hub, config, owner, clock, data, _scratch } = h;
    hub.stop().await;
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let h = Hubbed { hub, config, owner, clock, data, _scratch };
    let open = h.output("vault.settings_unlock", json!({ "password": PASSWORD })).await;
    let token = open["settings_token"].as_str().expect("Settings unlocked").to_owned();
    listened(&h, &canary, &token).await;
    for (name, ask) in &asks {
        assert_eq!(stamped(&h, ask).await, [Some(was(name))], "{name}: as it was, the hub started again");
    }

    // Its asker's to know of again.
    let with = |args: Value| over(args, json!({ "settings_token": token }));
    h.send("secret.set_owner", with(json!({ "name": "GIVEN_KEY", "owner": "workspace" }))).await.expect("given back");
    h.send("secret.set_policy", with(json!({ "secret": "HIDDEN_KEY", "allow_projects_list": true }))).await.expect("listed");
    h.send("secret.save", with(json!({ "name": "HIDDEN_KEY", "kind": "generic", "value": API_KEY, "replace": true }))).await.expect("saved");
    for (name, ask) in asks.iter().filter(|(name, _)| ["GIVEN_KEY", "HIDDEN_KEY"].contains(name)) {
        shown_as(&h, ask, SecretKind::Generic).await;
        assert_eq!(stamped(&h, ask).await, [Some(SecretKind::Generic)], "{name}");
    }
    h.hub.stop().await;
}

/// Each unlock an ask waits for is shown as its own item's kind, one put
/// back to an earlier version of another kind among them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_unlock_of_an_ask_follows_its_own_item_put_back_too() {
    let h = start_hub("va-kind-parts").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let mut agent = h.thread(&thread);
    // As the tool sends it: a value is never taken from a command line.
    let by = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
    h.hub.way.send(by, None, "secret.store", json!({ "name": "MADE_KEY", "kind": "api_key", "value": API_KEY }), vec![]).await.expect("made");
    h.send("secret.save", json!({ "name": "MADE_KEY", "kind": "generic", "value": API_KEY, "replace": true })).await.expect("the owner's edit");
    let (_, token) = h.enable().await;
    let parts = [("MADE_KEY", "a"), ("DEPLOY_KEY", "b")].map(|(secret, id)| over(unlock_part(secret, "secret_env"), json!({ "id": id })));
    let raised = agent.cmd("ask.raise", json!({ "title": "The vault", "context": "The deploy needs two items the owner keeps locked in the vault.", "parts": parts })).expect("raised");
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    assert_eq!(stamped(&h, &ask).await, [Some(SecretKind::Generic), Some(SecretKind::ApiKey)]);

    h.send("secret.restore_version", json!({ "name": "MADE_KEY", "version": 1, "settings_token": token })).await.expect("put back");
    shown(&h, &ask, &[Some(SecretKind::ApiKey), Some(SecretKind::ApiKey)]).await;
    h.send("secret.save", json!({ "name": "DEPLOY_KEY", "kind": "generic", "value": API_KEY, "replace": true, "settings_token": token })).await.expect("another kind");
    shown(&h, &ask, &[Some(SecretKind::ApiKey), Some(SecretKind::Generic)]).await;
    h.hub.stop().await;
}

/// An unlock link made before its item was saved as another kind shows it as
/// it is now: its kind, label and card, and the use a yes is of. A wrong
/// password's answer and the unlock's own say the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_unlock_link_shows_its_item_as_it_is_now() {
    let h = start_hub("va-link-kind").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    let save = |name: &str, kind: &str, label: &str, value: &str| json!({ "name": name, "kind": kind, "label": label, "value": value, "replace": true, "settings_token": token });

    let key = unlock_link(&mut agent, "DEPLOY_KEY", "secret_env");
    assert_eq!(link_shows(&h, &key).await, (SecretKind::ApiKey, Some("The api_key".into()), None, Some("secret_env")));
    h.send("secret.save", save("DEPLOY_KEY", "generic", "The deploy key", API_KEY)).await.expect("another kind");
    let now = (SecretKind::Generic, Some("The deploy key".to_owned()), None, Some("secret_env"));
    assert_eq!(link_shows(&h, &key).await, now);
    let wrong = h.answer(submit(&key, "a wrong password")).await.spec.expect("good for its other tries");
    assert_eq!((wrong.secret_kind, wrong.label.as_deref(), wrong.attempts_remaining), (SecretKind::Generic, Some("The deploy key"), Some(2)));
    let kept = h.answer(submit(&key, PASSWORD)).await.kept.expect("unlocked");
    assert_eq!((kept.kind, kept.label.as_deref()), (SecretKind::Generic, Some("The deploy key")));

    // Asked for its kind's own use: that of the kind it is now.
    let card = unlock_link(&mut agent, "TRAVEL_CARD", "use");
    assert_eq!(link_shows(&h, &card).await, (SecretKind::Card, Some("The card".into()), Some("Visa 4242".into()), Some("card_fill")));
    h.send("secret.save", save("TRAVEL_CARD", "totp", "The code", SEED)).await.expect("another kind");
    assert_eq!(link_shows(&h, &card).await, (SecretKind::Totp, Some("The code".into()), None, Some("totp")));

    // Asked for a use its kind has no more: shown as it is, and refused.
    let code = unlock_link(&mut agent, "OPS_TOTP", "totp");
    h.send("secret.save", save("OPS_TOTP", "generic", "Not a code", API_KEY)).await.expect("another kind");
    assert_eq!(link_shows(&h, &code).await, (SecretKind::Generic, Some("Not a code".into()), None, Some("totp")));
    let refused = h.answer(submit(&code, PASSWORD)).await.error.expect("refused");
    assert!(refused.contains("has no `totp` use"), "{refused}");
    h.hub.stop().await;
}

/// Its asker has the link too: one whose item is no longer the asker's to
/// know of (given to another project, hidden from projects' lists, let go,
/// or let go and another kept under its name elsewhere) is refused, however
/// it is sent, in the same words for each. Within reach again, its item is
/// shown as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_unlock_link_never_tells_of_an_item_its_asker_may_not_know_of() {
    const KEYS: [&str; 3] = ["GIVEN_KEY", "REMADE_KEY", "GONE_KEY"];
    let h = start_hub("va-link-walls").await;
    let assistant = assistant_thread(&h);
    let (_, thread) = h.project_and_thread();
    for name in KEYS {
        h.send("secret.save", json!({ "name": name, "kind": "api_key", "label": "As it was", "value": API_KEY })).await.expect("kept");
    }
    // Only a login, a card or a code is hidden from projects' lists.
    let login = json!({ "username": "me", "password": LOGIN_PASSWORD, "urls": ["https://github.com"] }).to_string();
    h.send("secret.save", json!({ "name": "HIDDEN_KEY", "kind": "password", "label": "As it was", "value": login })).await.expect("kept");
    let (_, token) = h.enable().await;
    let elsewhere = h.client().created("project.create", json!({ "name": "Elsewhere" }));
    let mut agent = h.thread(&thread);
    let links = KEYS.map(|name| (name, unlock_link(&mut agent, name, "secret_env")));
    // For a use a card has none of, and for whichever its kind has.
    let [sign_in, any_use] = ["login_fill", "use"].map(|action| {
        let ask = raise(&mut agent, unlock_part("HIDDEN_KEY", action)).expect("raised");
        let link = link_for(&mut agent, &ask, "u").expect("a link");
        (ask, link)
    });
    let of_login = (SecretKind::Password, Some("As it was".to_owned()), None, Some("login_fill"));
    for (_, link) in [&sign_in, &any_use] {
        assert_eq!(link_shows(&h, link).await, of_login);
    }

    let with = |args: Value| over(args, json!({ "settings_token": token }));
    let other = |name: &str, extra: Value| with(over(json!({ "name": name, "kind": "generic", "label": "Not to be told", "value": API_KEY, "replace": true }), extra));
    let hide = |hidden: bool| with(json!({ "secret": "HIDDEN_KEY", "allow_projects_list": !hidden }));
    let theirs = format!("project:{elsewhere}");
    h.send("secret.set_owner", with(json!({ "name": "GIVEN_KEY", "owner": theirs }))).await.expect("given");
    h.send("secret.set_policy", hide(true)).await.expect("hidden");
    for name in ["REMADE_KEY", "GONE_KEY"] {
        h.send("secret.delete", with(json!({ "name": name }))).await.expect("let go");
    }
    for (name, extra) in [("GIVEN_KEY", json!({})), ("HIDDEN_KEY", json!({ "kind": "card", "value": CARD })), ("REMADE_KEY", json!({ "owner": theirs }))] {
        h.send("secret.save", other(name, extra)).await.expect("another kind");
    }
    for (name, kind) in [("GIVEN_KEY", Some(SecretKind::Generic)), ("REMADE_KEY", Some(SecretKind::Generic)), ("GONE_KEY", None), ("HIDDEN_KEY", Some(SecretKind::Card))] {
        assert_eq!(h.hub.keys.secret_typed(name).map(|typed| typed.kind), kind, "the premise: {name} is another kind, or gone");
    }
    let not_kept = "nothing is kept under `X` that this ask's work reaches: name one `secrets_list` lists";
    let hidden = [("HIDDEN_KEY", &sign_in.1), ("HIDDEN_KEY", &any_use.1)];
    for (name, link) in links.iter().map(|(name, link)| (*name, link)).chain(hidden) {
        assert_eq!(link_refused(&h, link).await, NOT_TOLD, "{name}");
    }
    // Nor does another link for the same ask tell of it, whoever makes it.
    for (ask, _) in [&sign_in, &any_use] {
        for client in [&mut agent, &mut h.thread(&assistant), &mut h.client()] {
            let refused = link_for(client, ask, "u").expect_err("none is made");
            assert_eq!(refused.replace("HIDDEN_KEY", "X"), not_kept);
        }
        assert_eq!(h.client().ask_row(ask)["state"], "open", "unanswered");
    }

    h.send("secret.set_owner", with(json!({ "name": "GIVEN_KEY", "owner": "workspace" }))).await.expect("given back");
    h.send("secret.set_policy", hide(false)).await.expect("listed");
    let given = &links[0].1;
    assert_eq!(link_shows(&h, given).await, (SecretKind::Generic, Some("Not to be told".into()), None, Some("secret_env")), "its asker's again");
    let of_card = |action| (SecretKind::Card, Some("Not to be told".to_owned()), Some("Visa 4242".to_owned()), Some(action));
    assert_eq!(link_shows(&h, &any_use.1).await, of_card("card_fill"), "listed again");
    assert_eq!(link_shows(&h, &sign_in.1).await, of_card("login_fill"), "listed again");
    // No password was tried on either, and one is taken now.
    let wrong = h.answer(submit(&any_use.1, "a wrong password")).await;
    assert_eq!(wrong.spec.expect("good still").attempts_remaining, Some(2));
    assert_eq!(h.answer(submit(&any_use.1, PASSWORD)).await.kept.expect("unlocked").kind, SecretKind::Card);
    h.hub.stop().await;
}

/// A purchase's link shows its card as it is now, asked for by a thread or,
/// from no thread, for its project: and none shows, or unlocks, a card given
/// to another project. One hidden from projects' lists still pays on the
/// owner's yes: his own link and his assistant's show it as it is and
/// unlock it, while the asker's own tells nothing of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_purchase_link_shows_its_card_only_to_whom_may_know_of_it() {
    let h = start_hub("va-link-spend").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let (mut agent, mut mine, mut member) = (h.thread(&thread), h.thread(&assistant), h.client());
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let unthreaded = purchase_from_no_thread(&h, &project, spend(25000)).await;
    let threaded = raise(&mut agent, spend(30000)).expect("raised");
    // In no project, as the assistant is, and not the assistant.
    let helper = member.created("thread.create", json!({ "title": "An errand", "harness": "a-harness" }));
    assert!(helper != assistant, "the premise: another thread");
    let mut helper = h.thread(&helper);
    let errand = raise(&mut helper, spend(35000)).expect("raised");
    let askers = [("a thread's own", link_for(&mut agent, &threaded, "pay").expect("a link")), ("an errand's own", link_for(&mut helper, &errand, "pay").expect("a link"))];
    let owners = [("no thread's, the assistant's", &mut mine, &unthreaded), ("no thread's, the owner's", &mut member, &unthreaded)].map(|(whose, client, ask)| (whose, link_for(client, ask, "pay").expect("a link")));
    let theirs = [("a thread's, the assistant's", &mut mine), ("a thread's, the owner's", &mut member)].map(|(whose, client)| (whose, link_for(client, &threaded, "pay").expect("a link")));
    let owners: Vec<_> = owners.into_iter().chain(theirs).collect();
    let with = |args: Value| over(args, json!({ "settings_token": token }));
    let save = |label: &str, number: &str| with(json!({ "name": "TRAVEL_CARD", "kind": "card", "label": label, "value": CARD.replace("4242 4242 4242 4242", number), "replace": true }));
    let hide = |hidden: bool| with(json!({ "secret": "TRAVEL_CARD", "allow_projects_list": !hidden }));
    let give = |owner: String| with(json!({ "name": "TRAVEL_CARD", "owner": owner }));
    let card = |label: &str, shown: &str| (SecretKind::Card, Some(label.to_owned()), Some(shown.to_owned()), Some("card_fill"));
    let not_kept = "nothing is kept under `TRAVEL_CARD` that this ask's work reaches: name one `secrets_list` lists";
    for (whose, link) in owners.iter().chain(&askers) {
        assert_eq!(link_shows(&h, link).await, card("The card", "Visa 4242"), "{whose}");
    }

    h.send("secret.set_policy", hide(true)).await.expect("hidden");
    h.send("secret.save", save("A second card", "4111 1111 1111 1111")).await.expect("another card");
    for (whose, link) in &askers {
        assert_eq!(link_refused(&h, link).await, NOT_TOLD, "{whose}, hidden");
    }
    for (client, ask) in [(&mut agent, &threaded), (&mut helper, &errand)] {
        assert_eq!(link_for(client, ask, "pay").expect_err("none is made"), not_kept, "hidden: another of its own");
    }
    for (whose, link) in &owners {
        assert_eq!(link_shows(&h, link).await, card("A second card", "Visa 1111"), "{whose}, hidden: as it is");
    }
    for client in [&mut mine, &mut member] {
        for ask in [&unthreaded, &threaded, &errand] {
            let another = link_for(client, ask, "pay").expect("made of a hidden card");
            assert_eq!(link_shows(&h, &another).await, card("A second card", "Visa 1111"));
        }
    }
    // Hidden, and no card any more: nobody's to be told of by a link.
    let login = json!({ "username": "me", "password": LOGIN_PASSWORD, "urls": ["https://github.com"] }).to_string();
    h.send("secret.save", with(json!({ "name": "TRAVEL_CARD", "kind": "password", "label": "Not to be told", "value": login, "replace": true }))).await.expect("another kind");
    for (whose, link) in owners.iter().chain(&askers) {
        assert_eq!(link_refused(&h, link).await, NOT_TOLD, "{whose}, hidden and a login");
    }
    h.send("secret.save", save("A second card", "4111 1111 1111 1111")).await.expect("a card again");

    // Beyond its asker's reach, hidden or not: the owner's yes would give it
    // to nobody.
    for hidden in [true, false] {
        h.send("secret.set_policy", hide(hidden)).await.expect("the policy");
        h.send("secret.set_owner", give(format!("project:{elsewhere}"))).await.expect("given");
        for (whose, link) in owners.iter().chain(&askers) {
            assert_eq!(link_refused(&h, link).await, NOT_TOLD, "{whose}, given to another project, hidden: {hidden}");
        }
        for client in [&mut mine, &mut member] {
            assert_eq!(link_for(client, &threaded, "pay").expect_err("none is made"), not_kept, "hidden: {hidden}");
        }
        h.send("secret.set_owner", give("workspace".into())).await.expect("given back");
    }
    for (whose, link) in owners.iter().chain(&askers) {
        assert_eq!(link_shows(&h, link).await, card("A second card", "Visa 1111"), "{whose}, listed and given back: as it is");
    }
    for ask in [&unthreaded, &threaded, &errand] {
        assert_eq!(member.ask_row(ask)["state"], "open", "unanswered");
    }

    // Hidden, the assistant's link for a thread's and the owner's for no
    // thread's each unlock the card they show; no try was counted before.
    h.send("secret.set_policy", hide(true)).await.expect("hidden");
    for (link, ask) in [(&owners[2].1, &threaded), (&owners[1].1, &unthreaded)] {
        let wrong = h.answer(submit(link, "a wrong password")).await.spec.expect("good for its other tries");
        assert_eq!((wrong.card_label.as_deref(), wrong.attempts_remaining), (Some("Visa 1111"), Some(2)));
        let kept = h.answer(submit(link, PASSWORD)).await.kept.expect("unlocked");
        assert_eq!((kept.kind, kept.label.as_deref(), kept.unlocked_until.is_some()), (SecretKind::Card, Some("A second card"), true));
        assert_eq!(member.ask_row(ask)["parts"][0]["answer"]["value"]["kind"], "yes");
    }
    h.hub.stop().await;
}

/// An item `keys.db` could not read just then is not said to be gone: no
/// link is made of it, one made before asks to be tried again, and neither
/// the app's unlock nor a new ask says nothing is kept. No try is counted,
/// and the link is as good as it was once the item is read again. One truly
/// let go is still told as not kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_whose_item_could_not_be_read_is_tried_again() {
    let h = start_hub("va-link-unread").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    let ask = raise(&mut agent, unlock_part("DEPLOY_KEY", "secret_env")).expect("raised");
    let link = link_for(&mut agent, &ask, "u").expect("a link");
    let was = link_shows(&h, &link).await;
    // A kind that is no text fails the read of the one item, as a fault of
    // the disk would.
    let set_kind = |kind: &dyn rusqlite::ToSql| {
        let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(db.execute("UPDATE secret_meta SET kind = ?1 WHERE name = 'DEPLOY_KEY'", [kind]).unwrap(), 1);
    };

    set_kind(&vec![0xffu8]);
    assert_eq!(link_refused(&h, &link).await, "the hub could not read this request: try again");
    let unlock = json!({ "ask": ask, "part": "u", "password": PASSWORD });
    let unread = [
        link_for(&mut agent, &ask, "u").expect_err("none is made"),
        raise(&mut agent, over(unlock_part("DEPLOY_KEY", "secret_env"), json!({ "reason": "Another use" }))).expect_err("not raised"),
        format!("{:?}", h.send("vault.unlock_for_ask", unlock).await.expect_err("not unlocked")),
    ];
    for why in unread {
        assert!(why.contains("keys.db") && !why.contains("nothing is kept") && !why.contains("DEPLOY_KEY"), "{why}");
    }

    set_kind(&"api_key");
    // Nor is whether links may unlock, not read, taken for a no.
    let set_workspace = |body: &str| {
        let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let was: String = db.query_row("SELECT body FROM r_workspace", [], |row| row.get(0)).unwrap();
        assert_eq!(db.execute("UPDATE r_workspace SET body = ?1", [body]).unwrap(), 1);
        was
    };
    let workspace = set_workspace("{");
    let unread = link_refused(&h, &link).await;
    set_workspace(&workspace);
    assert_eq!(unread, "the hub could not read this request: try again");

    assert_eq!(link_shows(&h, &link).await, was, "as good as it was");
    let wrong = h.answer(submit(&link, "a wrong password")).await.spec.expect("good for its other tries");
    assert_eq!(wrong.attempts_remaining, Some(2), "no try was counted before");
    let other = unlock_link(&mut agent, "DEPLOY_KEY", "use");
    assert!(h.answer(submit(&link, PASSWORD)).await.kept.is_some_and(|kept| kept.unlocked_until.is_some()), "unlocked");

    h.send("secret.delete", json!({ "name": "DEPLOY_KEY", "settings_token": token })).await.expect("let go");
    assert_eq!(link_refused(&h, &other).await, NOT_TOLD);
    h.hub.stop().await;
}

/// Nor is a link that was not read itself said to have expired: what it was
/// made with, or by whom. Its look-ups count as no failed tries of whoever
/// showed it, and it is as good as it was once it reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_link_that_was_not_read_is_tried_again() {
    use pill_hub::secret_intake::{Intake, EXPIRED, FAILED_MOST};
    const UNREAD: &str = "the hub could not read this request: try again";
    let h = start_hub("va-link-itself-unread").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let link = unlock_link(&mut h.thread(&thread), "DEPLOY_KEY", "secret_env");
    let was = link_shows(&h, &link).await;
    let digest = pill_hub::keys::digest(&link);

    let intake = Intake::new(h.hub.way.clone());
    let look = |token: &str| intake.answer(SecretIntake::GetSpec { token: token.to_owned(), hub_key: None }, Some("203.0.113.9".to_owned()));
    let read_again = not_read(&h, "secret_intake_token", "spec", ("digest", &digest));
    assert_eq!(link_refused(&h, &link).await, UNREAD);
    for _ in 0..=FAILED_MOST {
        assert_eq!(look(&link).await.error.as_deref(), Some(UNREAD));
    }
    read_again();
    assert_eq!(look(&format!("sit_{}", "ab".repeat(32))).await.error.as_deref(), Some(EXPIRED), "the first failed try from there");

    let read_again = not_read(&h, "secret_intake_token", "minter", ("digest", &digest));
    assert_eq!(link_refused(&h, &link).await, UNREAD);
    read_again();

    assert_eq!(link_shows(&h, &link).await, was, "as good as it was");
    let wrong = h.answer(submit(&link, "a wrong password")).await.spec.expect("good for its other tries");
    assert_eq!(wrong.attempts_remaining, Some(2), "no try was counted before");
    assert!(h.answer(submit(&link, PASSWORD)).await.kept.is_some_and(|kept| kept.unlocked_until.is_some()), "unlocked");
    assert_eq!(link_refused(&h, &link).await, EXPIRED, "spent, and said so");
    h.hub.stop().await;
}

/// The last wrong password uses its link up, whether or not the link can be
/// read then: its form is not shown again, as one with tries left is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_not_read_after_its_last_try_shows_no_form() {
    let h = start_hub("va-link-last-try-unread").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let link = unlock_link(&mut h.thread(&thread), "DEPLOY_KEY", "secret_env");
    // Reads until its last try is counted, and not from then on.
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch(
        "CREATE TRIGGER last_try AFTER UPDATE OF attempts ON secret_intake_token WHEN NEW.attempts = 3 \
         BEGIN UPDATE secret_intake_token SET spec = x'ff' WHERE digest = NEW.digest; END;",
    )
    .unwrap();
    for left in [2, 1] {
        assert_eq!(h.answer(submit(&link, "a wrong password")).await.spec.expect("good still").attempts_remaining, Some(left));
    }
    let last = h.answer(submit(&link, "a wrong password")).await;
    assert!(!last.ok && last.spec.is_none() && last.error.as_deref().is_some_and(|why| why.contains("this link is used up")), "{last:?}");
    assert_eq!(link_refused(&h, &link).await, "the hub could not read this request: try again", "the premise: it was not read, nor let go of");
    h.hub.stop().await;
}

/// A link whose tries are used up, kept still as it could not be let go of
/// then (the hub was moving), is refused as a spent one, its form shown by
/// nothing; and where its tries are not read, it is asked for again, never
/// said to have them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_used_up_link_still_kept_shows_no_form() {
    let h = start_hub("va-link-used-up-kept").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let link = unlock_link(&mut h.thread(&thread), "DEPLOY_KEY", "secret_env");
    let was = link_shows(&h, &link).await;
    let digest = pill_hub::keys::digest(&link);
    let had = |tries: u32| {
        let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(db.execute("UPDATE secret_intake_token SET attempts = ?2 WHERE digest = ?1", rusqlite::params![digest, tries]).unwrap(), 1);
    };

    had(3);
    assert_eq!(link_refused(&h, &link).await, pill_hub::secret_intake::EXPIRED);
    let read_again = not_read(&h, "secret_intake_token", "attempts", ("digest", &digest));
    assert_eq!(link_refused(&h, &link).await, "the hub could not read this request: try again");
    read_again();
    had(2);
    assert_eq!(link_shows(&h, &link).await, was, "its last try is good");
    assert!(h.answer(submit(&link, PASSWORD)).await.kept.is_some_and(|kept| kept.unlocked_until.is_some()), "unlocked");
    h.hub.stop().await;
}

/// A link found spent as its try is counted, or as it is let go of, shows no
/// form either, though it is not read just then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_spent_as_it_is_answered_shows_no_form() {
    let h = start_hub("va-link-spent-meanwhile").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let link = unlock_link(&mut h.thread(&thread), "DEPLOY_KEY", "secret_env");
    let was = link_shows(&h, &link).await;
    let digest = pill_hub::keys::digest(&link);
    let db = rusqlite::Connection::open(h.hub.config.keys_path()).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let spec: String = db.query_row("SELECT spec FROM secret_intake_token WHERE digest = ?1", [&digest], |row| row.get(0)).unwrap();
    let no = SecretIntake::Submit { token: link.clone(), hub_key: None, label: None, payload: Value::Null, deny: true, use_recovery_key: false };

    for (write, frame) in [("UPDATE OF attempts", submit(&link, PASSWORD)), ("DELETE", submit(&link, PASSWORD)), ("DELETE", no)] {
        // The write finds nothing of it, as of one spent, and no read after
        // it reads.
        db.execute_batch(&format!(
            "CREATE TRIGGER spent BEFORE {write} ON secret_intake_token \
             BEGIN UPDATE secret_intake_token SET spec = x'ff' WHERE digest = OLD.digest; SELECT RAISE(IGNORE); END;"
        ))
        .unwrap();
        let reply = h.answer(frame).await;
        assert!(!reply.ok && reply.spec.is_none() && reply.kept.is_none(), "{write}: {reply:?}");
        assert_eq!(reply.error.as_deref(), Some(pill_hub::secret_intake::EXPIRED), "{write}");
        assert_eq!(link_refused(&h, &link).await, "the hub could not read this request: try again", "{write}, the premise: it is not read");
        db.execute_batch("DROP TRIGGER spent;").unwrap();
        assert_eq!(db.execute("UPDATE secret_intake_token SET spec = ?2 WHERE digest = ?1", [&digest, &spec]).unwrap(), 1);
    }
    assert_eq!(link_shows(&h, &link).await, was, "nothing was answered by any");
    h.hub.stop().await;
}

/// What an unlock would be for, not read though its item was: the form,
/// which may be shown, asks to be tried again in the same words, with none of
/// why, before any password is looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_whose_use_could_not_be_read_is_tried_again() {
    let h = start_hub("va-link-use-unread").await;
    let (project, _) = h.project_and_thread();
    h.stocked(&project).await;
    h.enable().await;
    let mut member = h.client();
    member.harness("a-harness");
    let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Buyer", "harness": "a-harness" }));
    // A project's own work: the hub starts it, never the member.
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Sign in", "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let made = h.hub.record.apply(pill_proto::Envelope::new("a-buyers-thread", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let thread = row.id;
    let link = unlock_link(&mut h.thread(&thread), "GH_LOGIN", "login_fill");
    let was = link_shows(&h, &link).await;
    // Whether its thread runs in an Isolated VM is told by its role, which
    // nothing else of the link reads.
    let set_role = |body: &str| {
        let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let was: String = db.query_row("SELECT body FROM r_role WHERE id = ?1", [&role], |row| row.get(0)).unwrap();
        assert_eq!(db.execute("UPDATE r_role SET body = ?2 WHERE id = ?1", [&role, body]).unwrap(), 1);
        was
    };

    let body = set_role("{}");
    assert_eq!(link_shows(&h, &link).await, was, "the premise: the item, and that it may be told of, are read");
    for typed in ["", "a wrong password", PASSWORD] {
        let reply = h.answer(submit(&link, typed)).await;
        assert!(!reply.ok && reply.kept.is_none(), "{reply:?}");
        assert_eq!(reply.error.as_deref(), Some("the hub could not read this request: try again"));
        assert_eq!(reply.spec.expect("the form, still good").attempts_remaining, Some(3), "no try was counted");
    }
    set_role(&body);
    assert!(h.answer(submit(&link, PASSWORD)).await.kept.is_some_and(|kept| kept.unlocked_until.is_some()), "unlocked");
    h.hub.stop().await;
}

/// A hidden card's purchase, its project sealed since: the assistant's link
/// is refused as any is, and the owner's tells no more of the card than the
/// asker's own does. Listed, the owner's shows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_cards_purchase_link_is_refused_once_its_ask_is_sealed() {
    let h = start_hub("va-link-hidden-sealed").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    h.send("secret.save", json!({ "name": "CASE_CARD", "kind": "card", "label": "As it was", "value": CARD, "owner": format!("project:{project}") })).await.expect("kept");
    let (_, token) = h.enable().await;
    let (mut agent, mut mine, mut member) = (h.thread(&thread), h.thread(&assistant), h.client());
    let hide = |hidden: bool| json!({ "secret": "CASE_CARD", "allow_projects_list": !hidden, "settings_token": token });
    h.send("secret.set_policy", hide(true)).await.expect("hidden");
    let threaded = raise(&mut agent, over(spend(30000), json!({ "card": "CASE_CARD" }))).expect("raised, though hidden");
    let unthreaded = purchase_from_no_thread(&h, &project, over(spend(25000), json!({ "card": "CASE_CARD" }))).await;
    let asks = [&threaded, &unthreaded];
    let assistants = asks.map(|ask| link_for(&mut mine, ask, "pay").expect("open work's"));
    let owners = asks.map(|ask| link_for(&mut member, ask, "pay").expect("the owner's"));
    let was = (SecretKind::Card, Some("As it was".to_owned()), Some("Visa 4242".to_owned()), Some("card_fill"));
    for link in assistants.iter().chain(&owners) {
        assert_eq!(link_shows(&h, link).await, was);
    }

    let wall = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
    for link in &assistants {
        let refused = link_refused(&h, link).await;
        assert!(refused.contains("sealed compartment") && !refused.contains("CASE_"), "{refused}");
    }
    for link in &owners {
        assert_eq!(link_refused(&h, link).await, NOT_TOLD);
    }
    for ask in asks {
        assert!(link_for(&mut mine, ask, "pay").expect_err("none is made").contains("sealed compartment"));
        assert!(link_for(&mut member, ask, "pay").expect_err("none is made").contains("nothing is kept"));
        assert_eq!(member.ask_row(ask)["state"], "open", "unanswered");
    }
    h.send("secret.set_policy", hide(false)).await.expect("listed");
    for link in &owners {
        assert_eq!(link_shows(&h, link).await, was, "the owner's own, of a card its asker may know of");
    }
    h.hub.stop().await;
}

/// The assistant's link for another thread's ask, or for one from no
/// thread, is held outside the ask's project: a sealed compartment's wall
/// put round that project since shuts it, whatever became of its item. The
/// asking thread's own link, and the owner's, are as good as they were.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_assistants_unlock_link_is_refused_once_its_ask_is_sealed() {
    let h = start_hub("va-link-sealed").await;
    let assistant = assistant_thread(&h);
    let (project, thread) = h.project_and_thread();
    let its = format!("project:{project}");
    h.send("secret.save", json!({ "name": "CASE_KEY", "kind": "api_key", "label": "As it was", "value": API_KEY, "owner": its })).await.expect("kept");
    h.send("secret.save", json!({ "name": "CASE_CARD", "kind": "card", "label": "As it was", "value": CARD, "owner": its })).await.expect("kept");
    let (_, token) = h.enable().await;
    let (mut agent, mut mine, mut member) = (h.thread(&thread), h.thread(&assistant), h.client());
    let key = raise(&mut agent, unlock_part("CASE_KEY", "secret_env")).expect("raised");
    let bought = purchase_from_no_thread(&h, &project, over(spend(25000), json!({ "card": "CASE_CARD" }))).await;
    let outside = [(&key, "u"), (&bought, "pay")].map(|(ask, part)| link_for(&mut mine, ask, part).expect("open work's"));
    let own = link_for(&mut agent, &key, "u").expect("its own");
    let owners = link_for(&mut member, &bought, "pay").expect("the owner's");
    for link in &outside {
        assert_eq!(link_shows(&h, link).await.1.as_deref(), Some("As it was"));
    }

    let wall = member.created("compartment.create", json!({ "name": "Legal", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
    let save = |name: &str, kind: &str, value: String| json!({ "name": name, "kind": kind, "label": "Not to be told", "value": value, "replace": true, "settings_token": token });
    h.send("secret.save", save("CASE_KEY", "generic", API_KEY.to_owned())).await.expect("another kind");
    h.send("secret.save", save("CASE_CARD", "card", CARD.replace("4242 4242 4242 4242", "4111 1111 1111 1111"))).await.expect("another card");
    for link in &outside {
        let refused = link_refused(&h, link).await;
        assert!(refused.contains("sealed compartment") && !refused.contains("CASE_"), "{refused}");
    }
    // Their items not read just then, the wall is still what is said: never
    // to try again, which only those inside it are told.
    let read_again = ["CASE_KEY", "CASE_CARD"].map(|name| not_read(&h, "secret_meta", "kind", ("name", name)));
    for link in &outside {
        let refused = link_refused(&h, link).await;
        assert!(refused.contains("sealed compartment") && !refused.contains("CASE_"), "{refused}");
    }
    for link in [&own, &owners] {
        assert_eq!(link_refused(&h, link).await, "the hub could not read this request: try again");
    }
    read_again.into_iter().for_each(|read| read());
    for ask in [&key, &bought] {
        assert_eq!(member.ask_row(ask)["state"], "open", "unanswered");
    }

    assert_eq!(link_shows(&h, &own).await, (SecretKind::Generic, Some("Not to be told".into()), None, Some("secret_env")));
    assert_eq!(link_shows(&h, &owners).await, (SecretKind::Card, Some("Not to be told".into()), Some("Visa 1111".into()), Some("card_fill")));
    for link in [&own, &owners] {
        assert!(h.answer(submit(link, PASSWORD)).await.kept.is_some_and(|kept| kept.unlocked_until.is_some()), "unlocked");
    }
    h.hub.stop().await;
}

/// A link whose ask was answered, withdrawn or rewritten since, or its part
/// taken out of it, says no more of its item than it was made with, and is
/// refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unlock_link_whose_ask_waits_no_more_stays_as_it_was_made() {
    let h = start_hub("va-link-over").await;
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    let (_, token) = h.enable().await;
    let mut agent = h.thread(&thread);
    let mut asked = |part: Value| {
        let id = part["id"].as_str().unwrap().to_owned();
        let ask = raise(&mut agent, part).expect("raised");
        let link = link_for(&mut agent, &ask, &id).expect("a link");
        (ask, link)
    };
    // Each for a reason of its own: the very same ask, raised again at once,
    // is taken for a retry of the first.
    let [answered, withdrawn, open] = ["Print the label", "Send the parcel", "Track the parcel"].map(|why| asked(over(unlock_part("DEPLOY_KEY", "secret_env"), json!({ "reason": why }))));
    assert!(answered.0 != withdrawn.0 && withdrawn.0 != open.0 && open.0 != answered.0, "the premise: three asks");
    let rewritten = asked(spend(25000));
    let two = json!({ "title": "The vault", "context": "The booking needs an item the owner keeps locked in the vault.", "parts": [unlock_part("DEPLOY_KEY", "secret_env"), { "id": "q", "kind": "text", "question": "Which flight?" }] });
    let taken_out = agent.cmd("ask.raise", two).expect("raised")["output"]["ask"]["id"].as_str().unwrap().to_owned();
    let taken_out = (link_for(&mut agent, &taken_out, "u").expect("a link"), taken_out);
    let key = link_shows(&h, &open.1).await;
    let card = link_shows(&h, &rewritten.1).await;
    h.output("vault.unlock_for_ask", json!({ "ask": answered.0, "part": "u", "deny": true })).await;
    h.send("ask.withdraw", json!({ "ask": withdrawn.0 })).await.expect("withdrawn");
    agent.cmd("ask.update", json!({ "ask": taken_out.1, "reason": "No key is needed", "remove_parts": ["u"] })).expect("taken out");
    // The record rewrites neither an unlock nor a spend today, only takes a
    // new ask: a newer revision is put on the row by hand, as a rewrite
    // would leave it.
    {
        let db = rusqlite::Connection::open(h.hub.config.record_path()).unwrap();
        db.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(db.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].updated_rev', 1000000) WHERE id = ?1", [&rewritten.0]).unwrap(), 1, "rewritten");
    }

    let save = |name: &str, kind: &str, value: &str| json!({ "name": name, "kind": kind, "label": "As it is now", "value": value, "replace": true, "settings_token": token });
    h.send("secret.save", save("DEPLOY_KEY", "generic", API_KEY)).await.expect("another kind");
    h.send("secret.save", save("TRAVEL_CARD", "card", &CARD.replace("4242 4242 4242 4242", "4111 1111 1111 1111"))).await.expect("another card");
    assert_eq!(link_shows(&h, &open.1).await, (SecretKind::Generic, Some("As it is now".into()), None, Some("secret_env")), "the premise: one that waits follows it");
    for (link, was, why) in [(&answered.1, &key, "no open part"), (&withdrawn.1, &key, "no open ask"), (&taken_out.0, &key, "no open part"), (&rewritten.1, &card, "changed since")] {
        assert_eq!(link_shows(&h, link).await, *was, "{why}: as it was made");
        let refused = h.answer(submit(link, PASSWORD)).await;
        assert!(refused.kept.is_none() && refused.error.as_deref().is_some_and(|error| error.contains(why)), "{why}: {refused:?}");
    }
    h.hub.stop().await;
}

/// What a form is told of an item its link's holder may not be told of,
/// whatever became of it. It names no item, and says none of the words the
/// form tells other refusals by (`SecretForm.tsx`): "key", "used", "expired".
pub(super) const NOT_TOLD: &str = "nothing is kept for this request";

/// The token of an unlock link `agent` makes for an ask of its own.
fn unlock_link(agent: &mut Client, secret: &str, action: &str) -> String {
    let ask = raise(agent, unlock_part(secret, action)).expect("raised");
    link_for(agent, &ask, "u").expect("a link")
}

/// The token of an unlock link `client` makes for `part` of `ask`, or why
/// none is made.
pub(super) fn link_for(client: &mut Client, ask: &str, part: &str) -> Result<String, String> {
    match client.cmd("secret.intake_link", json!({ "mode": "vault_unlock", "ask": ask, "part": part })) {
        Ok(made) => Ok(token_of(made["output"]["url"].as_str().unwrap())),
        refused => Err(said(refused)),
    }
}

/// A purchase the owner asks for himself, for `project`: from no thread.
async fn purchase_from_no_thread(h: &Hubbed, project: &str, part: Value) -> String {
    let mut member = h.client();
    let item = member.done("item.file", json!({ "project": project, "title": "Book it" }))["output"]["item"].as_str().unwrap().to_owned();
    let args = json!({ "title": "Pay for the flight", "context": "The flight is held until tonight and needs paying for.", "item": item, "parts": [part] });
    let ask = h.output("ask.raise", args).await["ask"]["id"].as_str().expect("an ask").to_owned();
    let row = member.ask_row(&ask);
    assert!(row.get("thread").is_none_or(Value::is_null) && row["project"] == project, "the premise: from no thread, for its project: {row}");
    ask
}

/// What an unlock link's form says of its item: its kind, label and card,
/// and the use asked for.
pub(super) async fn link_shows(h: &Hubbed, token: &str) -> (SecretKind, Option<String>, Option<String>, Option<&'static str>) {
    let spec = h.answer(SecretIntake::GetSpec { token: token.to_owned(), hub_key: None }).await.spec.expect("a form");
    (spec.secret_kind, spec.label, spec.card_label, spec.action.map(|action| action.as_str()))
}

/// Why an unlock link is refused: the same as its form is read, and as it is
/// answered with no password, a wrong one, the right one or a no, with
/// nothing of its form shown by any.
pub(super) async fn link_refused(h: &Hubbed, token: &str) -> String {
    let no = SecretIntake::Submit { token: token.to_owned(), hub_key: None, label: None, payload: Value::Null, deny: true, use_recovery_key: false };
    let frames = [SecretIntake::GetSpec { token: token.to_owned(), hub_key: None }, submit(token, ""), submit(token, "a wrong password"), submit(token, PASSWORD), no];
    let mut told = Vec::new();
    for frame in frames {
        let reply = h.answer(frame).await;
        assert!(!reply.ok && reply.spec.is_none() && reply.kept.is_none(), "{reply:?}");
        told.push(reply.error.expect("why"));
    }
    told.dedup();
    assert_eq!(told.len(), 1, "told apart: {told:?}");
    told.remove(0)
}

/// Waits until every item changed so far was looked at for the unlocks
/// waiting: `canary`'s own item, an API key within its reach, saved as
/// another kind and back. The second is looked at once all that was heard
/// with the first is done.
async fn listened(h: &Hubbed, canary: &str, token: &str) {
    for (kind, now) in [("generic", SecretKind::Generic), ("api_key", SecretKind::ApiKey)] {
        h.send("secret.save", json!({ "name": "CANARY", "kind": kind, "value": API_KEY, "replace": true, "settings_token": token })).await.expect("another kind");
        shown_as(h, canary, now).await;
    }
}

/// Waits until the one part of `ask` says `kind`.
async fn shown_as(h: &Hubbed, ask: &str, kind: SecretKind) {
    shown(h, ask, &[Some(kind)]).await;
}

/// Waits until the parts of `ask`, in order, say `kinds`.
async fn shown(h: &Hubbed, ask: &str, kinds: &[Option<SecretKind>]) {
    let deadline = std::time::Instant::now() + SOON;
    loop {
        let now = stamped(h, ask).await;
        if now == kinds {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{ask} says {now:?}, not {kinds:?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// A login its manager keeps is fetched as the job starts, on a machine:
/// never asked for, nor fetched, for a thread in an Isolated VM. Whoever
/// starts the job never waits for the manager, and one stopped meanwhile is
/// given nothing.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_login_is_fetched_for_a_job_and_never_from_a_vm() {
    managers();
    let h = start_hub("va-job-live").await;
    let mut member = h.client();
    let mut mac = vm_machine(&h).await;
    let (project, _) = h.project_and_thread();
    let on = |title: &str, target: String| json!({ "project": project, "title": title, "target": target });
    let (outside, inside) = (member.created("thread.create", on("On the machine", on_the_machine())), member.created("thread.create", on("In the VM", in_the_vm())));
    let listed = || {
        ExternalItem::new("p1", "Portal").with(|i| {
            i.kind = SecretKind::Password;
            i.username = "me".into();
        })
    };
    pooled_live_source(&h, &mut mac, vec![listed()]).await;
    let plugin = sandbox_plugin(&h);
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let start = |thread: &str| json!({ "thread": thread, "command": "echo \"length ${#PW} value $PW\"", "sandbox": { "upload": false }, "secrets": { "PW": "1p/portal" } });
    let full = || listed().with(|i| i.password = "fetched-secret-0123".into());
    let shows = |end: &Value| {
        let printed = end.to_string();
        assert!(end["state"] == "done" && printed.contains("length 19") && !printed.contains("fetched-secret"), "given, and hidden: {end}");
    };

    // On a grant.
    grant(&h, &project, "1p/portal", json!({})).await;
    let refused = member.created("job.start", start(&inside));
    let end = job_ended(&mut member, &refused);
    assert!(end["state"] == "failed" && refused_in_a_vm(&end.to_string()), "{end}");
    let job = member.created("job.start", start(&outside));
    fetched_live(&mut mac, full()).await;
    shows(&job_ended(&mut member, &job));
    // Stopped as it is fetched: never run.
    let stopped = member.created("job.start", start(&outside));
    let fetch = fetch_asked(&mut mac).await;
    member.done("job.stop", json!({ "job": stopped }));
    fetch_answered(&mut mac, fetch, full()).await;
    let job = member.created("job.start", start(&outside));
    fetched_live(&mut mac, full()).await;
    shows(&job_ended(&mut member, &job));
    let never_ran = |end: Value| assert!(end["state"] == "stopped" && end["end"] == 0, "never run: {end}");
    never_ran(output_of(&mut member, &stopped));

    // On an unlock.
    h.enable().await;
    let refused = raise(&mut h.thread(&inside), unlock_part("1p/portal", "secret_env")).unwrap_err();
    assert!(refused_in_a_vm(&refused), "{refused}");
    let ask = raise(&mut h.thread(&outside), unlock_part("1p/portal", "secret_env")).unwrap();
    h.unlock(&ask, "u").await;
    // Stopped as it is fetched, it leaves its unlock whole: held until then,
    // for a job asked for meanwhile is refused.
    let stopped = member.created("job.start", start(&outside));
    let fetch = fetch_asked(&mut mac).await;
    member.done("job.stop", json!({ "job": stopped }));
    let refused = member.created("job.start", start(&outside));
    assert!(job_ended(&mut member, &refused).to_string().contains(LOCKED), "one job's");
    fetch_answered(&mut mac, fetch, full()).await;
    let began = std::time::Instant::now();
    let job = loop {
        assert!(began.elapsed() < Duration::from_secs(20), "its unlock never came back");
        let job = member.created("job.start", start(&outside));
        let fetch = loop {
            if output_of(&mut member, &job)["state"] == "failed" {
                break None;
            }
            if let Ok(fetch) = tokio::time::timeout(Duration::from_millis(100), fetch_asked(&mut mac)).await {
                break Some(fetch);
            }
        };
        if let Some(fetch) = fetch {
            fetch_answered(&mut mac, fetch, full()).await;
            break job;
        }
    };
    shows(&job_ended(&mut member, &job));
    never_ran(output_of(&mut member, &stopped));
    let job = member.created("job.start", start(&outside));
    assert!(job_ended(&mut member, &job).to_string().contains(LOCKED), "used up");
    mac.close().await;
    h.hub.stop().await;
}

/// A sandbox job that waits is given its password only while the owner's yes
/// still stands as it starts; one taken back meanwhile makes no sandbox.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_job_is_held_to_its_ask_until_it_starts() {
    let h = start_hub("va-sandbox").await;
    let mut member = h.client();
    let (project, thread) = h.project_and_thread();
    h.stocked(&project).await;
    h.send("secret.set_policy", json!({ "secret": "GH_LOGIN" })).await.expect("no grant");
    let plugin = sandbox_plugin(&h);
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let provider = h.workspace()["sandbox_providers"][0]["id"].as_str().unwrap().to_owned();
    member.done("sandbox_provider.update", json!({ "provider": provider, "max_jobs": 1 }));
    let start = |command: &str, extra: Value| over(json!({ "thread": thread, "command": command, "sandbox": { "upload": false } }), extra);
    let gate = plugin.with_file_name("gate");
    std::fs::write(&gate, "").unwrap();
    let first = member.created("job.start", start(&format!("echo holding; while [ -e '{}' ]; do sleep 0.1; done", gate.display()), json!({})));
    wait("the first job, running", SOON, || output_of(&mut member, &first).to_string().contains("holding").then_some(()));

    let (kept, gone) = (approved(&h, &thread, "GH_LOGIN", "deploy").await, approved(&h, &thread, "GH_LOGIN", "publish").await);
    let given = |ask: &str| json!({ "secrets": { "PW": "GH_LOGIN" }, "secret_ask": ask });
    let jobs = [&gone, &kept].map(|ask| member.created("job.start", start("echo \"length ${#PW} value $PW\"", given(ask))));
    tokio::time::sleep(Duration::from_millis(500)).await;
    for job in &jobs {
        assert_eq!(output_of(&mut member, job)["state"], "queued");
    }
    h.output("ask.take_back", json!({ "ask": gone, "part": "go" })).await;
    let made = || std::fs::read_to_string(plugin.with_file_name("made")).unwrap_or_default().lines().count();
    let before = made();
    std::fs::remove_file(&gate).unwrap();
    let end = job_ended(&mut member, &jobs[0]);
    assert!(end["state"] == "failed" && end.to_string().contains("no longer allows it"), "taken back while it waited: {end}");
    let end = job_ended(&mut member, &jobs[1]);
    let printed = end.to_string();
    assert!(end["state"] == "done" && printed.contains(&format!("length {}", LOGIN_PASSWORD.len())) && !printed.contains(LOGIN_PASSWORD), "given, and hidden: {end}");
    assert_eq!(made(), before + 1, "nothing was made for the other");
    // Used by the one that ran.
    h.clock.advance(6 * MINUTE);
    let job = member.created("job.start", start("echo again", given(&kept)));
    assert!(job_ended(&mut member, &job).to_string().contains("used already"));
    h.hub.stop().await;
}

/// While a sandbox job that was given its password still runs, its ask is
/// used: past its window a new job on it, and one that waited on it, are both
/// told so, and never to try the same ask again.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_a_running_sandbox_job_was_given_is_used() {
    let mut q = Queue::new("va-running").await;
    let provider = q.h.workspace()["sandbox_providers"][0]["id"].as_str().unwrap().to_owned();
    q.member.done("sandbox_provider.update", json!({ "provider": provider, "max_jobs": 2 }));
    q.h.stocked(&q.project).await;
    q.h.send("secret.set_policy", json!({ "secret": "GH_LOGIN" })).await.expect("no grant");
    let ask = approved(&q.h, &q.thread, "GH_LOGIN", "deploy").await;
    let on = || json!({ "secrets": { "PW": "GH_LOGIN" }, "secret_ask": ask });
    let runs_on = q.gate.with_file_name("runs-on");
    std::fs::write(&runs_on, "").unwrap();
    let runs = q.start(&format!("echo \"given ${{#PW}}\"; while [ -e '{}' ]; do sleep 0.1; done", runs_on.display()), on());
    let member = &mut q.member;
    wait("the job on the ask, running", SOON, || output_of(member, &runs).to_string().contains(&format!("given {}", LOGIN_PASSWORD.len())).then_some(()));
    // The other sandbox taken too, one on the same ask waits.
    let waited = q.waiting(&[("GH_LOGIN", Some(&ask))]).await;
    let made = q.made();
    q.h.clock.advance(6 * MINUTE);
    let new = q.start("echo again", on());
    let mut ends = vec![job_ended(&mut q.member, &new)];
    ends.extend(q.ends(&waited));
    for end in ends {
        let why = end.to_string();
        assert!(end["state"] == "failed" && why.contains("used already") && !why.contains("the same ask"), "{end}");
    }
    assert_eq!(q.made(), made, "nothing was made for either");
    assert_eq!(output_of(&mut q.member, &runs)["state"], "running");
    std::fs::remove_file(&runs_on).unwrap();
    assert_eq!(job_ended(&mut q.member, &runs)["state"], "done");
    q.h.hub.stop().await;
}

/// A hub whose one sandbox is taken until its `gate` goes, so what is asked
/// for meanwhile waits.
#[cfg(unix)]
struct Queue {
    h: Hubbed,
    member: Client,
    project: String,
    thread: String,
    gate: std::path::PathBuf,
    made: std::path::PathBuf,
}

#[cfg(unix)]
impl Queue {
    async fn new(name: &str) -> Queue {
        let h = start_hub(name).await;
        let mut member = h.client();
        let (project, thread) = h.project_and_thread();
        let plugin = sandbox_plugin(&h);
        member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
        let provider = h.workspace()["sandbox_providers"][0]["id"].as_str().unwrap().to_owned();
        member.done("sandbox_provider.update", json!({ "provider": provider, "max_jobs": 1 }));
        Queue { h, member, project, thread, gate: plugin.with_file_name("gate"), made: plugin.with_file_name("made") }
    }

    fn start(&mut self, command: &str, extra: Value) -> String {
        self.member.created("job.start", over(json!({ "thread": self.thread, "command": command, "sandbox": { "upload": false } }), extra))
    }

    /// Takes the one sandbox there may be, then asks for a job of each login
    /// (on the ask beside it, if any), which waits.
    async fn waiting(&mut self, logins: &[(&str, Option<&str>)]) -> Vec<String> {
        std::fs::write(&self.gate, "").unwrap();
        let first = self.start(&format!("echo holding; while [ -e '{}' ]; do sleep 0.1; done", self.gate.display()), json!({}));
        let member = &mut self.member;
        wait("the first job, running", SOON, || output_of(member, &first).to_string().contains("holding").then_some(()));
        let jobs: Vec<String> = logins.iter().map(|(login, ask)| self.start("echo \"length ${#PW} value $PW\"", json!({ "secrets": { "PW": login }, "secret_ask": ask }))).collect();
        tokio::time::sleep(Duration::from_millis(700)).await;
        for job in &jobs {
            assert_eq!(output_of(&mut self.member, job)["state"], "queued");
        }
        jobs
    }

    fn made(&self) -> usize {
        std::fs::read_to_string(&self.made).unwrap_or_default().lines().count()
    }

    /// Lets them go: how each ended.
    fn ends(&mut self, jobs: &[String]) -> Vec<Value> {
        std::fs::remove_file(&self.gate).unwrap();
        jobs.iter().map(|job| job_ended(&mut self.member, job)).collect()
    }
}

/// A job that waits is given a login only as it would be given it then: on a
/// grant, an ask or an unlock alike, what the owner changes meanwhile holds,
/// and no sandbox is made for one it stops.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_job_is_held_to_what_its_owner_changed_meanwhile() {
    let mut q = Queue::new("va-waits").await;
    let project = q.project.clone();
    let thread = q.thread.clone();
    let (granted, asked) = (["UNGRANTED", "PINNED", "DELETED", "HIDDEN", "KEPT"], ["ASK_PINNED", "ASK_DELETED", "ASK_KEPT"]);
    for name in granted.iter().chain(&asked) {
        keep_login(&q.h, name, json!([])).await;
    }
    for name in granted {
        grant(&q.h, &project, name, json!({})).await;
    }
    let mut asks = Vec::new();
    for name in asked {
        asks.push(approved(&q.h, &thread, name, "deploy").await);
    }
    let logins: Vec<(&str, Option<&str>)> = granted.iter().map(|name| (*name, None)).chain(asked.iter().zip(&asks).map(|(name, ask)| (*name, Some(ask.as_str())))).collect();
    let jobs = q.waiting(&logins).await;
    q.h.send("secret.set_policy", json!({ "secret": "UNGRANTED" })).await.expect("no grant");
    q.h.send("secret.set_policy", json!({ "secret": "HIDDEN", "allow_projects_list": false })).await.expect("hidden");
    for name in ["PINNED", "ASK_PINNED"] {
        grant(&q.h, &project, name, json!({ "allow_domains": ["example.com"] })).await;
    }
    for name in ["DELETED", "ASK_DELETED"] {
        q.h.send("secret.delete", json!({ "name": name })).await.expect("deleted");
    }
    let before = q.made();
    let ends = q.ends(&jobs);
    for ((login, _), end) in logins.iter().zip(&ends) {
        let said = end.to_string();
        assert!(!said.contains(LOGIN_PASSWORD), "{login}: {end}");
        let why = match *login {
            "KEPT" | "ASK_KEPT" => {
                assert!(end["state"] == "done" && said.contains(&format!("length {}", LOGIN_PASSWORD.len())), "{login}: {end}");
                continue;
            }
            "UNGRANTED" => "approved ask",
            "PINNED" | "ASK_PINNED" => "given to no command",
            _ => "is kept",
        };
        assert!(end["state"] == "failed" && end["reason"].as_str().unwrap().contains(why), "{login}: {end}");
    }
    assert_eq!(q.made(), before + 2, "one for each given its login, and none for another");

    // An ask's five minutes run while its job waits, which its own use of it
    // does not stop: over, it goes back, for another.
    let ask = approved(&q.h, &thread, "ASK_KEPT", "publish").await;
    let jobs = q.waiting(&[("ASK_KEPT", Some(&ask))]).await;
    q.h.clock.advance(6 * MINUTE);
    let end = q.ends(&jobs).remove(0);
    let why = end["reason"].as_str().unwrap();
    assert!(end["state"] == "failed" && why.contains("more than 5 minutes") && why.contains("start the job again on the same ask") && !why.contains("used already"), "{end}");
    let jobs = q.waiting(&[("ASK_KEPT", Some(&ask))]).await;
    let end = q.ends(&jobs).remove(0);
    assert!(end["state"] == "done", "its own use never shuts it out: {end}");

    // Locked meanwhile, neither a grant nor an ask gives one.
    let jobs = q.waiting(&[("KEPT", None), ("ASK_KEPT", Some(&ask))]).await;
    let (_, token) = q.h.enable().await;
    for end in q.ends(&jobs) {
        assert!(end["state"] == "failed" && end.to_string().contains(LOCKED), "{end}");
    }
    // Nor does an unlock give one kept to sites, or deleted, since.
    let mut unlocks = Vec::new();
    for name in ["KEPT", "ASK_KEPT", "UNGRANTED"] {
        let ask = raise(&mut q.h.thread(&thread), unlock_part(name, "secret_env")).unwrap();
        q.h.unlock(&ask, "u").await;
        unlocks.push(ask);
    }
    let jobs = q.waiting(&[("KEPT", Some(&unlocks[0])), ("ASK_KEPT", Some(&unlocks[1])), ("UNGRANTED", Some(&unlocks[2]))]).await;
    grant(&q.h, &project, "KEPT", json!({ "allow_domains": ["example.com"], "settings_token": token })).await;
    q.h.send("secret.delete", json!({ "name": "ASK_KEPT", "settings_token": token })).await.expect("deleted");
    let ends = q.ends(&jobs);
    assert!(ends[0]["state"] == "failed" && ends[0].to_string().contains("given to no command"), "{}", ends[0]);
    assert_eq!(ends[1]["state"], "failed", "{}", ends[1]);
    assert_eq!(ends[2]["state"], "done", "{}", ends[2]);
    q.h.hub.stop().await;
}

/// On the very machine that runs its thread, nothing is typed for the rest of
/// a turn whose computer use the person stopped: the hub sends it no fill.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_turn_types_nothing_on_its_own_machine() {
    let h = start_hub("va-stopped").await;
    let mut node = desktop(&h).await;
    let mut member = h.client();
    member.harness("a-harness");
    let (project, _) = member.project_with("Trips", json!({ "harness": "a-harness" }));
    let thread = worker(&mut member, &mut node, &project).await.as_str().to_owned();
    keep_login(&h, "MAC_LOGIN", json!([])).await;
    grant(&h, &project, "MAC_LOGIN", json!({})).await;
    let args = || fill("MAC_LOGIN", "password", json!({ "focused": true }));
    sent(&h, &mut node, &thread, args(), None).await.expect("in its turn").1.expect("filled");
    h.output("thread.cua_stop", json!({ "thread": thread, "node": MACHINE })).await;
    let refused = sent(&h, &mut node, &thread, args(), None).await.unwrap_err();
    assert!(refused.contains("stopped this thread's computer use"), "{refused}");
    sent(&h, &mut node, &thread, fill("MAC_LOGIN", "password", json!({ "target": "T1" })), None).await.expect("a page is no desktop").1.expect("filled");
    node.close().await;
    h.hub.stop().await;
}

/// An unlock ends with the Vault password: a job that waited is not given a
/// login on it once the password is off, its value kept, replaced, or deleted
/// and kept anew under its name, nor once it is on again.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_jobs_unlock_ends_as_the_vault_password_is_turned_off() {
    const ANOTHER: &str = "another-Pass-4-it";
    let mut q = Queue::new("va-lock-off").await;
    let project = q.project.clone();
    let thread = q.thread.clone();
    let names = ["KEPT", "REPLACED", "RECREATED"];
    for name in names {
        keep_login(&q.h, name, json!([])).await;
        grant(&q.h, &project, name, json!({})).await;
    }
    let replaced = |name: &str| json!({ "name": name, "kind": "password", "value": json!({ "username": "me", "password": ANOTHER, "urls": [] }).to_string(), "replace": name == "REPLACED" });
    q.h.enable().await;
    let mut asks = Vec::new();
    for name in names {
        let ask = raise(&mut q.h.thread(&thread), unlock_part(name, "secret_env")).unwrap();
        q.h.unlock(&ask, "u").await;
        asks.push(ask);
    }
    let on: Vec<(&str, Option<&str>)> = names.iter().zip(&asks).map(|(name, ask)| (*name, Some(ask.as_str()))).collect();
    let jobs = q.waiting(&on).await;
    q.h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    q.h.send("secret.save", replaced("REPLACED")).await.expect("replaced");
    q.h.send("secret.delete", json!({ "name": "RECREATED" })).await.expect("deleted");
    q.h.send("secret.save", replaced("RECREATED")).await.expect("kept anew");
    grant(&q.h, &project, "RECREATED", json!({})).await;
    let before = q.made();
    for (name, end) in names.iter().zip(q.ends(&jobs)) {
        let said = end.to_string();
        assert!(end["state"] == "failed" && end["reason"].as_str().unwrap().contains("Vault password was turned off: start the job again"), "{name}: {end}");
        assert!(!said.contains(LOGIN_PASSWORD) && !said.contains(ANOTHER), "{name}: {end}");
    }
    assert_eq!(q.made(), before, "no sandbox is made for them");
    // Started again, each is given what is kept now, on its grant.
    for (name, password) in [("KEPT", LOGIN_PASSWORD), ("REPLACED", ANOTHER), ("RECREATED", ANOTHER)] {
        let job = q.start("echo \"length ${#PW}\"", json!({ "secrets": { "PW": name } }));
        let end = job_ended(&mut q.member, &job);
        assert!(end["state"] == "done" && end.to_string().contains(&format!("length {}", password.len())), "{name}: {end}");
    }

    // Off and on again meanwhile, it is another lock: none of its unlocks.
    q.h.enable().await;
    let ask = raise(&mut q.h.thread(&thread), unlock_part("KEPT", "secret_env")).unwrap();
    q.h.unlock(&ask, "u").await;
    let jobs = q.waiting(&[("KEPT", Some(&ask))]).await;
    q.h.output("vault.password_disable", json!({ "password": PASSWORD })).await;
    q.h.enable().await;
    let end = q.ends(&jobs).remove(0);
    assert!(end["state"] == "failed" && end.to_string().contains(LOCKED), "{end}");
    q.h.hub.stop().await;
}

/// In a sandbox too, nothing is shown of what a job prints that was given a
/// password too short to hide; what the hub said before that is.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_job_with_a_password_too_short_to_hide_shows_nothing() {
    let mut q = Queue::new("va-short-sandbox").await;
    let project = q.project.clone();
    q.h.send("secret.save", json!({ "name": "SHORT", "kind": "password", "value": json!({ "username": "me", "password": "q~7", "urls": [] }).to_string() })).await.expect("kept");
    grant(&q.h, &project, "SHORT", json!({})).await;
    for (command, state) in [("echo \"seen $PW\"", "done"), ("echo \"seen $PW\"; exit 3", "failed")] {
        let job = q.start(command, json!({ "secrets": { "PW": "SHORT" } }));
        let end = job_ended(&mut q.member, &job);
        let said = format!("{} {}", end["chunks"], end["reason"]);
        assert!(end["state"] == state && said.contains("too short to hide") && !said.contains("seen") && !said.contains("q~7"), "{end}");
    }
    q.h.hub.stop().await;
}
