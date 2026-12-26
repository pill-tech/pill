//! Sidebar Pages on the hub: the bytes the record never keeps, the reads
//! agents and the app make, and the bridge a page calls Pill through.
//!
//! - Bundles, action scripts and datasets are kept here, each a
//!   content-addressed blob (`sha256:<hex>`, [`crate::pages::Pages`]) in a
//!   folder of its own: a bundle only once the linter passed it
//!   ([`crate::sidebar_page_lint`]), so a bundle the hub keeps is a linted
//!   one. The record is given the hash alone ([`keep`]).
//! - The reads (`sidebar_page.guide`, `.list`, `.read`, `.diagnostics`,
//!   `.store_get`, `.dataset_get`) answer from the record, under its
//!   rule of who sees which page, and add the bytes kept here. A client
//!   reads a page's `index.html` with `sidebar_page.read` (`html: true`)
//!   the same way on every connection, the E2EE relay too.
//! - The bridge (`sidebar_page.call`) is [`crate::sidebar_page_bridge`]'s:
//!   an allowlist held to the page's own scope.
//! - A pinned deliverable (`deliverable` on a publish) carries no bytes:
//!   nothing is linted, staged or smoke checked for it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_record::RecordStore;
use pill_proto::{Actor, Command, Rejected, SidebarPageDatasetGetArgs, SidebarPageListArgs, SidebarPageOnRead, SidebarPageReadArgs, SidebarPageStoreGetArgs};
use serde_json::{json, Value};

use crate::pages::Pages;
use crate::record::Record;
use crate::registry::ReadWith;

/// Where the hub keeps what sidebar pages are made of.
#[derive(Clone)]
pub struct SidebarPages {
    /// Where the three folders below are.
    root: PathBuf,
    /// Linted `index.html` bundles.
    bundles: Pages,
    /// Single-file action scripts.
    scripts: Pages,
    /// Datasets, as JSON.
    data: Pages,
    /// The stock Views this release ships, by their bundle's hash
    /// ([`crate::stock_views`]): a publish naming one writes its bundle to
    /// `bundles` as any View's ([`prepare`]); served from here only while
    /// it is not on disk yet. None: this release's own
    /// ([`crate::stock_views::embedded`]), indexed when first asked for.
    stock: Option<crate::stock_views::StockIndex>,
    /// Held while blobs are written or made new again ([`Staged::commit`])
    /// and while a sweep reads and removes them ([`SidebarPages::collect`]):
    /// a blob a publish names again is either made new before the sweep
    /// looks at its time, or written again after the sweep, never removed
    /// between the two.
    gc: Arc<Mutex<()>>,
}

impl SidebarPages {
    pub fn new(dir: PathBuf) -> SidebarPages {
        SidebarPages {
            bundles: Pages::new(dir.join("bundles")),
            scripts: Pages::new(dir.join("scripts")),
            data: Pages::new(dir.join("data")),
            stock: None,
            root: dir,
            gc: Arc::default(),
        }
    }

    /// The same folders under another registry than the one this release
    /// ships ([`crate::stock_views::STOCK_VIEWS`]): tests' alone (the
    /// hub's own and its end-to-end tests'), never reachable from the wire.
    #[doc(hidden)]
    pub fn with_stock_views(mut self, specs: &'static [crate::stock_views::StockViewSpec]) -> SidebarPages {
        self.stock = Some(crate::stock_views::index(specs));
        self
    }

    /// The stock Views known here, by their bundle's hash.
    fn stock(&self) -> &crate::stock_views::StockIndex {
        self.stock.as_ref().unwrap_or_else(|| crate::stock_views::embedded())
    }

    /// Whether a bundle is one of the stock Views this release ships
    /// (nothing copied).
    pub fn has_stock_bundle(&self, blob: &str) -> bool {
        self.stock().contains_key(blob)
    }

    /// The stock View this release ships whose bundle this is.
    pub fn stock_spec(&self, blob: &str) -> Option<&'static crate::stock_views::StockViewSpec> {
        self.stock().get(blob).copied()
    }

    /// Whether a bundle can be served: kept, or a stock View's this release
    /// ships (an embedded one never copied to say so).
    fn has_bundle(&self, blob: &str) -> bool {
        self.has_stock_bundle(blob) || self.bundles.get(blob).is_some()
    }

    /// The refusal to a stock View moved to a sidebar (`home`: Home's) its
    /// template, as this release ships it, is not for; none for a custom
    /// View, or one whose template no longer ships.
    pub fn move_refusal(&self, page: &pill_proto::SidebarPage, home: bool) -> Option<String> {
        let origin = page.origin.as_ref()?;
        let spec = self.stock().values().filter(|spec| spec.template_id == origin.template_id).max_by_key(|spec| pill_proto::sidebar_page_semver(spec.template_version).unwrap_or_default())?;
        crate::stock_views::scope_refusal(spec, home)
    }

    fn gc_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.gc.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keeps a dataset the hub itself filled (an action's stdout): where.
    pub fn keep_dataset(&self, json: &str) -> Result<String, String> {
        let _held = self.gc_lock();
        self.data.put(json)
    }

    /// A kept bundle: on disk, else a stock View's this release ships not
    /// yet written there.
    pub fn bundle(&self, blob: &str) -> Option<String> {
        self.bundles.get(blob).or_else(|| self.stock().get(blob).map(|spec| spec.html.to_owned()))
    }

    /// A kept dataset.
    pub fn dataset(&self, blob: &str) -> Option<String> {
        self.data.get(blob)
    }

    /// A kept script.
    pub fn script(&self, blob: &str) -> Option<String> {
        self.scripts.get(blob)
    }

    /// Lints a bundle: where it would be kept, or every problem. Nothing
    /// is written.
    pub fn check_bundle(html: &str) -> Result<String, String> {
        Self::check_bundle_with_slots(html, None)
    }

    /// Lints a bundle as [`Self::check_bundle`], its `pill.contract` calls
    /// held to the slots the View declares (`declared_slots`) when it
    /// declares any.
    pub fn check_bundle_with_slots(html: &str, declared_slots: Option<&[&str]>) -> Result<String, String> {
        if let Some(problems) = crate::sidebar_page_lint::report(&crate::sidebar_page_lint::check_with_slots(html, declared_slots)) {
            return Err(problems);
        }
        Ok(Pages::blob_of(html))
    }

    /// Lints a bundle and keeps it: where it is kept, or every problem.
    pub fn keep_bundle(&self, html: &str) -> Result<String, String> {
        Self::check_bundle(html)?;
        self.bundles.put(html)
    }

    /// Removes every blob no page or dataset names (`keep`) that is older
    /// than `grace`, and any half-written file as old: what a refused or
    /// replaced publish, or a dataset filled again, left. How many went.
    pub fn collect(&self, keep: &HashSet<String>, grace: Duration) -> usize {
        let _held = self.gc_lock();
        let mut gone = 0;
        for dir in [&self.root.join("bundles"), &self.root.join("scripts"), &self.root.join("data")] {
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let blob = format!("sha256:{name}");
                if keep.contains(&blob) {
                    continue;
                }
                let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age >= grace);
                if old && std::fs::remove_file(entry.path()).is_ok() {
                    gone += 1;
                }
            }
        }
        gone
    }
}

/// The bytes a command named, checked and hashed, kept in memory: written
/// once the record took the command ([`Staged::commit`]), never before, so
/// a refused command leaves nothing on disk.
#[derive(Default, Debug)]
pub struct Staged {
    writes: Vec<(Pages, String)>,
    /// Blobs kept already that the command names by hash alone: made new
    /// again once it is taken, so no sweep takes one from under it.
    touches: Vec<(Pages, String)>,
    /// The bundle sent, for its smoke check before it is published.
    html: Option<String>,
    /// Each action's script, by its hash, for its preflight.
    scripts: HashMap<String, String>,
    gc: Option<Arc<Mutex<()>>>,
}

impl Staged {
    fn stage(&mut self, pages: &Pages, content: String) -> String {
        let blob = Pages::blob_of(&content);
        self.writes.push((pages.clone(), content));
        blob
    }

    /// Makes a kept blob new now (under the sweep's lock, held by
    /// [`prepare`]) and again when the command is taken: whether it is
    /// still kept.
    fn touch(&mut self, pages: &Pages, blob: &str) -> bool {
        self.touches.push((pages.clone(), blob.to_owned()));
        pages.touch(blob)
    }

    /// Whether it holds anything to write.
    pub fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.touches.is_empty()
    }

    /// The bundle the command sent, when it sent one.
    pub fn html(&self) -> Option<&str> {
        self.html.as_deref()
    }

    /// An action's script by its hash, sent or kept.
    pub fn script(&self, blob: &str) -> Option<&str> {
        self.scripts.get(blob).map(String::as_str)
    }

    /// Writes what was staged, and makes what it names by hash new again:
    /// content-addressed, so writing it again is harmless.
    pub fn commit(self) -> Result<(), String> {
        let _held = self.gc.as_ref().map(|gc| gc.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        for (pages, content) in self.writes {
            pages.put(&content)?;
        }
        for (pages, blob) in self.touches {
            if !pages.touch(&blob) {
                return Err(format!("{blob} the record now names is no longer kept"));
            }
        }
        Ok(())
    }
}

/// The words a command refused before the record is told it says.
fn refused(why: impl Into<String>) -> Rejected {
    Rejected::invalid(why)
}

/// An `expected_sha256` as the hub names a bundle (`sha256:` and 64
/// lowercase hex digits): given with `sha256:` (in any case) or bare, its
/// digits in either case.
fn expected_bundle(given: &str) -> Result<String, String> {
    let given = given.trim();
    let hex = match given.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("sha256:") => &given[7..],
        _ => given,
    };
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("`expected_sha256` is a sha256: 64 hex digits, `sha256:` before them or not".into());
    }
    Ok(format!("sha256:{}", hex.to_ascii_lowercase()))
}

/// The hashes a command names without their bytes, and the page it names.
fn hashes_named(command: &Command) -> (Option<pill_proto::SidebarPageId>, Vec<String>) {
    match command {
        Command::SidebarPageUpsert(up) => {
            let mut named = Vec::new();
            if up.html.is_none() && !up.bundle_sha256.is_empty() {
                named.push(up.bundle_sha256.clone());
            }
            for action in up.actions.iter().flatten() {
                if action.script.is_none() && !action.script_sha256.is_empty() {
                    named.push(action.script_sha256.clone());
                }
            }
            (up.page.clone(), named)
        }
        Command::SidebarPageDatasetPut(put) if put.data.is_none() && !put.data_sha256.is_empty() => (Some(put.page.clone()), vec![put.data_sha256.clone()]),
        _ => (None, Vec::new()),
    }
}

/// What the hub does to a sidebar page's command before the record sees
/// it, off the async runtime: a page's `html` linted, each action's
/// `script` and a dataset's `data` checked, and each replaced by its hash,
/// its bytes staged ([`Staged`]); an agent's label held to the sidebar's
/// length, on a publish and on a rename. A hash sent without its bytes is
/// taken from the member or the hub when this hub keeps it, and from a
/// thread only when the page already names it (`named`): no thread learns
/// whether a blob of another page, sealed or not, is kept. A pinned
/// deliverable's publish carries no bytes to lint or stage, and is refused
/// if it does. Every other command is left as it is.
pub fn prepare(pages: &SidebarPages, actor: &Actor, named: &HashSet<String>, command: &mut Command) -> Result<Staged, Rejected> {
    prepare_kept(pages, actor, named, None, command)
}

/// The View a publish lands on, as the record holds it now: its contract
/// slots and its live bundle ([`stage`] reads it, only for a publish the
/// caller may make there). What a publish that leaves out its `contracts`
/// or its bundle is linted against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptView {
    pub slots: Vec<String>,
    pub bundle_sha256: String,
}

/// [`prepare`], knowing the View the publish lands on (`kept`): a new
/// bundle sent without `contracts` is held to the slots the View declares
/// already, and new `contracts` sent without a bundle hold the bundle it
/// keeps (or the one it names by hash) to them: a View never calls a slot
/// it does not declare, whichever half of it changes.
pub fn prepare_kept(pages: &SidebarPages, actor: &Actor, named: &HashSet<String>, kept: Option<&KeptView>, command: &mut Command) -> Result<Staged, Rejected> {
    let trusted = matches!(actor, Actor::Member { .. } | Actor::Hub);
    let hash_ok = |kept: bool, blob: &str| if trusted { kept } else { named.contains(blob) };
    let mut staged = Staged { gc: Some(pages.gc.clone()), ..Staged::default() };
    // Held while blobs named by their hash are found and made new: a sweep
    // either ran before (and the blob is gone, refused below) or waits.
    let _held = pages.gc_lock();
    match command {
        Command::SidebarPageUpsert(up) => {
            // A sidebar label agents publish: short, and no `Dashboard`.
            if let Some(title) = &up.title {
                pill_proto::sidebar_page_label(title).map_err(refused)?;
            }
            // A stock View's origin: the hub's alone, of a stock View this
            // release ships (its template, version and bundle), on a sidebar
            // its template is for.
            if let Some(origin) = &up.origin {
                if !matches!(actor, Actor::Hub) {
                    return Err(Rejected::not_allowed("a View's stock origin is the hub's alone to set: publish without `origin`"));
                }
                let Some(spec) = pages.stock_spec(&origin.base_sha256).filter(|spec| spec.template_id == origin.template_id && spec.template_version == origin.template_version) else {
                    return Err(refused(format!("{}@{} names no stock View this release ships", origin.template_id, origin.template_version)));
                };
                // Its bundle and its contracts exactly the template's: a
                // stock origin never rides on another bundle or other slots.
                if up.bundle_sha256 != origin.base_sha256 || up.html.is_some() {
                    return Err(refused(format!("{}@{} is published by its stock bundle's hash alone", origin.template_id, origin.template_version)));
                }
                if up.contracts.as_ref() != Some(&spec.contracts()) {
                    return Err(refused(format!("{}@{} declares its template's own contract slots, exactly", origin.template_id, origin.template_version)));
                }
                if up.page.is_none() {
                    let home = up.home || up.project.is_none();
                    if let Some(refusal) = crate::stock_views::scope_refusal(spec, home) {
                        return Err(refused(refusal));
                    }
                }
            }
            // A `path` is read into `html` on the way in, from the
            // publishing thread's own machine (`WayIn::read_sidebar_page_path`);
            // one still here was never read.
            if up.path.is_some() {
                return Err(refused("a `path` is read from a thread's own folder: send the page's `html`"));
            }
            // A pin: no bundle, no actions, nothing to lint or stage (so no
            // smoke check or preflight follows: `staged.html` stays none).
            if up.deliverable.is_some() || up.wiki_page.is_some() {
                if up.html.is_some() || up.expected_sha256.is_some() || !up.bundle_sha256.is_empty() || up.actions.as_ref().is_some_and(|a| !a.is_empty()) || up.contracts.as_ref().is_some_and(|c| !c.is_empty()) {
                    let what = if up.deliverable.is_some() { "deliverable" } else { "wiki doc" };
                    return Err(refused(format!("a pinned {what} carries no `html` or `actions` (nor `expected_sha256`): pin it alone, or publish a View of its own")));
                }
                return Ok(staged);
            }
            // The bundle exactly as tested: its hash checked before it is
            // linted, so a mismatch is told first and nothing is staged.
            if let Some(expected) = up.expected_sha256.take() {
                let expected = expected_bundle(&expected).map_err(refused)?;
                let got = match &up.html {
                    Some(html) => Pages::blob_of(html),
                    None if !up.bundle_sha256.is_empty() => up.bundle_sha256.clone(),
                    None => return Err(refused("`expected_sha256` checks a bundle: send the page's `html` or its `path`")),
                };
                if got != expected {
                    return Err(refused(format!("the bundle's sha256 is {got}, not the expected {expected}: nothing was published")));
                }
            }
            // The slots the View declares after this publish: those it sends,
            // else those it has (`contracts` left out keeps them).
            let declared: Option<Vec<String>> = match &up.contracts {
                Some(slots) => Some(slots.iter().map(|slot| slot.slot.clone()).collect()),
                None => kept.map(|kept| kept.slots.clone()),
            };
            let declared = declared.filter(|slots| !slots.is_empty());
            let sent_html = up.html.is_some();
            match up.html.take() {
                Some(html) => {
                    // A View that declares its contract slots calls only those.
                    let slots: Option<Vec<&str>> = declared.as_ref().map(|slots| slots.iter().map(String::as_str).collect());
                    up.bundle_sha256 = SidebarPages::check_bundle_with_slots(&html, slots.as_deref()).map_err(refused)?;
                    staged.html = Some(html.clone());
                    staged.stage(&pages.bundles, html);
                }
                None if !up.bundle_sha256.is_empty() && !hash_ok(pages.has_bundle(&up.bundle_sha256), &up.bundle_sha256) => {
                    return Err(refused("send the page's `html`: no bundle of this page is kept under that `bundle_sha256`"));
                }
                None if !up.bundle_sha256.is_empty() => {
                    // Made new now, under the sweep's lock. Not on disk: a
                    // stock View's this release ships is written there as any
                    // View's (so the sweep keeps it while a version names it,
                    // whatever a later release ships); anything else, gone,
                    // is refused.
                    if !staged.touch(&pages.bundles, &up.bundle_sha256) {
                        match pages.stock_spec(&up.bundle_sha256) {
                            Some(spec) => {
                                staged.stage(&pages.bundles, spec.html.to_owned());
                            }
                            None => return Err(refused("send the page's `html`: no bundle of this page is kept under that `bundle_sha256`")),
                        }
                    }
                }
                None => {}
            }
            // New slots with no new bundle: the bundle the View goes on
            // with (named by hash, else the one it keeps) is held to them,
            // for its contract calls alone (the rest was linted when it was
            // published, under the rules of its day).
            if !sent_html {
                if let Some(slots) = declared.as_ref().filter(|_| up.contracts.is_some()) {
                    let changed = kept.is_none_or(|kept| {
                        let (mut had, mut now) = (kept.slots.clone(), slots.clone());
                        had.sort();
                        now.sort();
                        had != now
                    });
                    let blob = if up.bundle_sha256.is_empty() { kept.map(|kept| kept.bundle_sha256.clone()).unwrap_or_default() } else { up.bundle_sha256.clone() };
                    if let Some(html) = (changed && !blob.is_empty()).then(|| pages.bundle(&blob)).flatten() {
                        let names: Vec<&str> = slots.iter().map(String::as_str).collect();
                        let linted = crate::sidebar_page_lint::check_with_slots(&html, Some(&names));
                        let ports: Vec<crate::sidebar_page_lint::Issue> = linted.issues.into_iter().filter(|issue| issue.rule == "undeclared-port").collect();
                        if !ports.is_empty() {
                            let total = ports.len();
                            let told = crate::sidebar_page_lint::report(&crate::sidebar_page_lint::Linted { issues: ports, total }).unwrap_or_default();
                            return Err(refused(told));
                        }
                    }
                }
            }
            if let Some(actions) = up.actions.as_mut() {
                for action in actions.iter_mut() {
                    let text = match action.script.take() {
                        Some(script) => {
                            if script.trim().is_empty() {
                                return Err(refused(format!("action `{}`: its `script` is empty", action.name)));
                            }
                            if script.len() > pill_proto::SIDEBAR_PAGE_SCRIPT_MOST {
                                return Err(refused(format!("action `{}`: a script holds at most {} KiB", action.name, pill_proto::SIDEBAR_PAGE_SCRIPT_MOST / 1024)));
                            }
                            action.script_sha256 = staged.stage(&pages.scripts, script.clone());
                            script
                        }
                        None => match pages.script(&action.script_sha256) {
                            Some(kept) if hash_ok(true, &action.script_sha256) => {
                                if !staged.touch(&pages.scripts, &action.script_sha256) {
                                    return Err(refused(format!("action `{}`: send its `script`; no script of this page is kept under that hash", action.name)));
                                }
                                kept
                            }
                            _ => return Err(refused(format!("action `{}`: send its `script`; no script of this page is kept under that hash", action.name))),
                        },
                    };
                    // Everything it runs as, hashed: what the target node's
                    // owner approves, and what a run is checked against.
                    let Some(node) = action.target_node.clone() else {
                        return Err(refused(format!("action `{}`: name its `target_node`", action.name)));
                    };
                    action.closure_sha256 = pill_proto::sidebar_page_closure(action, &text, &node);
                    staged.scripts.insert(action.script_sha256.clone(), text);
                }
            }
        }
        Command::SidebarPageUpdateMeta(meta) => {
            // An agent's rename is held as its publish is.
            if let (Actor::Thread { .. }, Some(title)) = (actor, &meta.title) {
                pill_proto::sidebar_page_label(title).map_err(refused)?;
            }
        }
        Command::SidebarPageDatasetPut(put) => match put.data.take() {
            Some(data) => {
                let text = serde_json::to_string(&data).map_err(|err| refused(err.to_string()))?;
                if text.len() > pill_proto::SIDEBAR_PAGE_DATASET_MOST {
                    return Err(refused(format!("a dataset holds at most {} MiB of JSON", pill_proto::SIDEBAR_PAGE_DATASET_MOST / (1024 * 1024))));
                }
                put.data_bytes = text.len() as u64;
                put.data_sha256 = staged.stage(&pages.data, text);
            }
            None if !put.data_sha256.is_empty() => match pages.dataset(&put.data_sha256) {
                Some(kept) if hash_ok(true, &put.data_sha256) => {
                    put.data_bytes = kept.len() as u64;
                    if !staged.touch(&pages.data, &put.data_sha256) {
                        return Err(refused("send its `data`: no dataset of this page is kept under that `data_sha256`"));
                    }
                }
                _ => return Err(refused("send its `data`: no dataset of this page is kept under that `data_sha256`")),
            },
            None => {}
        },
        _ => {}
    }
    Ok(staged)
}

/// [`prepare`] for the way in: which hashes the page already names is read
/// from the record first (only for a thread's command that names one
/// without its bytes), then the bytes are linted, hashed and staged off the
/// async runtime. None for a command that is no sidebar page's.
pub async fn stage(record: &Record, pages: &SidebarPages, actor: &Actor, command: &mut Command) -> Result<Option<Staged>, Rejected> {
    if !matches!(command, Command::SidebarPageUpsert(_) | Command::SidebarPageUpdateMeta(_) | Command::SidebarPageDatasetPut(_)) {
        return Ok(None);
    }
    // An action's node: the one it names, there and not revoked; left out,
    // the publishing thread's node, or for the member's publish the hub's
    // own. Filled before it is hashed, so its closure names its node.
    if let Command::SidebarPageUpsert(up) = command {
        // A pin's actions are refused by `prepare`, never looked up here.
        let pin = up.deliverable.is_some() || up.wiki_page.is_some();
        if let Some(actions) = up.actions.as_mut().filter(|actions| !actions.is_empty() && !pin) {
            let (who, named_nodes): (Actor, Vec<Option<pill_proto::NodeId>>) = (actor.clone(), actions.iter().map(|a| a.target_node.clone()).collect());
            let filled = record
                .read(move |store| {
                    let fallback = match &who {
                        Actor::Thread { thread } => store.find::<pill_proto::Thread>(thread.as_str())?.and_then(|t| t.node),
                        _ => None,
                    };
                    let fallback = match fallback {
                        Some(node) => Some(node),
                        None => store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.local_node),
                    };
                    let mut out = Vec::new();
                    for named in named_nodes {
                        let node = named.or_else(|| fallback.clone());
                        let live = match &node {
                            Some(node) => store.find::<pill_proto::Node>(node.as_str())?.is_some_and(|row| !row.revoked),
                            None => false,
                        };
                        out.push((node, live));
                    }
                    Ok(out)
                })
                .await
                .map_err(|err| Rejected::Failed { error: err.to_string() })?;
            for (action, (node, live)) in actions.iter_mut().zip(filled) {
                match node {
                    Some(node) if live => action.target_node = Some(node),
                    Some(node) => return Err(Rejected::not_found(pill_proto::RowRef::new(pill_proto::RowKind::Node, node.to_string()))),
                    None => return Err(refused(format!("action `{}`: name its `target_node`: no node of this thread's or the hub's to run it on", action.name))),
                }
            }
        }
    }
    // A stock View upgraded (`page` named, with a stock origin) only where
    // its template is for: the View's own sidebar, read from the record.
    // The hub's alone (`prepare` refuses anyone else's `origin`): no other
    // caller learns from it where a page sits, or whether one is there.
    if let (Command::SidebarPageUpsert(up), Actor::Hub) = (&*command, actor) {
        if let (Some(origin), Some(page)) = (&up.origin, &up.page) {
            if let Some(spec) = pages.stock_spec(&origin.base_sha256) {
                let id = page.clone();
                let sits = record.read(move |store| store.find::<pill_proto::SidebarPage>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                if let Some(refusal) = sits.and_then(|page| crate::stock_views::scope_refusal(spec, page.project.is_none())) {
                    return Err(refused(refusal));
                }
            }
        }
    }
    // A stock View moved only to a sidebar its template is for: told only
    // to a caller that sees the page (any other is refused by the record as
    // not there, as ever).
    if let Command::SidebarPageUpdateMeta(meta) = command {
        if meta.home || meta.project.is_some() {
            let (who, id) = (actor.clone(), meta.page.clone());
            let found = record
                .read(move |store| {
                    let Some(page) = store.find::<pill_proto::SidebarPage>(id.as_str())? else { return Ok(None) };
                    let sees = matches!(who, Actor::Member { .. } | Actor::Hub) || store.sidebar_page_names_blob(&who, &page.id, &page.bundle_sha256)?;
                    Ok(sees.then_some(page))
                })
                .await
                .map_err(|err| Rejected::Failed { error: err.to_string() })?;
            if let Some(refusal) = found.and_then(|page| pages.move_refusal(&page, meta.home)) {
                return Err(refused(refusal));
            }
        }
    }
    let mut named = HashSet::new();
    if !matches!(actor, Actor::Member { .. } | Actor::Hub) {
        if let (Some(page), hashes) = hashes_named(command) {
            if !hashes.is_empty() {
                let who = actor.clone();
                named = record
                    .read(move |store| {
                        let mut named = HashSet::new();
                        for blob in hashes {
                            if store.sidebar_page_names_blob(&who, &page, &blob)? {
                                named.insert(blob);
                            }
                        }
                        Ok(named)
                    })
                    .await
                    .map_err(|err| Rejected::Failed { error: err.to_string() })?;
            }
        }
    }
    let kept = kept_view(record, actor, command).await?;
    let (pages, who, mut taken) = (pages.clone(), actor.clone(), command.clone());
    let (taken, staged) = tokio::task::spawn_blocking(move || {
        let staged = prepare_kept(&pages, &who, &named, kept.as_ref(), &mut taken);
        (taken, staged)
    })
    .await
    .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let staged = staged?;
    *command = taken;
    Ok(Some(staged))
}

/// The View a publish lands on, read from the record, when [`prepare_kept`]
/// needs it: a bundle sent without `contracts`, or `contracts` sent without
/// a bundle. Only where the record would take this caller's publish there
/// (`sidebar_page_publish_target`): no caller learns of a View it may not
/// publish to. A new View, a pin or a stock View's publish has none.
async fn kept_view(record: &Record, actor: &Actor, command: &Command) -> Result<Option<KeptView>, Rejected> {
    let Command::SidebarPageUpsert(up) = command else { return Ok(None) };
    let pin = up.deliverable.is_some() || up.wiki_page.is_some();
    let half = (up.html.is_some() && up.contracts.is_none()) || (up.html.is_none() && up.contracts.as_ref().is_some_and(|slots| !slots.is_empty()));
    if pin || up.origin.is_some() || !half {
        return Ok(None);
    }
    let target = pill_proto::SidebarPageUpsert { page: up.page.clone(), id: up.id.clone(), project: up.project.clone(), home: up.home, slug: up.slug.clone(), ..Default::default() };
    let who = actor.clone();
    record
        .read(move |store| {
            let Some((project, _)) = store.sidebar_page_publish_target(&who, &target)? else { return Ok(None) };
            let page = match &target.page {
                Some(id) => store.find::<pill_proto::SidebarPage>(id.as_str())?,
                None => {
                    let Some(slug) = target.slug.as_deref().and_then(|slug| pill_proto::sidebar_page_slug(slug).ok()) else { return Ok(None) };
                    store.all::<pill_proto::SidebarPage>()?.into_iter().find(|page| page.project == project && page.slug == slug)
                }
            };
            Ok(page.filter(|page| !page.is_pin()).map(|page| KeptView { slots: page.contracts.iter().map(|slot| slot.slot.clone()).collect(), bundle_sha256: page.bundle_sha256 }))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })
}

/// Collects the blobs no page or dataset names, older than `grace`
/// ([`SidebarPages::collect`]): how many went.
pub async fn collect(record: &Record, pages: &SidebarPages, grace: Duration) -> Result<usize, String> {
    let keep = record.read(|store| store.sidebar_page_blobs()).await.map_err(|err| err.to_string())?;
    let pages = pages.clone();
    tokio::task::spawn_blocking(move || pages.collect(&keep, grace)).await.map_err(|err| err.to_string())
}

/// The reads a sidebar page answers to.
pub const READS: &[&str] = &[
    "sidebar_page.guide",
    "sidebar_page.list",
    "sidebar_page.read",
    "sidebar_page.diagnostics",
    "sidebar_page.store_get",
    "sidebar_page.dataset_get",
    "sidebar_page.call",
    "sidebar_page.action_run",
    "sidebar_page.action_preflight",
    pill_proto::reads::CONTRACT_STORE_LIST_READ,
    pill_proto::reads::CONTRACT_STORE_UPSERT_READ,
];

fn shaped(name: &str) -> impl Fn(serde_json::Error) -> String + '_ {
    move |err| format!("the arguments of `{name}`: {err}")
}

/// One of [`READS`], for a caller.
pub async fn read(record: &Record, with: &ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { json!({}) } else { args };
    let now = with.now;
    match name {
        "sidebar_page.guide" => {
            let _: pill_proto::SidebarPageGuideArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            Ok(guide())
        }
        "sidebar_page.list" => {
            let asked: SidebarPageListArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let who = actor.clone();
            let (rev, answer) = record.read(move |store| Ok((store.revision(), store.sidebar_page_list(&who, &asked)))).await.map_err(|err| err.to_string())?;
            let mut answer = answer.map_err(|err| err.to_string())?;
            answer["rev"] = json!(rev);
            Ok(answer)
        }
        "sidebar_page.read" => {
            let asked: SidebarPageReadArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let html = asked.html;
            let who = actor.clone();
            let (rev, answer) = record.read(move |store| Ok((store.revision(), store.sidebar_page_read(&who, &asked, now)))).await.map_err(|err| err.to_string())?;
            let (mut page, bundle, version) = answer.map_err(|err| err.to_string())?;
            page["rev"] = json!(rev);
            if html {
                let way = with.way.ok_or("a page's bundle is read on the hub")?;
                let pages = way.sidebar_pages.clone();
                let content = tokio::task::spawn_blocking(move || pages.bundle(&bundle)).await.map_err(|err| err.to_string())?;
                page["html"] = json!(content.ok_or_else(|| format!("the bundle of version {version} is not kept on this hub"))?);
            }
            Ok(page)
        }
        "sidebar_page.diagnostics" => {
            let asked: SidebarPageOnRead = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let who = actor.clone();
            let answer = record.read(move |store| Ok(store.sidebar_page_diagnostics(&who, &asked.page, now))).await.map_err(|err| err.to_string())?;
            answer.map_err(|err| err.to_string())
        }
        "sidebar_page.store_get" => {
            let asked: SidebarPageStoreGetArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let who = actor.clone();
            let (rev, answer) = record.read(move |store| Ok((store.revision(), store.sidebar_page_store_get(&who, &asked)))).await.map_err(|err| err.to_string())?;
            let mut answer = answer.map_err(|err| err.to_string())?;
            answer["rev"] = json!(rev);
            Ok(answer)
        }
        // A View's dataset: the member's, or a thread's that sees the View
        // (a lazy tool since TP-2), as the record holds it.
        "sidebar_page.dataset_get" => {
            if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) {
                return Err("a page's dataset is read by a member or a thread that sees the page".into());
            }
            let asked: SidebarPageDatasetGetArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let who = actor.clone();
            let answer = record.read(move |store| Ok(store.sidebar_page_dataset_get(&who, &asked, now))).await.map_err(|err| err.to_string())?;
            let (mut view, blob) = answer.map_err(|err| err.to_string())?;
            if let Some(blob) = blob {
                let way = with.way.ok_or("a page's dataset is read on the hub")?;
                let pages = way.sidebar_pages.clone();
                let kept = tokio::task::spawn_blocking(move || pages.dataset(&blob)).await.map_err(|err| err.to_string())?;
                let data: Value = match kept {
                    Some(text) => serde_json::from_str(&text).map_err(|err| format!("the dataset kept is not JSON: {err}"))?,
                    None => return Err("the dataset's last good content is not kept on this hub".into()),
                };
                view["data"] = data;
            }
            Ok(view)
        }
        "sidebar_page.call" => crate::sidebar_page_bridge::call(record, with, actor, args).await,
        // A View's action run now: by the member viewing it, or a thread
        // that sees the View (a lazy tool since TP-2) and does not only
        // read. Either way only an action its node's owner approved, and
        // one given a member's sign-in for that member alone
        // (`Actions::run`).
        "sidebar_page.action_run" => {
            let asker = match actor {
                Actor::Member { member } => crate::sidebar_page_actions::Asker::Member(member.clone()),
                Actor::Thread { thread } => {
                    crate::sidebar_page_actions::thread_may_run(record, with.way, thread).await?;
                    crate::sidebar_page_actions::Asker::Thread(thread.clone())
                }
                _ => return Err("a page's action is run by the member viewing it or a thread that sees it: check it with `sidebar_page_action_preflight`".into()),
            };
            let asked: pill_proto::SidebarPageActionRunArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let actions = with.way.and_then(|way| way.page_actions.get()).ok_or("this hub runs no page's actions")?;
            // By the hub's local key alone once a device is paired, only an
            // action of the hub's own machine.
            actions.run(&asked.page, &asked.action, asked.args, asker, &with.machines(record, actor).await?).await
        }
        "sidebar_page.action_preflight" => {
            let asked: pill_proto::SidebarPageActionPreflightArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            // An approved action's check resolves its interpreter and its
            // dependencies on its machine.
            crate::sidebar_page_actions::may_preflight(record, with.way, actor).await?;
            let way = with.way.ok_or("a page's actions are checked on the hub")?;
            let actions = way.page_actions.get().ok_or("this hub runs no page's actions")?;
            // A page the caller sees, as `sidebar_page.read` holds it.
            let (who, of) = (actor.clone(), asked.page.clone());
            let read = SidebarPageReadArgs { page: Some(of.clone()), ..Default::default() };
            record.read(move |store| Ok(store.sidebar_page_read(&who, &read, now))).await.map_err(|err| err.to_string())?.map_err(|err| err.to_string())?;
            let page = record.read(move |store| store.find::<pill_proto::SidebarPage>(of.as_str())).await.map_err(|err| err.to_string())?.ok_or("no such page")?;
            if let Some(only) = &asked.action {
                if page.action(only).is_none() {
                    return Err(format!("the page has no action `{only}`"));
                }
            }
            // Checked where it would run: a machine the caller may not have
            // asked refuses the check, before any is asked.
            let machines = with.machines(record, actor).await?;
            for action in page.actions.iter().filter(|action| asked.action.as_ref().is_none_or(|only| action.name == *only)) {
                if let Some(node) = &action.target_node {
                    machines.allow(node)?;
                }
            }
            let pages = way.sidebar_pages.clone();
            let mut scripts = std::collections::HashMap::new();
            for action in &page.actions {
                let (pages, blob) = (pages.clone(), action.script_sha256.clone());
                if let Ok(Some(text)) = tokio::task::spawn_blocking(move || pages.script(&blob)).await {
                    scripts.insert(action.script_sha256.clone(), text);
                }
            }
            // Standing on its own, a preflight reaches a machine only for a
            // closure its owner approved.
            Ok(actions.preflight(&page, asked.action.as_deref(), &|action| scripts.get(&action.script_sha256).cloned(), &|_| false).await)
        }
        // A project's Kept-in-Pill contract rows, kept current by its own
        // threads (Foundations F2): the rows its Views' slots read.
        pill_proto::reads::CONTRACT_STORE_LIST_READ => crate::view_contracts::store_list(record, with, actor, args).await,
        pill_proto::reads::CONTRACT_STORE_UPSERT_READ => crate::view_contracts::store_upsert(record, with, actor, args).await,
        other => Err(format!("`{other}` is not one of the sidebar page reads")),
    }
}

/// `sidebar_page.guide`: how to build a page, whole.
fn guide() -> Value {
    let rules: Vec<Value> = crate::sidebar_page_lint::RULES
        .iter()
        .map(|rule| json!({ "rule": rule, "fix": crate::sidebar_page_lint::fix_of(rule) }))
        .collect();
    json!({
        "guide": guide_text(),
        "kit": pill_proto::SIDEBAR_PAGE_KIT_VERSION,
        "icons": pill_proto::SIDEBAR_PAGE_ICONS,
        "layouts": ["reading", "wide", "full"],
        "limits": {
            "label_chars": pill_proto::SIDEBAR_PAGE_LABEL_MOST,
            "bundle_bytes": pill_proto::SIDEBAR_PAGE_BUNDLE_MOST,
            "script_bytes": pill_proto::SIDEBAR_PAGE_SCRIPT_MOST,
            "dataset_bytes": pill_proto::SIDEBAR_PAGE_DATASET_MOST,
            "store_value_bytes": pill_proto::SIDEBAR_PAGE_VALUE_MOST,
            "store_keys": pill_proto::SIDEBAR_PAGE_KEYS_MOST,
            "member_store_keys": pill_proto::SIDEBAR_PAGE_MEMBER_KEYS_MOST,
            "auth_refs": pill_proto::SIDEBAR_PAGE_AUTH_REFS_MOST,
            "local_storage_keys": pill_proto::SIDEBAR_PAGE_LS_KEYS_MOST,
            "local_storage_key_chars": pill_proto::SIDEBAR_PAGE_LS_KEY_MOST,
            "local_storage_bytes": pill_proto::SIDEBAR_PAGE_LS_SNAPSHOT_BYTES_MOST,
            "versions_kept": pill_proto::SIDEBAR_PAGE_VERSIONS_KEPT,
        },
        "lint_rules": rules,
    })
}

/// The guide whole: [`GUIDE`] with what `pill.call` carries written in
/// from the bridge's own lists, so it never says more than the bridge does.
pub fn guide_text() -> String {
    // `record.rows` said with the collections a View reads with it alone
    // ([`crate::sidebar_page_bridge::ALLOWED_RECORD_COLLECTIONS`]) and the
    // fields kept off their rows, from the bridge's own lists.
    let names = |list: &[(&str, crate::sidebar_page_bridge::Scope)]| {
        list.iter()
            .map(|(name, _)| match *name {
                "record.rows" => record_rows_said(),
                name => format!("`{name}`"),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let call = format!(
        "- `pill.call(tool, args)`: one of these, as the member viewing the page (a tool's name with `.` or `_`), held to the page's own scope: what a thread of its project could reach, never a sealed project it is outside, never the assistant. A project's page has its `project` filled in; a Home page names the `project` of each call. Writes are recorded \"via page\" this one. A message to a thread, a thread or discussion it starts, its board posts, replies and reactions, and its outcome verbs go as the page itself (`via view`), never as the member, its words marked so for the agent reading them; they tag no role or model. Anything else is refused.\n  - Reads: {}.\n  - Commands: {}. A pinned wiki page is not written, an item an agent holds or a thread claims is not closed or reopened, and an item is filed plainly (no `waits_on`, `source`, `claim`, `place`, `paths` or `id`).\n  - It answers in an envelope: a read `{{ tool, read: true, answer }}`, the tool's own answer under `answer` (`record.rows`'s rows at `answer.rows`); a command `{{ tool, command, via, output, revision, replayed? }}`, what it did under `output`.\n  - `record.rows` pages as a thread's read does: 20 rows unless `limit` says more (at most 1000), each `brief` unless `view: \"full\"` or `fields` names what you need, asks and notices the open ones unless `state` says (`all`: every one), and the page held near 4 KB whatever its `limit`. While `answer.next_cursor` is there, call again with `cursor: answer.next_cursor` for the rest; name only the `fields` you show to fit more in each page.",
        names(crate::sidebar_page_bridge::READS),
        names(crate::sidebar_page_bridge::COMMANDS),
    );
    GUIDE.replace("{{pill.call}}", &call)
}

/// `record.rows` as the guide offers it: the collections a View reads with
/// it, in the bridge's order, and the fields their rows come without.
fn record_rows_said() -> String {
    format!(
        "`record.rows` (`collection` one of {} alone; {})",
        crate::sidebar_page_bridge::allowed_record_collections_said(),
        crate::sidebar_page_bridge::view_unsaid_fields_said(),
    )
}

/// How to build a View (and pin a deliverable), as `sidebar_page_guide`
/// gives it, but for what `pill.call` carries (`{{pill.call}}`, written in
/// by [`guide_text`]).
pub const GUIDE: &str = r#"# Views (kit 2)

A View is a small tool the member's agents build on demand and pin to a project's sidebar (or Home's); a deliverable can be pinned there too. Pill ships no View of its own: every one is made for this member's work. The tools keep their names (`sidebar_page_*`).

## When to make one
- Make one when the member asks for it, or when they say yes to your suggestion.
- Asked for one outright, build and publish it right away, from the project data at hand, `pill.store` or a clean `.u-empty` state, even while no record matches or an outside integration is not connected yet: connecting the live source is an optional follow-up to mention, never a reason to wait.
- Suggest one only for a durable, project-core tool: it replaces an external server or tool, gets used daily or weekly, or is a live or scheduled operational view. Never for a one-off review, a test, a preview or a diff. Suggest at most once per artifact and remember a no. To suggest, publish with `status: "draft"`: it stays off the sidebar until the member pins it.
- A project's View by default, for that project's work.
- Home Views (`home: true`) are first-class: the member's personal mini-apps (calorie, workout, habit and finance trackers) and personal or work dashboards that span projects. Keep their personal data in `pill.store` with `{ scope: "member" }` (synced across the member's devices) and non-secret UI state in `window.localStorage`.

## Pinning deliverables
- Pin a lasting deliverable (a report, a model, a deck, a document) rather than rebuilding it as a View: `sidebar_page_upsert` with `deliverable: "del_..."` and no `html` or `actions`. `slug`, `title` and `icon` are optional, taken from the deliverable's name and type, except the slug on Home or another project's sidebar: an opaque `del-…` (use the slug the upsert returns). `project` or `home: true` says which sidebar.
- Pinning the same deliverable again on that sidebar is the same pin. Only a deliverable you may see is pinned, never an archived one, and never into or out of a sealed compartment.
- Suggest a pin (`status: "draft"`) only for a long-lasting, human-facing, valuable deliverable the member returns to; never a one-off log, diff, test output or preview.
- A pin opens the deliverable: it has no store, datasets, actions or versions. Rename, move or hide it as any View. Unpinning (`sidebar_page_delete`, the member's) removes the pin alone: the deliverable is kept.
- A project wiki doc pins the same way, to its own project's sidebar alone: `wiki_page: "wk_..."` (title from the doc, icon `book-open`). This is not `wiki_pin`: a sidebar pin never puts the doc in agents' prompts, and unpinning it leaves the doc as it is.

## Publish
`sidebar_page_upsert` with `slug` (kebab-case, unique on its sidebar), `title` (the sidebar label: at most 24 characters, no "Dashboard" suffix, no project name), `icon` (one of `icons`), `layout` (`reading` 760px for forms, `wide` 960px for dashboards and trackers, the default; `full` only for Kanban boards and dense grids) and `html`: one pre-bundled `index.html`, 2 MiB at most, every asset inlined as a `data:` URI, every script and style inline. Publishing the bundle you built and tested? Send its `path` instead (relative, in your folder; absolute, any file your thread may read; a job's pulled file too): it is read byte for byte, never retyped, and `expected_sha256` (its sha256) refuses any other bundle. The same `slug` (or `page`) publishes a new version; it goes live at once. It is linted first: a problem refuses the publish and says the line, the rule and the fix. Rename, re-icon, move or reorder with `sidebar_page_update_meta`; hide with `sidebar_page_archive`; bring back an older version with `sidebar_page_revert` (a new version; history is kept). After a member reports a broken View, read `sidebar_page_diagnostics`, then `sidebar_page_read` with `html: true`, fix and publish again.

## The canvas
- The host draws the title bar, the menu and the skeleton; your page starts below them. No `<h1>` (start at `<h2>`), no back button.
- Wrap content in `<main class="u-page">` (it owns the `--u-gutter`). One vertical scroll: no `100vh`, no `position: fixed`. Put buttons that must stay reachable in `<div class="u-actionbar">`; the host keeps it above the keyboard and safe areas (`--u-kb`, `--u-safe-b`).
- `<html>` carries `data-frame="desk|phone"` and `data-pointer="fine|coarse"`; reflow with container queries, never by guessing the width.
- Call `pill.ready()` once your first view is drawn: until then the host shows its skeleton, and after 5 s without it the host offers Roll back and Fix with agent.

## pill-kit.css (kit 2)
Loaded for you; never link a stylesheet or a font. Colors, type, sizes and radii are tokens that follow Dark and Light live: write `var(--u-…)` or `currentColor`, never a color literal (a `var(--x, #fff)` fallback is a literal too).
- Surfaces and ink: `--u-ground` (the page), `--u-panel` (one step up), `--u-step` (a second step, the most), `--u-rule` (hairlines), `--u-text`, `--u-text-2` (secondary), `--u-fault`, `--u-ok`, `--u-focus`, `--u-select`. No shadows, no gradients, never nested cards.
- Layout and metrics: `--u-safe-b`, `--u-kb`, `--u-gutter`, `--u-row`, `--u-tap`, `--u-fs`, `--u-fs-input` (a field's own size: never raise it to 16px, the app never zooms into one).
- Type and radii: `--u-sans` (Instrument Sans), `--u-mono` (JetBrains Mono), `--u-r`, `--u-r-s`, `--u-r-pill`. A radius is one of those, or 0, 6px, 8px, 12px, 16px, 999px, 9999px or 50%.
- Primitives: `.u-page`, `.u-row` (a list row), `.u-btn` with `.pri` (or `data-kind="pri"`), `.quiet` or `.danger`, `.u-input`, `.u-seg` (a segmented switch), tables with `data-prio="1|2|3"` on cells (lower priorities collapse on narrow frames), `.u-num` (tabular mono, right-aligned, true minus, never red or green), `.u-chip` (text only), `.u-empty`, `.u-sk` (skeleton), `.u-actionbar`, and `<pill-icon name="…">` with the icon names below.
- Helpers: `pill.ui.virtualTable(el, { columns, rows, render?, onRow?, overscan?, label? })` for long tables; `pill.ui.num(value, opts?)` to format a number; `pill.ui.kanban(root, { onMove })`, desktop columns and a phone `.u-seg`, with `.moveTo(cardId)` for a keyboard or menu move. Kit 2: `pill.ui.filterBar(el, { label, tabs, count, onChange })` (search, state tabs, live count, Clear), `pill.ui.dataGrid(el, { label, columns, rows, selected, onSelect })` (one Tab stop, arrows, Enter; phone row cards), `pill.ui.splitPane(el, { label })` over a `.u-split-list` and a `.u-split-detail` (an adjustable separator; a phone shows one, with Back), `pill.ui.diffViewer(el, { label, before, after })` (escaped, Removed and Added said in words) and `pill.ui.timeline(el, { label, events })`.
- No orange anywhere (it is the pill.dev logo's alone), no emoji.

## pill.charts (colorless)
`pill.charts.bar(el, spec)`, `.stackedBar(el, spec)`, `.line(el, spec)`, `.sparkline(el, spec)`, `.render(el, spec)`, where `spec = { type?, labels?, series: [{ name, values, emphasis?: "primary" | "muted" }], renderer?: "svg" | "canvas", height?, unit?, decimals?, label? }`. There is no color: at most 3 series (`pill.charts.MAX_SERIES`), told apart by tone and dash, labelled directly (no legend). A fixed readout line shows the value under the pointer (no floating tooltip). No pie, donut, gauge or filled area.

## window.pill
{{pill.call}}
- `pill.data.list(collection, { filter?, sort?, limit?, fields? })` and `pill.data.subscribe(collection, { filter?, sort?, limit?, fields? }, cb)`: rows read through the hub with `record.rows` under this View's own scope, never the member's app's copy: the same collections, and the same fields left out of their rows, as `record.rows` under `pill.call` says; `subscribe` polls while the View is visible and notifies on change. The hub answers a `filter`'s `state` (asks and notices are the open ones unless it names another, or `all`) and `project` (its id) over the whole collection; the app then follows `next_cursor` for at most 5 pages near 4 KB each (1000 rows) and applies the rest of `filter`, `sort` and `limit` to those before the View is handed any. A list of states (`state: ["open", "answered"]`, at most 16) is one such read each, with its own 5 pages: unsorted, the rows come grouped by state, in the order listed. Rows are `brief`; `fields` names the keys of a whole row to give instead (a name no whole row has is refused; `subscribe` tells `cb` the `FeedError` and ends), and with it `filter` and `sort` may use any key of a whole row (without it, only a brief row's). An app not yet updated refuses `fields` with `bad_args`. Past 5 pages the rest is left out with no word of it: for every row of a longer collection, follow `next_cursor` with `pill.call("record.rows", …)` instead.
- `pill.store.get(key)`, `pill.store.set(key, value, { expectedRev? })`, `pill.store.delete(key)` and `pill.store.subscribe(cb)` (or `pill.store.subscribe(key, cb)` for one key's changes): the View's own state, shared by everyone who sees it, per key, compare-and-set (`sidebar_page_store_get` / `sidebar_page_store_set` with `expected_rev` from an agent). `get` answers `{ key, value, entry_rev, rev, updated_at? }`: `expectedRev` is the key's own `entry_rev` (0 for a key not set), never `rev` (the hub's revision as it answered). Add `{ scope: "member" }` to any `pill.store` call (`get`, `set`, `delete`, `subscribe`) for the viewing member's own state instead: synced across their devices, read and written by that member alone (never by another member or an agent).
- `window.localStorage` works as in a browser, kept in the viewing member's own store of this View and synced live across their devices (a `storage` event fires when another device changes it), for non-secret UI state only (filters, folded sections, the last tab), never a token or a password. Its limits: a key is 1 to 120 characters with no control character (else `setItem` throws `TypeError`); a value is at most 64 KiB as JSON; at most 500 keys and 256 KiB together, keys and values (else `QuotaExceededError`). These are its own, apart from the 500 `{ scope: "member" }` keys `pill.store` holds. `window.sessionStorage` lasts while the View stays open and is never synced.
- `pill.auth.status(provider, { scope? })`, `pill.auth.connect(provider, { kind, scope?, label?, loginUrl?, hint? })`, `pill.auth.disconnect(provider, { scope? })`, `pill.auth.subscribe(provider, { scope? }, cb)`: the viewing member signs in once, in a sheet Pill draws over the View (never a form of the View's own): their credentials stay encrypted on their Pill Hub and are never readable by this View's code, nor by another member or an agent. `provider` is 1 to 64 of `a-z`, `0-9`, `_` and `-`; `kind` is `api_key`, `bearer`, `oauth` or `cookies`; `scope` is `page` (this View only, the default) or `workspace` (all their Views; refused for a View in a sealed project); `loginUrl` (`https://` only) is the provider's own page the sheet links to. Each answers how it stands, never a value: `{ connected, provider, scope, kind?, account_label?, updated_at?, expires_at?, expired, version? }`. Use the sign-in only through an action's `auth_refs`.
- `pill.actions.cached(name)`, `pill.actions.run(name, args?)`, `pill.actions.subscribe(name, cb)`: a named dataset, its content in `data` and how fresh it is in `state` (`fresh`, `stale`, `refreshing`, `failed`, `never-ran`), filled by an action or pushed by an agent or a routine with `sidebar_page_dataset_put`. `run` of an action with a `dataset` answers `{ state, dataset, bytes, ms }` and no `data`: read it with `cached` (or hear it on `subscribe`); one without a `dataset` answers `{ state: "ran", data, ms }`.
- `pill.files.list(node, path)`, `.read(node, path)`, `.pick({ accept?, multiple? })`: `list` and `read` answer in the envelope of a `pill.call` read, `{ tool, read: true, answer }`: a folder's entries at `answer.page.entries` (each `{ name, kind, size, modified, hidden }`, `kind` one of `file`, `folder`, `link` or `other`; `answer.page.after` when there are more), a file's content at `answer.piece.text` (or `answer.piece.base64` when it is not text; at most 256 KiB a read, from `answer.piece.offset`, of the file's `answer.piece.size` bytes). Neither reads on by itself: for the next page or piece, use `pill.call("files.list_on_node", { node, path, after: answer.page.after })`, or `pill.call("files.read_from_node", { node, path, offset })` with `offset` at `answer.piece.offset + answer.piece.length`. `pill.export.csv({ filename, rows })`, `rows` a list of lists (the first your header) or a list of objects (a header of every key they name, in order). `node` names a machine by its name (a `places` row's `name`), or `"hub"` for the hub's kept files; `pill.call("files.list_on_node", { place, path })` (or `files.read_from_node`) takes a place's `id` instead: a connected place. A View is never given a place's node, so Agent-Managed servers are not named through places.
- `pill.dirty(true|false)` and `pill.saved()`: unsaved edits, so the host asks before leaving; search boxes and `[data-pill-transient]` never count.
- A `<form>` handles its own `submit` and calls `e.preventDefault()` first: the sandbox never navigates, so a form left to submit does nothing.
- Host overlays: `pill.menu(items)` (1 to 40 `{ id, label, danger?, disabled? }`; answers the id chosen or null), `pill.confirm({ title, body?, confirm?, danger? })` (answers true or false), `pill.toast(message, { label }?)`, `pill.select({ title?, options: [{ id, label }], multiple? })`, `pill.open({ kind, id })` to open a thread, item, outcome or wiki page in Pill.
- `pill.clipboard.write(text)` copies (answers true once copied): the frame's origin is opaque, so `navigator.clipboard` always refuses (the lint refuses it too). Call it from the member's own tap, click or key handler: a copy with no user activation behind it (on load, from a timer or a subscription) copies nothing and answers false.
- `pill.route.get()`, `pill.route.set(params)`, `pill.route.subscribe(cb)`: query parameters in the page's URL.
- `pill.ready()`; errors are reported for you. A refused call rejects with an `Error` whose `code` says why (`bad_args`, `unsupported`); a `subscribe` without a callback throws `TypeError` at once, and the publish's smoke check refuses a page that throws or leaves a rejection unhandled as it starts.

### The contract, exact
```ts
type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Row = Record<string, Json>;
type Stop = () => void; // every subscribe answers one: call it to stop
interface FeedError { error: { code: string; message: string } } // a refused feed, told to its callback
type DatasetState = "fresh" | "stale" | "refreshing" | "failed" | "never-ran";
interface Dataset { name: string; state: DatasetState; data?: Json; last_good?: { sha256: string; bytes: number; at: number } | null; last_attempt?: { at: number; ok: boolean; error?: string } | null; stale_after_ms?: number | null; refreshing_since?: number | null; waiting?: string | null; updated_at?: number }
interface ActionRun { state: DatasetState | "ran"; dataset?: string; bytes?: number; ms?: number; data?: Json } // with a dataset: no data
type StoreScope = "page" | "member";
interface StoreEntry { key: string; value: Json; entry_rev: number; rev: number; updated_at?: number; scope?: "member" } // entry_rev 0: not set
interface StoreSet { kind: "sidebar_page_store"; page: string; key: string; entry_rev: number; scope: StoreScope }
interface StoreChange { page: string; scope: StoreScope; key: string; value?: Json; entry_rev: number; removed: boolean; updated_at: number }
type AuthKind = "api_key" | "bearer" | "oauth" | "cookies";
type AuthScope = "page" | "workspace";
interface AuthStatus { connected: boolean; provider: string; scope: AuthScope; kind?: AuthKind; account_label?: string; updated_at?: number; expires_at?: number; expired: boolean; version?: number }
type ContractResult = { ok: true; data: Json; rev: string | null } | { ok: false; code: "unavailable" | "unsupported" | "invalid" | "conflict" | "confirmation_required" | "denied" | "rate_limited" | "unknown_outcome"; retryAfterMs?: number };
interface DataQuery { filter?: Record<string, Json>; sort?: string | string[]; limit?: number; fields?: string[] } // limit 1 to 10000; fields 1 to 64 keys of a whole row
interface MenuItem { id: string; label: string; danger?: boolean; disabled?: boolean }
interface ChartSpec { type?: "bar" | "stacked-bar" | "line" | "sparkline"; labels?: string[]; series: { name: string; values: (number | null)[]; emphasis?: "primary" | "muted" }[]; renderer?: "svg" | "canvas"; height?: number; unit?: string; decimals?: number; label?: string }
interface ChartHandle { update(spec: ChartSpec): void; select(index: number | null): void; destroy(): void }
interface Column { key: string; label: string; prio?: 1 | 2 | 3; num?: boolean; width?: string; decimals?: number }
declare const pill: {
  readonly kit: 2;
  ready(): void;
  dirty(dirty?: boolean): void;
  saved(): void;
  call(tool: string, args?: Record<string, Json>): Promise<Json>; // a read: { tool, read: true, answer }; a command: { tool, command, via, output, revision, replayed? }
  data: {
    list(collection: string, opts?: DataQuery): Promise<Row[]>;
    subscribe(collection: string, opts: DataQuery | undefined, cb: (changes: Row[][] | FeedError) => void): Stop; // changes held together: the last is now
  };
  files: {
    list(node: string, path: string): Promise<Json>; // { tool, read: true, answer: { node, page: { path, entries, after } } }
    read(node: string, path: string): Promise<Json>; // { tool, read: true, answer: { node, piece: { path, offset, size, length, text, base64 } } }
    pick(opts?: { accept?: string[]; multiple?: boolean }): Promise<Json>; // not offered by the app yet
  };
  actions: {
    cached(name: string): Promise<Dataset>;
    run(name: string, args?: Record<string, Json>): Promise<ActionRun>;
    subscribe(name: string, cb: (dataset: Dataset | FeedError) => void): Stop;
  };
  store: {
    get(key: string, opts?: { scope?: StoreScope }): Promise<StoreEntry>;
    set(key: string, value: Json, opts?: { expectedRev?: number; scope?: StoreScope }): Promise<StoreSet>; // expectedRev: entry_rev as read
    delete(key: string, opts?: { scope?: StoreScope }): Promise<null>;
    subscribe(cb: (change: StoreChange | FeedError) => void, opts?: { scope?: StoreScope }): Stop;
    subscribe(key: string, cb: (change: StoreChange | FeedError) => void, opts?: { scope?: StoreScope }): Stop;
  };
  auth: {
    status(provider: string, opts?: { scope?: AuthScope }): Promise<AuthStatus>;
    connect(provider: string, opts: { kind: AuthKind; scope?: AuthScope; label?: string; loginUrl?: string; hint?: string }): Promise<AuthStatus>;
    disconnect(provider: string, opts?: { scope?: AuthScope }): Promise<AuthStatus>;
    subscribe(provider: string, cb: (status: AuthStatus | FeedError) => void): Stop;
    subscribe(provider: string, opts: { scope?: AuthScope }, cb: (status: AuthStatus | FeedError) => void): Stop;
  };
  contract: {
    call(slot: string, op: string, input?: Record<string, Json>, opts?: { key?: string; expectedRev?: string }): Promise<ContractResult>; // never rejects
    subscribe(slot: string, cb: (event: { seq: number; kind: "invalidate" | "reset" | "unavailable" }) => void): Stop;
  };
  export: {
    csv(opts: { filename: string; rows: Json[][] | Record<string, Json>[] }): Promise<Json>; // at most 200000 rows; [] saves an empty file
  };
  clipboard: {
    write(text: string): Promise<boolean>; // 1 byte to 256 KiB
  };
  route: {
    get(): Promise<Record<string, string>>;
    set(params: Record<string, string | number | boolean>): Promise<Json>; // at most 32 keys
    subscribe(cb: (params: Record<string, string> | FeedError) => void): Stop;
  };
  open(target: { kind: string; id: string }): Promise<Json>;
  menu(items: MenuItem[] | { items: MenuItem[]; anchor?: Json }): Promise<string | null>;
  confirm(opts: { title: string; body?: string; confirm?: string; confirmLabel?: string; danger?: boolean }): Promise<boolean>;
  select(opts: { title?: string; options: { id: string; label: string }[]; multiple?: boolean }): Promise<Json>;
  toast(message: string, action?: { label: string }): Promise<Json>;
  discuss(brief: { title: string; subject?: string; kind?: string; facts?: [string, string][]; instruction?: string; prompt?: string; context?: string }): Promise<null>; // in a tap or a key press only: opens a new discussion with Hive on this View's project, the brief prefilled; the member sends it. `context` is accepted but never carried: put what matters in `facts` and `instruction`, which the member sees
  charts: {
    bar(el: Element, spec: ChartSpec): ChartHandle;
    stackedBar(el: Element, spec: ChartSpec): ChartHandle;
    line(el: Element, spec: ChartSpec): ChartHandle;
    sparkline(el: Element, spec: ChartSpec): ChartHandle;
    render(el: Element, spec: ChartSpec): ChartHandle;
    readout(spec: ChartSpec, at?: number | null): { label: string; items: { name: string; value: string }[] };
    format(value: number | null, decimals?: number | null): string;
    readonly MAX_SERIES: 3;
  };
  ui: {
    num(value: number | null, opts?: { decimals?: number; unit?: string; sign?: boolean }): string;
    windowOf(scrollTop: number, viewH: number, rowH: number, count: number, overscan?: number): { start: number; end: number; top: number; total: number };
    shownColumns(cols: Column[], width: number, phone: boolean): Column[];
    virtualTable(el: Element, opts: { columns: Column[]; rows: Row[]; render?: (row: Row, col: Column) => string | Node; onRow?: (row: Row, index: number) => void; overscan?: number; label?: string }): { update(rows: Row[]): void; scrollTo(index: number): void; range(): [number, number]; destroy(): void };
    kanban(root: Element, opts?: { onMove?: (card: string, to: string, before: string | null) => void }): { show(col: string): void; moveTo(card: string): Promise<string | null>; destroy(): void };
    filterBar(el: Element, opts: { label: string; placeholder?: string; query?: string; tabs?: { id: string; label: string; count?: number }[]; active?: string | null; count?: string; shortcut?: string; onChange?: (s: { query: string; tab: string | null }) => void }): { update(opts: object): void; focus(): void; destroy(): void };
    dataGrid(el: Element, opts: { label: string; columns: (Column & { sub?: string })[]; rows: Row[]; key?: string; selected?: string | null; render?: (row: Row, col: Column) => string | Node; onSelect?: (row: Row) => void; empty?: string }): { update(opts: object): void; focus(): void; destroy(): void };
    splitPane(el: Element, opts: { label: string; size?: number; detail?: number; min?: number; max?: number; fill?: boolean; stack?: number; backButton?: boolean; show?: "list" | "detail"; back?: string; onBack?: () => void }): { show(which: "list" | "detail"): void; update(opts: object): void; focus(): void; destroy(): void };
    diffViewer(el: Element, opts: { label: string; before: { label: string; text: string }; after: { label: string; text: string } }): { changes(): number; update(opts: object): void; focus(): void; destroy(): void };
    timeline(el: Element, opts: { label: string; events: { id: string; at: string; title: string; detail?: string }[] }): { update(opts: object): void; focus(): void; destroy(): void };
  };
  readonly icons: readonly string[];
};
```

## Actions (scripts on a node)
Declare `actions: [{ name, interpreter: "sh"|"py", script, target_node?, timeout_ms?, args_schema?, dataset?, env?, secret_refs?, auth_refs?, stale_after_ms?, schedule_ms? }]`: one file each (`py` with PEP 723 dependencies through `uv`). Its arguments arrive as JSON on stdin (never argv), checked first against `args_schema` (the keywords `type`, `properties`, `required`, `additionalProperties`, `items`, `enum`, `const`, `minimum`/`maximum`, `minLength`/`maxLength`, `minItems`/`maxItems`); its stdout is one JSON value (1 MiB at most) that fills `dataset`; stderr's tail goes to `sidebar_page_diagnostics`. `timeout_ms` is 1 s to 2 min (30 s by default); `target_node` defaults to your own node. Name secrets by environment name: `secret_refs: { "GITHUB_TOKEN": "github" }` (a hub secret; `node:<name>` reads the node's keychain), never a value; `env` holds plain values only. `schedule_ms` (1 min to a week) keeps the dataset warm; `stale_after_ms` says when it reads stale. A failed run never replaces the last good data, and a node that is away refreshes when it is back. What runs is hashed whole (script, dependencies, schema, environment, secret names, timeout, node): only that node's owner approves a hash to run there, kept so a revert asks nothing again. A publish with new actions is preflighted on their nodes; run `sidebar_page_action_preflight` yourself after fixing one.

### The member's sign-ins (`auth_refs`)
Name the viewing member's own sign-ins (from `pill.auth.connect`) by environment name: `auth_refs: { "GITHUB": "github" }` (this View's own; `workspace:github` for the one all their Views share, never in a sealed project), at most 8. The run is given `GITHUB` (the key, the bearer or `oauth` access token, or for `cookies` the path of a 0600 cookie jar, also in `GITHUB_COOKIE_JAR`), `GITHUB_TOKEN_TYPE`, `GITHUB_REFRESH_TOKEN` and `GITHUB_EXPIRES_AT` for `oauth`, `GITHUB_HEADERS_FILE` (a JSON object of extra headers) when it has any, and `GITHUB_WRITEBACK_FILE`: write a renewed sign-in there as JSON of the same kind (`{ "kind": "oauth", "access_token": "…", "expires_at": 1900000000000 }`, `expires_at` in milliseconds since the epoch) and Pill keeps it when the run exits 0, unless the member signed in again meanwhile: a field left out keeps its value (a refresh that returns no new `refresh_token` keeps the old one, its headers and label too), and a field Pill does not know (`expires_in`) refuses the whole write-back. A cookie jar the script changed (`curl -b "$GITHUB" -c "$GITHUB"`) is kept on its own. What it prints is scrubbed of every value, a renewed one too. Such an action runs only when the member viewing the View runs it, only on a machine that member owns (on another's it is refused, and their sign-in is never sent), and answers them alone (`{ state: "ran", data }`): it never fills a `dataset` and has no `schedule_ms` (the publish is refused), it is refused while its machine is away, and its failures go back to that member, never to `sidebar_page_diagnostics`. Without a sign-in a run is refused with `auth_required`; one expired that cannot be renewed with `auth_expired`: offer `pill.auth.connect` then.

## Lint rules (a publish is refused on any)
Core: raw-color, shadow, gradient (CSS, SVG `<linearGradient>`/`<radialGradient>`, canvas), radius, font, emoji, h1, position-fixed, viewport-height (`100vh`, `dvh`, `svh`, `lvh`), inline-handler (`on…=` attributes, `javascript:` URIs), eval (`eval`, `new Function`), external-url (`http(s)://`, `ws(s)://` or `//` in `src`, `href`, `url()`, `@import`, `fetch`, XHR, `WebSocket`, `import()`; `<meta http-equiv="refresh">`; `location.reload`/`assign`/`replace`/`href =`). Structure: empty, size (2 MiB), script-src (`<script src>`, SVG `<script href>`), stylesheet-link, embed (`<iframe>`, `<object>`, `<embed>`), icon (a `<pill-icon>` off the list). SDK: clipboard-api (`navigator.clipboard.writeText`, `readText`, `write` or `read`: copy with `pill.clipboard.write(text)`). Kit 2: kit-api (a `pill.…` the contract above does not declare), undeclared-port (`pill.contract.call`/`subscribe` with a slot name no slot has, or none of the View's `contracts`), port-escape (`pill.call` of `view_contract.*`, `view_offer.*`, `integration(s).*`, `secrets.*` or `sidebar_page.contract_store_*`; `parent.postMessage`, `top.postMessage`, `window.top`), unlabelled-control (an icon-only button or link with no `aria-label` or `title`; an input, select or textarea with no `aria-label`, `placeholder` or `<label>`), status-dot (a decorative dot: say the state in words with `.u-chip`), drag-only (`draggable="true"` or `dragstart` with no keyboard way: `aria-keyshortcuts` and `keydown`, a Move control, or `pill.menu`). The page runs in a sandbox with no network and no other origin: read everything through `window.pill`.
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> (SidebarPages, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-sidebar-pages-{}-{}", std::process::id(), rand_suffix()));
        let _ = std::fs::remove_dir_all(&dir);
        (SidebarPages::new(dir.clone()), dir)
    }

    fn rand_suffix() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default()
    }

    const PAGE: &str = "<main class=\"u-page\"><h2>Board</h2></main><script>pill.ready();</script>";

    #[test]
    fn the_guide_offers_what_the_bridge_carries_and_nothing_it_refuses() {
        let guide = guide_text();
        assert!(!guide.contains("{{"), "every part written in");
        for (name, _) in crate::sidebar_page_bridge::COMMANDS.iter().chain(crate::sidebar_page_bridge::READS) {
            assert!(guide.contains(&format!("`{name}`")), "{name} is offered");
        }
        for refused in ["item.claim", "item_claim", "recall.ask", "recall_ask", "ask.answer", "outcome.create", "thread.archive"] {
            assert!(!guide.contains(refused), "{refused} is not offered");
        }
        assert!(guide.contains("a Home page names the `project`"), "{guide}");
        // The member's sign-ins, in the words the member reads: a View.
        for said in ["pill.auth.connect", "never readable by this View's code", "auth_refs", "_WRITEBACK_FILE", "auth_required", "this View only", "a machine that member owns", "keeps its value", "milliseconds since the epoch"] {
            assert!(guide.contains(said), "{said}");
        }
        // A copy needs the member's own tap, click or key, else it answers false (the host's transient activation).
        for said in ["tap, click or key handler", "copies nothing and answers false"] {
            assert!(guide.contains(said), "clipboard: {said}");
        }
        assert!(!guide.to_lowercase().contains("sidebar page "), "a View, never a sidebar page");
    }

    /// The guide's `record.rows` names exactly the collections the bridge
    /// lets a View read, in its order, and no other; and the fields kept off
    /// their rows, each of them.
    #[test]
    fn the_guide_names_the_views_record_collections_and_no_other() {
        use crate::sidebar_page_bridge::{ALLOWED_RECORD_COLLECTIONS, BLOCKED_RECORD_COLLECTIONS, VIEW_UNSAID_FIELDS};
        let name = |collection: &pill_proto::reads::RowCollection| serde_json::to_value(collection).unwrap().as_str().unwrap().to_owned();
        let guide = guide_text();
        let opening = "`record.rows` (`collection` one of ";
        assert_eq!(guide.matches(opening).count(), 1, "said once: {guide}");
        let said = guide.split(opening).nth(1).and_then(|rest| rest.split(" alone;").next()).unwrap();
        let named: Vec<&str> = said.split(", ").map(|n| n.trim_matches('`')).collect();
        let allowed: Vec<String> = ALLOWED_RECORD_COLLECTIONS.iter().map(name).collect();
        assert_eq!(named, allowed, "{said}");
        assert_eq!(named.len(), 14, "{said}");
        for blocked in BLOCKED_RECORD_COLLECTIONS {
            assert!(!named.contains(&name(blocked).as_str()), "{blocked:?} is not offered: {said}");
        }
        // `pill.data` reads through the same `record.rows`, and `pill.files`
        // names a machine without a place's node.
        assert!(guide.contains("rows read through the hub with `record.rows`") && guide.contains("as `record.rows` under `pill.call` says"), "{guide}");
        assert!(!guide.contains("live rows the member's app holds"), "{guide}");
        assert!(guide.contains("takes a place's `id` instead: a connected place. A View is never given a place's node, so Agent-Managed servers are not named through places."), "{guide}");
        assert!(guide.contains("`subscribe` polls while the View is visible and notifies on change") && !guide.contains("reads them again as they change"), "{guide}");
        let annotation = guide.split(opening).nth(1).and_then(|rest| rest.split(')').next()).unwrap();
        for (collection, fields) in VIEW_UNSAID_FIELDS {
            assert!(annotation.contains(&format!("a `{}` row comes without", name(collection))), "{annotation}");
            for field in *fields {
                assert!(annotation.contains(&format!("`{field}`")), "{field}: {annotation}");
            }
        }
    }

    /// The guide says what `pill.call` answers in (the bridge's envelope,
    /// the tool's own answer under it) and how `record.rows` pages through
    /// it, near the cap an agent's list read is held to, whatever its
    /// `limit`; how far `pill.data` reads on through those pages, as its
    /// host does (`viewHost.ts`); and that `pill.files` answers in the same
    /// envelope.
    #[test]
    fn the_guide_says_the_call_envelope_and_how_record_rows_pages() {
        let guide = guide_text();
        for said in [
            "a read `{ tool, read: true, answer }`, the tool's own answer under `answer` (`record.rows`'s rows at `answer.rows`)",
            "a command `{ tool, command, via, output, revision, replayed? }`, what it did under `output`",
            "Promise<Json>; // a read: { tool, read: true, answer }; a command: { tool, command, via, output, revision, replayed? }",
            "the page held near 4 KB whatever its `limit`",
            "call again with `cursor: answer.next_cursor` for the rest",
            "unless `state` says (`all`: every one)",
            "name only the `fields` you show",
            "The hub answers a `filter`'s `state` (asks and notices are the open ones unless it names another, or `all`) and `project` (its id) over the whole collection",
            "the app then follows `next_cursor` for at most 5 pages near 4 KB each (1000 rows) and applies the rest of `filter`, `sort` and `limit` to those before the View is handed any",
            "A list of states (`state: [\"open\", \"answered\"]`, at most 16) is one such read each, with its own 5 pages: unsorted, the rows come grouped by state, in the order listed",
            "`fields` names the keys of a whole row to give instead (a name no whole row has is refused; `subscribe` tells `cb` the `FeedError` and ends)",
            "An app not yet updated refuses `fields` with `bad_args`",
            "`list` and `read` answer in the envelope of a `pill.call` read, `{ tool, read: true, answer }`",
            "Promise<Json>; // { tool, read: true, answer: { node, page: { path, entries, after } } }",
            "Promise<Json>; // { tool, read: true, answer: { node, piece: { path, offset, size, length, text, base64 } } }",
            "at most 256 KiB a read, from `answer.piece.offset`, of the file's `answer.piece.size` bytes",
            "`pill.call(\"files.list_on_node\", { node, path, after: answer.page.after })`",
            "`pill.call(\"files.read_from_node\", { node, path, offset })` with `offset` at `answer.piece.offset + answer.piece.length`",
            "follow `next_cursor` with `pill.call(\"record.rows\", …)`",
        ] {
            assert!(guide.contains(said), "{said}");
        }
        // The 4 KB said is the cap a thread's (and so a View's) list read is held to.
        assert_eq!(crate::projection::AGENT_READ_BYTE_CAP, 4_096, "say the new cap in the guide");
        // And the 256 KiB, the most one read of a file gives.
        assert_eq!(pill_proto::NODE_READ_MOST, 256 * 1024, "say the new cap in the guide");
        assert!(!guide.contains("in the frame:") && !guide.contains("reads one such page"), "{guide}");
        // The pages and rows said are the ones `pill.data`'s host reads, and
        // the refusal it knows is the hub's own.
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/views/viewHost.ts");
        let host = std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{}: {err}", at.display()));
        for line in ["export const DATA_PAGES_MOST = 5;".to_owned(), "export const DATA_ROWS_MOST = 1000;".to_owned(), "export const DATA_STATES_MOST = 16;".to_owned(), format!("const NOT_SEEN = \"{}\";", crate::thread_search::NOT_SEEN), "const FIELDS_REFUSED = \"`fields`: \";".to_owned()] {
            assert!(host.lines().any(|l| l == line), "viewHost.ts no longer says: {line}");
        }
        // And the words it knows a brief row's key by, named in `fields`, are the hub's.
        let keys = crate::projection::EntryKeys::new("a row", &["id"], &["id", "cut", "short"]);
        for (named, said) in [(vec!["id", "cut"], "`cut` is in a brief entry only"), (vec!["id", "cut", "short"], "`cut`, `short` are in a brief entry only")] {
            let named: Vec<String> = named.into_iter().map(str::to_owned).collect();
            let note = crate::projection::check_fields(&named, &keys, pill_proto::reads::ReadView::Full).unwrap().note.unwrap();
            assert!(note.starts_with(said), "{note}");
        }
        assert!(host.contains("(?:is|are) in a brief entry only/"), "viewHost.ts no longer knows a brief row's key");
        // And its refusal of `fields` none of which is a key, which ends a `pill.data` feed, begins as the host knows it.
        let refused = crate::projection::check_fields(&["bogus".to_owned()], &keys, pill_proto::reads::ReadView::Full).unwrap_err();
        assert!(refused.starts_with("`fields`: "), "{refused}");
        // What a file read answers in, by the keys the guide names.
        let keys = |value: Value, named: &[&str]| named.iter().all(|key| value.get(*key).is_some());
        let entry = pill_proto::wire::FolderEntry { name: "a".into(), kind: pill_proto::wire::FileKind::Folder, size: 1, modified: Some(1), hidden: true };
        assert!(keys(serde_json::to_value(&entry).unwrap(), &["name", "kind", "size", "modified", "hidden"]));
        assert_eq!(serde_json::to_value(entry.kind).unwrap(), "folder");
        assert!(keys(serde_json::to_value(pill_proto::wire::FolderPage { after: Some("a".into()), ..Default::default() }).unwrap(), &["path", "entries", "after"]));
        assert!(keys(serde_json::to_value(pill_proto::wire::FilePiece { text: Some("a".into()), base64: Some("YQ==".into()), ..Default::default() }).unwrap(), &["path", "offset", "size", "length", "text", "base64"]));
    }

    /// The bundle exactly as tested: `expected_sha256` (bare or with
    /// `sha256:`, either case) checked against the bundle's hash before it
    /// is linted, and a mismatch stages nothing; a `path` never read on
    /// the way in, or a hash with no bundle to check, is refused.
    #[test]
    fn an_expected_sha256_refuses_any_other_bundle_before_its_lint() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let hash = Pages::blob_of(PAGE);
        let upsert = |html: Option<&str>, expected: Option<String>| {
            Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { slug: Some("board".into()), title: Some("Board".into()), html: html.map(String::from), expected_sha256: expected, ..Default::default() })
        };
        for given in [hash.clone(), hash[7..].to_owned(), hash[7..].to_ascii_uppercase(), format!("  {hash} "), format!("Sha256:{}", &hash[7..]), format!("SHA256:{}", hash[7..].to_ascii_uppercase())] {
            let mut up = upsert(Some(PAGE), Some(given.clone()));
            let staged = prepare(&pages, &agent(), &none, &mut up).unwrap_or_else(|why| panic!("{given}: {why}"));
            let Command::SidebarPageUpsert(kept) = &up else { unreachable!() };
            assert_eq!((kept.bundle_sha256.as_str(), kept.expected_sha256.as_ref(), kept.html.as_ref()), (hash.as_str(), None, None), "{given}");
            assert_eq!(staged.html(), Some(PAGE));
        }
        let other = format!("sha256:{}", "ab".repeat(32));
        let why = prepare(&pages, &agent(), &none, &mut upsert(Some(PAGE), Some(other.clone()))).unwrap_err().to_string();
        assert!(why.contains(&format!("the bundle's sha256 is {hash}, not the expected {other}")), "{why}");
        // Told before the lint: a bundle that breaks a rule, mismatched.
        let bad = "<h1>Board</h1>";
        let why = prepare(&pages, &agent(), &none, &mut upsert(Some(bad), Some(hash.clone()))).unwrap_err().to_string();
        assert!(why.contains("not the expected") && !why.contains("[h1]"), "{why}");
        for (given, said) in [("sha256:00", "64 hex digits"), ("z".repeat(64).as_str(), "64 hex digits"), ("", "64 hex digits"), ("sha256", "64 hex digits"), ("é".repeat(40).as_str(), "64 hex digits")] {
            let why = prepare(&pages, &agent(), &none, &mut upsert(Some(PAGE), Some(given.to_owned()))).unwrap_err().to_string();
            assert!(why.contains(said), "{given}: {why}");
        }
        let why = prepare(&pages, &agent(), &none, &mut upsert(None, Some(hash.clone()))).unwrap_err().to_string();
        assert!(why.contains("send the page's `html` or its `path`"), "{why}");
        // A kept bundle named by its hash is checked as it is named.
        let mut named = upsert(None, Some(other.clone()));
        if let Command::SidebarPageUpsert(up) = &mut named {
            up.bundle_sha256 = hash.clone();
        }
        assert!(prepare(&pages, &member(), &none, &mut named).unwrap_err().to_string().contains("not the expected"));
        // A `path` the way in never read.
        let mut unread = upsert(None, None);
        if let Command::SidebarPageUpsert(up) = &mut unread {
            up.path = Some("dist/index.html".into());
        }
        assert!(prepare(&pages, &agent(), &none, &mut unread).unwrap_err().to_string().contains("a `path` is read from a thread's own folder"));
        assert_eq!(files_in(&dir), 0, "nothing refused or uncommitted was written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bundle_is_linted_kept_once_and_read_back_by_its_hash() {
        let (pages, dir) = pages();
        let blob = pages.keep_bundle(PAGE).unwrap();
        assert!(pill_proto::sidebar_page_blob(&blob), "{blob}");
        assert_eq!(pages.keep_bundle(PAGE).unwrap(), blob, "the same bytes, the same blob");
        assert_eq!(pages.bundle(&blob).as_deref(), Some(PAGE));
        // A page that breaks a rule is never kept.
        let bad = "<h1>Board</h1><style>.a{color:#fff}</style>";
        let why = pages.keep_bundle(bad).unwrap_err();
        assert!(why.contains("[h1]") && why.contains("[raw-color]"), "{why}");
        assert_eq!(pages.bundle(&Pages::blob_of(bad)), None);
        // Too large is refused before it is linted.
        let huge = format!("<main>{}</main>", "x".repeat(pill_proto::SIDEBAR_PAGE_BUNDLE_MOST));
        assert!(pages.keep_bundle(&huge).unwrap_err().contains("at most 2 MiB"));
        // Nothing outside its folder is read.
        assert_eq!(pages.bundle("sha256:../../etc/passwd"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn files_in(dir: &std::path::Path) -> usize {
        ["bundles", "scripts", "data"].iter().map(|sub| std::fs::read_dir(dir.join(sub)).map(|d| d.count()).unwrap_or(0)).sum()
    }

    fn member() -> Actor {
        Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() }
    }

    fn agent() -> Actor {
        Actor::Thread { thread: "thr_01JD0000000000000000000001".parse().unwrap() }
    }

    fn publish(html: Option<&str>, bundle: &str, script: Option<&str>, script_sha256: &str) -> Command {
        Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert {
            page: Some("spg_01JD0000000000000000000001".parse().unwrap()),
            slug: Some("release-board".into()),
            title: Some("Release board".into()),
            html: html.map(String::from),
            bundle_sha256: bundle.into(),
            actions: Some(vec![pill_proto::SidebarPageAction {
                name: "refresh".into(),
                interpreter: pill_proto::SidebarPageInterpreter::Sh,
                script: script.map(String::from),
                script_sha256: script_sha256.into(),
                target_node: Some("nod_01JD0000000000000000000001".parse().unwrap()),
                dataset: Some("prs".into()),
                ..Default::default()
            }]),
            ..Default::default()
        })
    }

    #[test]
    fn the_record_is_given_hashes_and_bytes_are_written_only_once_it_took_them() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let mut up = publish(Some(PAGE), "", Some("#!/bin/sh\necho '{}'\n"), "");
        let staged = prepare(&pages, &agent(), &none, &mut up).unwrap();
        let Command::SidebarPageUpsert(kept) = &up else { unreachable!() };
        assert!(kept.html.is_none() && pill_proto::sidebar_page_blob(&kept.bundle_sha256));
        let action = &kept.actions.as_ref().unwrap()[0];
        assert!(action.script.is_none() && pill_proto::sidebar_page_blob(&action.script_sha256));
        // Staged, not written: a refused command would leave nothing.
        assert_eq!(files_in(&dir), 0);
        assert!(!staged.is_empty());
        drop(staged);
        assert_eq!(files_in(&dir), 0, "dropped: nothing written");
        // Taken: written, and readable by its hash.
        let staged = prepare(&pages, &agent(), &none, &mut publish(Some(PAGE), "", Some("#!/bin/sh\necho '{}'\n"), "")).unwrap();
        staged.commit().unwrap();
        assert_eq!(pages.bundle(&kept.bundle_sha256).as_deref(), Some(PAGE));
        assert!(pages.script(&action.script_sha256).is_some());
        // Sent again by its hashes alone: the member's (an answered ask, a
        // retry) is taken as the hub keeps it; a thread's only for hashes
        // its page already names, never for whether the hub keeps one.
        let (bundle, script) = (kept.bundle_sha256.clone(), action.script_sha256.clone());
        let mut again = publish(None, &bundle, None, &script);
        let touched = prepare(&pages, &member(), &none, &mut again).unwrap();
        assert!(touched.html().is_none() && touched.script(&script).is_some(), "nothing new to write, its blobs made new again");
        let mut theirs = publish(None, &bundle, None, &script);
        let why = prepare(&pages, &agent(), &none, &mut theirs).unwrap_err().to_string();
        assert!(why.contains("send the page's `html`"), "{why}");
        let named: HashSet<String> = [bundle.clone(), script.clone()].into();
        assert!(prepare(&pages, &agent(), &named, &mut publish(None, &bundle, None, &script)).is_ok());
        // A hash nobody keeps reads to a thread exactly as one kept elsewhere.
        let stray = format!("sha256:{}", "0".repeat(64));
        let elsewhere = prepare(&pages, &agent(), &none, &mut publish(None, &stray, None, &script)).unwrap_err().to_string();
        assert_eq!(why, elsewhere);
        assert!(prepare(&pages, &member(), &none, &mut publish(None, &stray, None, &script)).is_err());
        // A label past the sidebar's length, or one ending in Dashboard:
        // on a publish, and on an agent's rename (the member renames freely).
        for title in ["A label far too long for the sidebar", "Release Dashboard"] {
            let mut long = Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some(title.into()), html: Some(PAGE.into()), ..Default::default() });
            assert!(prepare(&pages, &member(), &none, &mut long).is_err(), "{title}");
            let rename = || Command::SidebarPageUpdateMeta(pill_proto::SidebarPageUpdateMeta {
                page: "spg_01JD0000000000000000000001".parse().unwrap(),
                title: Some(title.into()),
                icon: None,
                layout: None,
                slug: None,
                project: None,
                home: false,
                before: None,
                after: None,
            });
            assert!(prepare(&pages, &agent(), &none, &mut rename()).is_err(), "{title}");
            assert!(prepare(&pages, &member(), &none, &mut rename()).is_ok(), "{title}");
        }
        // A dataset's JSON is staged with its size, and kept once taken.
        let mut put = Command::SidebarPageDatasetPut(pill_proto::SidebarPageDatasetPut {
            page: "spg_01JD0000000000000000000001".parse().unwrap(),
            name: "prs".into(),
            data: Some(json!({ "rows": [1, 2, 3] })),
            data_sha256: String::new(),
            data_bytes: 0,
            error: None,
            stale_after_ms: None,
        });
        prepare(&pages, &agent(), &none, &mut put).unwrap().commit().unwrap();
        let Command::SidebarPageDatasetPut(kept) = &put else { unreachable!() };
        assert!(kept.data.is_none());
        assert_eq!(pages.dataset(&kept.data_sha256).as_deref(), Some(r#"{"rows":[1,2,3]}"#));
        assert_eq!(kept.data_bytes, 16);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blobs_nothing_names_are_collected_once_old_enough() {
        let (pages, dir) = pages();
        let kept = pages.keep_bundle(PAGE).unwrap();
        let other = PAGE.replace("Board", "Other board");
        let stale = pages.keep_bundle(&other).unwrap();
        let keep: HashSet<String> = [kept.clone()].into();
        // Within the grace window nothing goes, named or not.
        assert_eq!(pages.collect(&keep, Duration::from_secs(3600)), 0);
        assert!(pages.bundle(&stale).is_some());
        // Past it, what nothing names goes; what is named stays.
        assert_eq!(pages.collect(&keep, Duration::ZERO), 1);
        assert!(pages.bundle(&kept).is_some());
        assert!(pages.bundle(&stale).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Makes a kept blob's file as old as `age`.
    fn age(dir: &std::path::Path, sub: &str, blob: &str, age: Duration) {
        let path = dir.join(sub).join(&blob["sha256:".len()..]);
        let file = std::fs::File::options().append(true).open(path).unwrap();
        file.set_modified(std::time::SystemTime::now() - age).unwrap();
    }

    #[test]
    fn a_blob_named_again_is_made_new_so_no_sweep_takes_it_from_under_a_page() {
        let (pages, dir) = pages();
        let hour = Duration::from_secs(3600);
        let none = HashSet::new();
        // Old, and named by nothing: collected.
        let stale = pages.keep_bundle(PAGE).unwrap();
        age(&dir, "bundles", &stale, 2 * hour);
        assert_eq!(pages.collect(&none, hour), 1);
        assert!(pages.bundle(&stale).is_none());
        // Old, then kept again by a publish (as a deleted page's blob, or
        // one replaced, can be): made new, so a sweep that read what to keep
        // before the publish leaves it.
        let again = pages.keep_bundle(PAGE).unwrap();
        age(&dir, "bundles", &again, 2 * hour);
        pages.keep_bundle(PAGE).unwrap();
        assert_eq!(pages.collect(&none, hour), 0);
        assert!(pages.bundle(&again).is_some());
        // Named by its hash alone (a thread's revert, a member's retry): its
        // commit makes it new too.
        age(&dir, "bundles", &again, 2 * hour);
        let mut by_hash = Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { bundle_sha256: again.clone(), ..Default::default() });
        prepare(&pages, &member(), &none, &mut by_hash).unwrap().commit().unwrap();
        assert_eq!(pages.collect(&none, hour), 0, "touched by the commit");
        // A dataset the hub keeps itself is collected as any other once
        // nothing names it.
        let data = pages.keep_dataset("{\"rows\":[]}").unwrap();
        age(&dir, "data", &data, 2 * hour);
        let keep: HashSet<String> = [again.clone()].into();
        assert_eq!(pages.collect(&keep, hour), 1);
        assert!(pages.dataset(&data).is_none() && pages.bundle(&again).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_blob_named_by_hash_that_a_sweep_took_is_refused_never_left_named() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let blob = pages.keep_bundle(PAGE).unwrap();
        // Named by its hash: made new under the sweep's lock as it is staged.
        let mut by_hash = Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { bundle_sha256: blob.clone(), ..Default::default() });
        let staged = prepare(&pages, &member(), &none, &mut by_hash).unwrap();
        // Gone before the record took it (a sweep that ran in between):
        // the commit says so rather than leave the record naming nothing.
        std::fs::remove_file(dir.join("bundles").join(&blob["sha256:".len()..])).unwrap();
        assert!(staged.commit().unwrap_err().contains("no longer kept"));
        // Gone before it is staged: refused, as one never kept.
        let mut again = Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { bundle_sha256: blob, ..Default::default() });
        assert!(prepare(&pages, &member(), &none, &mut again).unwrap_err().to_string().contains("send the page's `html`"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_actions_closure_is_hashed_as_it_is_staged() {
        let (pages, dir) = pages();
        let mut up = publish(Some(PAGE), "", Some("#!/bin/sh\ncat\n"), "");
        prepare(&pages, &agent(), &HashSet::new(), &mut up).unwrap();
        let Command::SidebarPageUpsert(kept) = &up else { unreachable!() };
        let action = &kept.actions.as_ref().unwrap()[0];
        let node = action.target_node.clone().unwrap();
        assert_eq!(action.closure_sha256, pill_proto::sidebar_page_closure(action, "#!/bin/sh\ncat\n", &node));
        // A closure an agent sends is never taken: the hub's own replaces it.
        let mut forged = publish(Some(PAGE), "", Some("#!/bin/sh\ncat\n"), "");
        if let Command::SidebarPageUpsert(up) = &mut forged {
            up.actions.as_mut().unwrap()[0].closure_sha256 = format!("sha256:{}", "f".repeat(64));
        }
        prepare(&pages, &agent(), &HashSet::new(), &mut forged).unwrap();
        let Command::SidebarPageUpsert(forged) = &forged else { unreachable!() };
        assert_eq!(forged.actions.as_ref().unwrap()[0].closure_sha256, action.closure_sha256);
        // No node named and none filled in: refused.
        let mut nowhere = publish(Some(PAGE), "", Some("#!/bin/sh\ncat\n"), "");
        if let Command::SidebarPageUpsert(up) = &mut nowhere {
            up.actions.as_mut().unwrap()[0].target_node = None;
        }
        assert!(prepare(&pages, &agent(), &HashSet::new(), &mut nowhere).unwrap_err().to_string().contains("target_node"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_views_contract_calls_are_held_to_the_slots_it_declares() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let slot = |name: &str| pill_proto::ViewContractSlot { slot: name.into(), contract: "finance.transactions@1".into(), mode: Default::default(), optional: false, fallback: None };
        let html = "<main class=\"u-page\"><h2>Ledger</h2></main><script>pill.contract.call('ledger', 'list'); pill.ready();</script>";
        let up = |contracts: Option<Vec<pill_proto::ViewContractSlot>>| Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some("Ledger".into()), html: Some(html.into()), contracts, ..Default::default() });
        // The slot it calls declared: published.
        assert!(prepare(&pages, &member(), &none, &mut up(Some(vec![slot("ledger")]))).is_ok());
        // Another slot declared: refused, the call named.
        let why = prepare(&pages, &member(), &none, &mut up(Some(vec![slot("rows")]))).unwrap_err().to_string();
        assert!(why.contains("[undeclared-port]") && why.contains("ledger"), "{why}");
        // No slots sent: the name held to a slot's syntax alone.
        assert!(prepare(&pages, &member(), &none, &mut up(None)).is_ok());
        assert!(prepare(&pages, &member(), &none, &mut up(Some(Vec::new()))).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 P2-2: a publish that sends one half of a View, its bundle
    /// or its slots, is held to the other half as the View keeps it.
    #[test]
    fn a_half_publish_is_held_to_the_other_half_the_view_keeps() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let slot = |name: &str| pill_proto::ViewContractSlot { slot: name.into(), contract: "finance.transactions@1".into(), mode: Default::default(), optional: false, fallback: None };
        let calling = |slot: &str| format!("<main class=\"u-page\"><h2>Ledger</h2></main><script>pill.contract.call('{slot}', 'list'); pill.ready();</script>");
        let up = |html: Option<String>, bundle: &str, contracts: Option<Vec<pill_proto::ViewContractSlot>>| {
            Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some("Ledger".into()), html, bundle_sha256: bundle.into(), contracts, ..Default::default() })
        };
        // The View keeps slot `ledger` and a bundle that calls it.
        let kept_bundle = pages.bundles.put(&calling("ledger")).unwrap();
        let kept = KeptView { slots: vec!["ledger".into()], bundle_sha256: kept_bundle.clone() };

        // A new bundle, `contracts` left out: held to the slots it keeps.
        let why = prepare_kept(&pages, &member(), &none, Some(&kept), &mut up(Some(calling("rows")), "", None)).unwrap_err().to_string();
        assert!(why.contains("[undeclared-port]") && why.contains("rows"), "{why}");
        assert!(prepare_kept(&pages, &member(), &none, Some(&kept), &mut up(Some(calling("ledger")), "", None)).is_ok());
        // Not knowing the View (a new one): its slot's syntax alone.
        assert!(prepare_kept(&pages, &member(), &none, None, &mut up(Some(calling("rows")), "", None)).is_ok());

        // New slots, no bundle sent: the kept bundle is held to them.
        let why = prepare_kept(&pages, &member(), &none, Some(&kept), &mut up(None, "", Some(vec![slot("rows")]))).unwrap_err().to_string();
        assert!(why.contains("[undeclared-port]") && why.contains("ledger") && why.contains("the page was not published"), "{why}");
        assert!(prepare_kept(&pages, &member(), &none, Some(&kept), &mut up(None, "", Some(vec![slot("ledger"), slot("rows")]))).is_ok());
        // The same slots again: nothing to hold anew.
        assert!(prepare_kept(&pages, &member(), &none, Some(&kept), &mut up(None, "", Some(vec![slot("ledger")]))).is_ok());
        // A bundle named by hash with new slots is held to them too.
        let why = prepare_kept(&pages, &member(), &none, Some(&kept), &mut up(None, &kept_bundle, Some(vec![slot("rows")]))).unwrap_err().to_string();
        assert!(why.contains("[undeclared-port]"), "{why}");
        // Only its contract calls: an old bundle's other findings never
        // refuse a change of its slots.
        let old = pages.bundles.put("<main class=\"u-page\"><input name=\"q\"></main><script>pill.contract.call('ledger', 'list'); pill.ready();</script>").unwrap();
        let older = KeptView { slots: vec!["ledger".into()], bundle_sha256: old };
        assert!(prepare_kept(&pages, &member(), &none, Some(&older), &mut up(None, "", Some(vec![slot("ledger"), slot("limits")]))).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pinned_deliverable_is_neither_linted_nor_staged_and_carries_no_bytes() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let pin = |set: &dyn Fn(&mut pill_proto::SidebarPageUpsert)| {
            let mut up = pill_proto::SidebarPageUpsert { home: true, deliverable: Some("del_01JD0000000000000000000001".parse().unwrap()), ..Default::default() };
            set(&mut up);
            Command::SidebarPageUpsert(up)
        };
        // Nothing to lint, stage or smoke check: no html, no bundle, no file.
        for actor in [agent(), member()] {
            let mut plain = pin(&|_| {});
            let staged = prepare(&pages, &actor, &none, &mut plain).unwrap();
            assert!(staged.is_empty() && staged.html().is_none(), "{staged:?}");
            staged.commit().unwrap();
            assert_eq!(plain, pin(&|_| {}), "left as it was sent");
        }
        assert_eq!(files_in(&dir), 0);
        // Its label is held as any agent's is.
        assert!(prepare(&pages, &agent(), &none, &mut pin(&|up| up.title = Some("Revenue Dashboard".into()))).is_err());
        assert!(prepare(&pages, &agent(), &none, &mut pin(&|up| up.title = Some("Revenue".into()))).is_ok());
        // Bytes, a bundle or actions with it: refused, and nothing kept.
        let action = pill_proto::SidebarPageAction { name: "refresh".into(), script: Some("#!/bin/sh\ncat\n".into()), target_node: Some("nod_01JD0000000000000000000001".parse().unwrap()), ..Default::default() };
        for mut bad in [
            pin(&|up| up.html = Some(PAGE.into())),
            pin(&|up| up.bundle_sha256 = Pages::blob_of(PAGE)),
            pin(&|up| up.actions = Some(vec![action.clone()])),
        ] {
            let why = prepare(&pages, &member(), &none, &mut bad).unwrap_err().to_string();
            assert!(why.contains("carries no `html` or `actions`"), "{why}");
        }
        assert!(prepare(&pages, &member(), &none, &mut pin(&|up| up.actions = Some(Vec::new()))).is_ok(), "no actions is none");
        assert_eq!(files_in(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pinned_wiki_doc_is_neither_linted_nor_staged_and_carries_no_bytes() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let pin = |set: &dyn Fn(&mut pill_proto::SidebarPageUpsert)| {
            let mut up = pill_proto::SidebarPageUpsert { wiki_page: Some("wk_01JD0000000000000000000001".parse().unwrap()), ..Default::default() };
            set(&mut up);
            Command::SidebarPageUpsert(up)
        };
        for actor in [agent(), member()] {
            let mut plain = pin(&|_| {});
            let staged = prepare(&pages, &actor, &none, &mut plain).unwrap();
            assert!(staged.is_empty() && staged.html().is_none(), "{staged:?}");
            staged.commit().unwrap();
            assert_eq!(plain, pin(&|_| {}), "left as it was sent");
        }
        assert_eq!(files_in(&dir), 0);
        let action = pill_proto::SidebarPageAction { name: "refresh".into(), script: Some("#!/bin/sh\ncat\n".into()), target_node: Some("nod_01JD0000000000000000000001".parse().unwrap()), ..Default::default() };
        let slot = pill_proto::ViewContractSlot { slot: "rows".into(), contract: "finance.transactions@1".into(), mode: Default::default(), optional: false, fallback: None };
        for mut bad in [
            pin(&|up| up.html = Some(PAGE.into())),
            pin(&|up| up.bundle_sha256 = Pages::blob_of(PAGE)),
            pin(&|up| up.actions = Some(vec![action.clone()])),
            pin(&|up| up.contracts = Some(vec![slot.clone()])),
        ] {
            let why = prepare(&pages, &member(), &none, &mut bad).unwrap_err().to_string();
            assert!(why.contains("a pinned wiki doc carries no `html` or `actions`"), "{why}");
        }
        assert_eq!(files_in(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_guide_says_views_home_views_and_how_to_pin_a_deliverable() {
        let text = guide_text();
        for word in [
            "# Views (kit 2)",
            "Home Views (`home: true`) are first-class",
            "calorie, workout, habit and finance trackers",
            "## Pinning deliverables",
            "`deliverable: \"del_...\"`",
            "no `html` or `actions`",
            "never an archived one",
            "sealed compartment",
            "long-lasting, human-facing, valuable deliverable",
            "never a one-off log, diff",
            "the deliverable is kept",
            "`wiki_page: \"wk_...\"`",
            "never puts the doc in agents' prompts",
            "`sidebar_page_*`",
        ] {
            assert!(text.contains(word), "{word}");
        }
        for gone in ["spans several projects or belongs to none", "# Sidebar Pages", "A Page is a small tool"] {
            assert!(!text.contains(gone), "{gone}");
        }
    }

    #[test]
    fn the_guide_names_every_rule_icon_and_api() {
        let guide = guide();
        let text = guide["guide"].as_str().unwrap();
        for rule in guide["lint_rules"].as_array().unwrap() {
            assert!(text.contains(rule["rule"].as_str().unwrap()), "{rule}");
        }
        for word in [
            "pill.call", "pill.data", "pill.store.set(key, value, { expectedRev? })", "pill.actions.cached", "pill.actions.run", "pill.actions.subscribe", "pill.export.csv({ filename, rows })", "pill.dirty", "pill.saved", "pill.ui.virtualTable", "pill.ui.num", "pill.ui.kanban", "pill.charts.bar(el, spec)", ".render(el, spec)", "--u-panel", "--u-text-2", "--u-r-pill", "--u-fs-input", ".pri", "pill.ready", "pill-kit.css", "status: \"draft\"", "durable",
            "{ scope: \"member\" }", "window.localStorage", "window.sessionStorage", "256 KiB", "non-secret", "1 to 120 characters", "64 KiB", "QuotaExceededError", "500 keys",
            "`<form>`", "e.preventDefault()",
        ] {
            assert!(text.contains(word), "{word}");
        }
        assert_eq!(guide["icons"].as_array().unwrap().len(), pill_proto::SIDEBAR_PAGE_ICONS.len());
        assert_eq!(guide["lint_rules"].as_array().unwrap().len(), 25);
        for gone in ["pill.dataset(", "pill.refresh(", "--u-raised", "--u-ink", "--u-line", "--u-font", "--u-r-1", "data-virtual"] {
            assert!(!text.contains(gone), "{gone} is no longer the kit's");
        }
        assert_eq!(guide["kit"], 2);
    }
}
