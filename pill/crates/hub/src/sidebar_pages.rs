//! Sidebar Pages on the hub: the bytes the record never keeps, the reads
//! agents and the app make, and the bridge a page calls Pill through.
//!
//! - Bundles, action scripts and datasets are kept here, each a
//!   content-addressed blob (`sha256:<hex>`, [`crate::pages::Pages`]) in a
//!   folder of its own: a bundle only once the linter passed it
//!   ([`crate::sidebar_page_lint`]), so a bundle the hub keeps is a linted
//!   one. The record is given the hash alone ([`prepare`]).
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
    /// The newest kit a View may be published with here
    /// ([`SidebarPages::with_kit`]). One made with a newer one still opens:
    /// drawing is the app's.
    kit: u32,
    /// Whether Views' settings are offered here
    /// ([`VIEW_CUSTOMIZE_FEATURE`]).
    customize: bool,
    /// Whether an edited built-in View's updates, and its reset, are
    /// ([`STOCK_VIEW_EDITS_FEATURE`]).
    stock_edits: bool,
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
            kit: pill_proto::SIDEBAR_PAGE_KIT_LEAST,
            customize: false,
            stock_edits: false,
        }
    }

    /// The same, offering the kit a hub that says `features` does: the
    /// newest where it says [`VIEWS_KIT_3_FEATURE`], else
    /// [`pill_proto::SIDEBAR_PAGE_KIT_LEAST`]. Views' settings with it, where
    /// it says [`VIEW_CUSTOMIZE_FEATURE`], and edited built-in Views' updates,
    /// where [`STOCK_VIEW_EDITS_FEATURE`].
    pub fn with_kit(mut self, features: &[String]) -> SidebarPages {
        let says = |id: &str| features.iter().any(|said| said.strip_prefix(pill_proto::features::FEATURE_PREFIX) == Some(id));
        self.kit = if says(VIEWS_KIT_3_FEATURE) { pill_proto::SIDEBAR_PAGE_KIT_VERSION } else { pill_proto::SIDEBAR_PAGE_KIT_LEAST };
        self.customize = says(VIEW_CUSTOMIZE_FEATURE);
        self.stock_edits = says(STOCK_VIEW_EDITS_FEATURE);
        self
    }

    /// Whether Views' settings are offered here.
    pub fn customizes(&self) -> bool {
        self.customize
    }

    /// Whether an edited built-in View is offered updates here, and any one a
    /// reset.
    pub fn updates_edited(&self) -> bool {
        self.stock_edits
    }

    /// The newest kit a View may be published with here.
    pub fn kit(&self) -> u32 {
        self.kit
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

    /// The newest version of a template this release ships.
    pub fn stock_template(&self, template_id: &str) -> Option<&'static crate::stock_views::StockViewSpec> {
        self.stock().values().filter(|spec| spec.template_id == template_id).max_by_key(|spec| pill_proto::sidebar_page_semver(spec.template_version).unwrap_or_default()).copied()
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
        let spec = self.stock_template(&origin.template_id)?;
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

    /// The settings a kept bundle declares; none of them for one with no
    /// block, or (published before the lint had a rule for it) a bad one.
    /// `None`: the bundle is not kept.
    pub fn settings(&self, blob: &str) -> Option<crate::sidebar_page_customize::Block> {
        let html = self.bundle(blob)?;
        let block = crate::sidebar_page_lint::customize_text(&html).and_then(|text| crate::sidebar_page_customize::parse(text).ok());
        Some(block.unwrap_or_default())
    }

    /// A kept dataset.
    pub fn dataset(&self, blob: &str) -> Option<String> {
        self.data.get(blob)
    }

    /// A kept script.
    pub fn script(&self, blob: &str) -> Option<String> {
        self.scripts.get(blob)
    }

    /// Lints a bundle under the kit every hub offers: where it would be
    /// kept, or every problem. Nothing is written.
    pub fn check_bundle(html: &str) -> Result<String, String> {
        Self::check_bundle_with_slots(html, None, pill_proto::SIDEBAR_PAGE_KIT_LEAST)
    }

    /// Lints a bundle as [`Self::check_bundle`], its `pill.contract` calls
    /// held to the slots the View declares (`declared_slots`) when it
    /// declares any, on a hub that offers `kit`: one that needs a newer kit
    /// is refused, whether or not a rule names what it uses.
    pub fn check_bundle_with_slots(html: &str, declared_slots: Option<&[&str]>, kit: u32) -> Result<String, String> {
        let problems = crate::sidebar_page_lint::report(&crate::sidebar_page_lint::check_with_slots(html, declared_slots, kit), kit);
        match (problems, kit_refusal(html, kit)) {
            (None, None) => Ok(Pages::blob_of(html)),
            (Some(problems), None) => Err(problems),
            (None, Some(newer)) => Err(format!("the page was not published: {newer}")),
            (Some(problems), Some(newer)) => Err(format!("{problems}\n{newer}")),
        }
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
    /// See [`Staged::told_again`].
    told_again: bool,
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

    /// Has the stock bundle a View's edits were carried to kept once the
    /// command is taken, though it is live nowhere: the next update is worked
    /// out from it, whatever a later release ships.
    fn keep_base(&mut self, pages: &Pages, spec: &crate::stock_views::StockViewSpec) {
        if !self.touch(pages, &crate::stock_views::bundle_sha256(spec)) {
            self.stage(pages, spec.html.to_owned());
        }
    }

    /// Whether it holds anything to write.
    pub fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.touches.is_empty()
    }

    /// Whether it is a publish the record took before, made on a version that
    /// is live no more: the record answers it as it did, or refuses it, and
    /// never publishes it, so nothing of it is run or preflighted again.
    pub fn told_again(&self) -> bool {
        self.told_again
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

/// What a bundle that surely needs a newer kit than `offered` is told, or
/// none. One that only may (a chip of its own with `data-tone="ok"`) is
/// published for the kit offered, and run with that kit's names alone.
fn kit_refusal(html: &str, offered: u32) -> Option<String> {
    let sign = crate::sidebar_page_lint::kit3_sure_sign(html).filter(|_| offered < 3)?;
    Some(format!("`{sign}` is kit 3's, and this hub offers kit {offered}: build the page with kit {offered} (`sidebar_page_guide`), or rename it if it is the page's own"))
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

/// The View a publish lands on, as the record holds it now (or, for one sent
/// again, as it was then: `past`): its contract slots, its live bundle and the
/// kit that is stamped with ([`stage`] reads it, only for a publish the caller
/// may make there). What a publish that
/// leaves out its `contracts` or its bundle is linted against, and takes its
/// kit from; and what the View was made of, for one that takes an update or
/// is reset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptView {
    pub slots: Vec<String>,
    pub bundle_sha256: String,
    pub kit_version: u32,
    /// The stock View it was made of, its own slots said
    /// ([`pill_proto::SidebarPage::base_contracts`]).
    pub origin: Option<pill_proto::SidebarPageOrigin>,
    /// It sits on Home's sidebar.
    pub home: bool,
    /// It is as it was at the version a publish the record took before was
    /// made on, live no more ([`Staged::told_again`]).
    pub past: bool,
}

/// `takes_update` settled: the version of a View's template it names, as this
/// release ships it, forked, with its own slots. The one it ships, or none: a
/// View never says it is of a version nobody here can check.
fn settle_update(pages: &SidebarPages, staged: &mut Staged, up: &mut pill_proto::SidebarPageUpsert, kept: Option<&KeptView>) -> Result<(), Rejected> {
    let Some(version) = &up.takes_update else { return Ok(()) };
    if !pages.updates_edited() {
        return Err(Rejected::not_allowed(STOCK_VIEW_EDITS_NOT_OFFERED));
    }
    if up.html.is_none() && up.bundle_sha256.is_empty() {
        return Err(refused("`takes_update` says which built-in version the page you send carries the edits to: send its `html` too"));
    }
    // No View there this caller may publish to: the record's to say.
    let Some(kept) = kept else { return Ok(()) };
    let spec = update_named(pages, "takes_update", version, kept.origin.as_ref(), kept.home).map_err(refused)?;
    staged.keep_base(&pages.bundles, spec);
    up.takes_base = Some(spec.carried_origin());
    Ok(())
}

/// The version of a View's template that `field` names as `version`, for a
/// View made of `origin`: the one this release ships, on a sidebar and in a
/// kit it is for, and never older than the View is made of. Else why not.
fn update_named(pages: &SidebarPages, field: &str, version: &str, origin: Option<&pill_proto::SidebarPageOrigin>, home: bool) -> Result<&'static crate::stock_views::StockViewSpec, String> {
    let origin = origin.ok_or_else(|| format!("`{field}` is for a View made from a built-in one: publish without it"))?;
    let spec = pages.stock_template(&origin.template_id).ok_or_else(|| format!("`{field}`: this hub ships no `{}` any more: publish without it", origin.template_id))?;
    if version != spec.template_version {
        return Err(format!("`{field}` is `{}`, the version of `{}` this hub ships", spec.template_version, spec.template_id));
    }
    // Rolled back past the version it is made of, this hub has no update for it.
    if pill_proto::sidebar_page_semver(spec.template_version)? < pill_proto::sidebar_page_semver(&origin.template_version)? {
        return Err(pill_proto::sidebar_page_update_older(spec.template_version, &origin.template_version));
    }
    match crate::stock_views::scope_refusal(spec, home).or_else(|| crate::stock_views::kit_refusal(spec, pages.kit)) {
        Some(why) => Err(why),
        None => Ok(spec),
    }
}

/// [`prepare`], knowing the View the publish lands on (`kept`): a new
/// bundle sent without `contracts` is held to the slots the View declares
/// already, and new `contracts` sent without a bundle hold the bundle it
/// keeps (or the one it names by hash) to them: a View never calls a slot
/// it does not declare, whichever half of it changes.
///
/// A publish is given the kit its bundle needs ([`pill_proto::SidebarPageUpsert::kit`]),
/// read from the bundle it sends, names, or goes on with; anyone else's
/// `kit` is refused. A bundle new to the View that surely needs a newer kit
/// than this hub offers is refused too, as is a stock View's whose manifest
/// says a newer one ([`crate::stock_views::StockViewSpec::kit`]); the one it
/// has already is not, and keeps the kit it was stamped with, so a View made
/// while the hub offered it can still be given actions or another name.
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
                let spec = pages.stock_spec(&origin.base_sha256).filter(|spec| spec.template_id == origin.template_id && spec.template_version == origin.template_version);
                // No longer shipped: only a View put back to what it was made
                // of itself, from what is kept of that.
                let own = kept.filter(|_| up.reset).and_then(|kept| kept.origin.as_ref()).filter(|own| own.same_base(origin)).and_then(|own| own.base_contracts.clone());
                let Some(slots) = spec.map(crate::stock_views::StockViewSpec::contracts).or(own) else {
                    return Err(refused(format!("{}@{} names no stock View this release ships", origin.template_id, origin.template_version)));
                };
                if let (Some(spec), false) = (spec, origin.is_built_in()) {
                    // A member's edits, carried to this version: their page is
                    // linted and run as any is, and the version's own bundle
                    // and slots kept beside it.
                    if up.html.is_none() || up.contracts.is_none() || origin.base_contracts.as_ref() != Some(&slots) {
                        return Err(refused(format!("edits carried to {}@{} are sent as a page, with its slots and the template's own", origin.template_id, origin.template_version)));
                    }
                    if let Some(refusal) = crate::stock_views::kit_refusal(spec, pages.kit) {
                        return Err(refused(refusal));
                    }
                    staged.keep_base(&pages.bundles, spec);
                } else {
                    // Its bundle and its contracts exactly the template's: a
                    // stock origin never rides on another bundle or other slots.
                    if up.bundle_sha256 != origin.base_sha256 || up.html.is_some() {
                        return Err(refused(format!("{}@{} is published by its stock bundle's hash alone", origin.template_id, origin.template_version)));
                    }
                    if up.contracts.as_ref() != Some(&slots) {
                        return Err(refused(format!("{}@{} declares its template's own contract slots, exactly", origin.template_id, origin.template_version)));
                    }
                }
                if let (Some(spec), true) = (spec, up.page.is_none()) {
                    let home = up.home || up.project.is_none();
                    if let Some(refusal) = crate::stock_views::scope_refusal(spec, home) {
                        return Err(refused(refusal));
                    }
                }
            }
            // The kit its bundle needs: worked out here, below.
            if up.kit.is_some() && !matches!(actor, Actor::Hub) {
                return Err(Rejected::not_allowed("a View's `kit` is the hub's alone to say, read from its bundle: publish without `kit`"));
            }
            up.kit = None;
            if (up.takes_base.is_some() || up.reset) && !matches!(actor, Actor::Hub) {
                return Err(Rejected::not_allowed("`takes_base` and `reset` are the hub's alone to send: publish without them"));
            }
            up.takes_base = None;
            // A `path` is read into `html` on the way in, from the
            // publishing thread's own machine (`WayIn::read_sidebar_page_path`);
            // one still here was never read.
            if up.path.is_some() {
                return Err(refused("a `path` is read from a thread's own folder: send the page's `html`"));
            }
            // A pin: no bundle, no actions, nothing to lint or stage (so no
            // smoke check or preflight follows: `staged.html` stays none).
            if up.deliverable.is_some() || up.wiki_page.is_some() {
                let carries = up.html.is_some() || up.expected_sha256.is_some() || !up.bundle_sha256.is_empty() || up.takes_update.is_some();
                if carries || up.actions.as_ref().is_some_and(|a| !a.is_empty()) || up.contracts.as_ref().is_some_and(|c| !c.is_empty()) {
                    let what = if up.deliverable.is_some() { "deliverable" } else { "wiki doc" };
                    return Err(refused(format!("a pinned {what} carries no `html` or `actions` (nor `expected_sha256`): pin it alone, or publish a View of its own")));
                }
                return Ok(staged);
            }
            settle_update(pages, &mut staged, up, kept)?;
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
            // The kit a bundle is stamped with: what it needs on this hub,
            // and never less than it was where the View has it already.
            let stamp = |blob: &str, html: Option<&str>| {
                let had = kept.filter(|kept| kept.bundle_sha256 == blob).map(|kept| kept.kit_version.clamp(pill_proto::SIDEBAR_PAGE_KIT_LEAST, pill_proto::SIDEBAR_PAGE_KIT_VERSION));
                had.max(html.map(|html| crate::sidebar_page_lint::kit_needed(html, pages.kit)))
            };
            let sent_html = up.html.is_some();
            match up.html.take() {
                Some(html) => {
                    // A View that declares its contract slots calls only those.
                    let slots: Option<Vec<&str>> = declared.as_ref().map(|slots| slots.iter().map(String::as_str).collect());
                    // The bundle the View has already, sent again: not new to
                    // it, so held to no older kit than it is stamped with.
                    let blob = Pages::blob_of(&html);
                    let again = kept.is_some_and(|kept| kept.bundle_sha256 == blob);
                    up.kit = stamp(&blob, Some(&html));
                    let kit = up.kit.filter(|_| again).map_or(pages.kit, |kit| kit.max(pages.kit));
                    up.bundle_sha256 = SidebarPages::check_bundle_with_slots(&html, slots.as_deref(), kit).map_err(refused)?;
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
                // Its kit, from the bundle it names or goes on with.
                let live = kept.map(|kept| kept.bundle_sha256.as_str()).filter(|live| !live.is_empty());
                let on = if up.bundle_sha256.is_empty() { live } else { Some(up.bundle_sha256.as_str()) };
                if let Some(blob) = on {
                    let html = pages.bundle(blob);
                    if live != Some(blob) {
                        // A stock View's by what its manifest says, whatever
                        // its bundle shows: it was linted under that kit.
                        let stock = pages.stock_spec(blob).and_then(|spec| crate::stock_views::kit_refusal(spec, pages.kit));
                        if let Some(newer) = stock.or_else(|| html.as_deref().and_then(|html| kit_refusal(html, pages.kit))) {
                            return Err(refused(format!("the page was not published: {newer}")));
                        }
                    }
                    // Its bytes gone from this hub: as it was stamped.
                    up.kit = stamp(blob, html.as_deref());
                }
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
                        let linted = crate::sidebar_page_lint::check_with_slots(&html, Some(&names), pill_proto::SIDEBAR_PAGE_KIT_VERSION);
                        let ports: Vec<crate::sidebar_page_lint::Issue> = linted.issues.into_iter().filter(|issue| issue.rule == "undeclared-port").collect();
                        if !ports.is_empty() {
                            let total = ports.len();
                            let told = crate::sidebar_page_lint::report(&crate::sidebar_page_lint::Linted { issues: ports, total }, pages.kit).unwrap_or_default();
                            return Err(refused(told));
                        }
                    }
                }
            }
            if let Some(actions) = up.actions.as_mut() {
                // One name, one action: said here too, ahead of the record,
                // so none is staged, or preflighted, under another's name.
                for (at, action) in actions.iter().enumerate() {
                    let name = action.name.trim();
                    if actions[..at].iter().any(|had| had.name.trim() == name) {
                        return Err(refused(format!("two actions are named `{name}`")));
                    }
                }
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
        // A `path` or an `attachment` is read into `data` on the way in
        // (`WayIn::read_dataset_source`); one still here was never read.
        Command::SidebarPageDatasetPut(put) if put.path.is_some() || put.attachment.is_some() => {
            return Err(refused("a dataset's `path` and `attachment` are read by the hub on the way in: send the dataset's `data`"));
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

/// Where a thread runs, as the hub knows it: the one reading of it for what
/// a View's actions are published to, approved on and run on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunsIn {
    /// In a cloud sandbox: another thread's it helps in, or its own while
    /// that is what runs it or it lives on no machine. Then no machine is
    /// its own, whatever its row, role or place still names.
    pub sandbox: bool,
    /// That sandbox's link; none while it is being made or let go.
    pub link: Option<pill_proto::NodeId>,
}

impl RunsIn {
    /// `over_link`: what runs it now is a sandbox's link, another thread's
    /// or its own ([`crate::files::Files::runs_over_link`]), whatever node
    /// its row names; `bound`: it has a sandbox of its own, in any state;
    /// `link`: the link that runs it, else of the one it has or helps in.
    /// One moved onto a machine that has run it since keeps its own sandbox
    /// asleep, and runs in it no more: its row's node says so.
    pub fn of(row: &pill_proto::Thread, over_link: bool, bound: bool, link: Option<pill_proto::NodeId>) -> RunsIn {
        let away = row.node.is_none() && (bound || link.is_some() || row.sandbox_provider.is_some() || row.turn_in_sandbox);
        let sandbox = over_link || away;
        RunsIn { sandbox, link: link.filter(|_| sandbox) }
    }
}

/// [`prepare`] for the way in: which hashes the page already names is read
/// from the record first (only for a thread's command that names one
/// without its bytes), then the bytes are linted, hashed and staged off the
/// async runtime. None for a command that is no sidebar page's.
///
/// `runs`: where the publishing thread runs, as the hub's own links say it
/// ([`crate::files::Files::runs_in`]). Its actions run in its sandbox when
/// they name no machine; that has no row in the record, so only the hub can
/// say it is that thread's, and no publish names another's. The record is
/// told whether it runs in one ([`pill_proto::SidebarPageUpsert`]'s
/// `from_sandbox`), whatever the caller sent there.
///
/// `id`: the command's own. A publish the record took under it before, made on
/// a version live no more, is held to the View as it was at that version: what
/// it declares now is no reason to refuse the answer it had then.
pub async fn stage_sent(record: &Record, pages: &SidebarPages, id: Option<&str>, actor: &Actor, command: &mut Command, runs: RunsIn) -> Result<Option<Staged>, Rejected> {
    if let Command::SidebarPageCustomize(change) = command {
        settle_custom(record, pages, actor, change).await?;
        return Ok(None);
    }
    if !matches!(command, Command::SidebarPageUpsert(_) | Command::SidebarPageUpdateMeta(_) | Command::SidebarPageDatasetPut(_)) {
        return Ok(None);
    }
    // An action's node: the one it names, there and not revoked; left out,
    // where the publishing thread runs (its cloud sandbox, else its node),
    // or for the member's publish the hub's own. A thread kept off the
    // owner's machines that runs nowhere the hub knows names one itself: it
    // never falls back to the hub's own machine. Filled before it is
    // hashed, so its closure names its node.
    if let Command::SidebarPageUpsert(up) = command {
        up.from_sandbox = runs.sandbox;
        // A pin's actions are refused by `prepare`, never looked up here.
        let pin = up.deliverable.is_some() || up.wiki_page.is_some();
        if let Some(actions) = up.actions.as_mut().filter(|actions| !actions.is_empty() && !pin) {
            let (who, named_nodes): (Actor, Vec<Option<pill_proto::NodeId>>) = (actor.clone(), actions.iter().map(|a| a.target_node.clone()).collect());
            let filled = record
                .read(move |store| {
                    let row = match &who {
                        Actor::Thread { thread } => store.find::<pill_proto::Thread>(thread.as_str())?,
                        _ => None,
                    };
                    let kept_off = match &row {
                        Some(row) => runs.sandbox || crate::file_write::isolated_kind(store, row)?.is_some() || store.thread_kept_with_helped(row)?.is_some(),
                        None => false,
                    };
                    let here = if runs.sandbox { runs.link.clone() } else { row.and_then(|row| row.node) };
                    let fallback = match here {
                        Some(node) => Some(node),
                        None if kept_off => None,
                        None => store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.local_node),
                    };
                    let mut out = Vec::new();
                    for named in named_nodes {
                        let node = named.or_else(|| fallback.clone());
                        let live = match &node {
                            Some(node) if runs.link.as_ref() == Some(node) => true,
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
    let kept = kept_view(record, id, actor, command).await?;
    let told_again = kept.as_ref().is_some_and(|kept| kept.past);
    let (pages, who, mut taken) = (pages.clone(), actor.clone(), command.clone());
    let (taken, staged) = tokio::task::spawn_blocking(move || {
        let staged = prepare_kept(&pages, &who, &named, kept.as_ref(), &mut taken);
        (taken, staged)
    })
    .await
    .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let staged = Staged { told_again, ..staged? };
    *command = taken;
    Ok(Some(staged))
}

/// [`stage_sent`] for a command new to the record.
pub async fn stage(record: &Record, pages: &SidebarPages, actor: &Actor, command: &mut Command, runs: RunsIn) -> Result<Option<Staged>, Rejected> {
    stage_sent(record, pages, None, actor, command, runs).await
}

/// The refusal to a View's settings changed on a hub that does not offer
/// them ([`VIEW_CUSTOMIZE_FEATURE`]).
pub const VIEW_CUSTOMIZE_NOT_OFFERED: &str = "this hub does not offer Views' settings";

/// `sidebar_page.customize`, held to the live version's own settings before
/// the record is told: the record never reads a bundle. Each name is put as
/// the setting's id now ([`crate::sidebar_page_customize::Block::settle`]).
/// Refused whoever asks where the hub does not offer them: nothing is chosen
/// that no screen shows. A View the caller may not change, or a pin, is left
/// to the record, whose refusal is then all it hears.
///
/// Settled from the bundle alone, never from what is chosen now, so the same
/// command sent again is the same to the record, which then answers as it did.
///
/// A version published between this and the record's own word may take a
/// value no more: such a value is kept and does not hold, as one an update
/// leaves behind ([`crate::sidebar_page_customize::Block::chosen`]).
async fn settle_custom(record: &Record, pages: &SidebarPages, actor: &Actor, change: &mut pill_proto::SidebarPageCustomize) -> Result<(), Rejected> {
    if !pages.customizes() {
        return Err(Rejected::not_allowed(VIEW_CUSTOMIZE_NOT_OFFERED));
    }
    let failed = |error: String| Rejected::Failed { error };
    let (who, id) = (actor.clone(), change.page.clone());
    let found = record
        .read(move |store| {
            let Some(page) = store.find::<pill_proto::SidebarPage>(id.as_str())? else { return Ok(None) };
            let sees = matches!(who, Actor::Member { .. } | Actor::Hub) || store.sidebar_page_names_blob(&who, &page.id, &page.bundle_sha256)?;
            Ok((sees && !page.is_pin()).then_some(page.bundle_sha256))
        })
        .await
        .map_err(|err| failed(err.to_string()))?;
    let Some(bundle) = found else { return Ok(()) };
    let pages = pages.clone();
    let block = tokio::task::spawn_blocking(move || pages.settings(&bundle)).await.map_err(|err| failed(err.to_string()))?;
    let block = block.ok_or_else(|| refused("the View's bundle is not kept on this hub, so its settings cannot be read: publish it again"))?;
    change.set = block.settle(std::mem::take(&mut change.set)).map_err(refused)?;
    Ok(())
}

/// The View a publish lands on, read from the record, when [`prepare_kept`]
/// needs it: for its slots, a bundle sent without `contracts`, or the other
/// way round; for its kit, anything sent without a bundle, or with the one it
/// has; and for what it was made of, one that takes an update or is reset.
/// Only where the
/// record would take this caller's publish there
/// (`sidebar_page_publish_target`): no caller learns of a View it may not
/// publish to. A new View, a pin or a stock View's publish has none, but for
/// a reset.
///
/// One taken before under this `id`, made on a version the View has moved on
/// from and still keeps, is given the View as it was then ([`as_of`]).
async fn kept_view(record: &Record, id: Option<&str>, actor: &Actor, command: &Command) -> Result<Option<KeptView>, Rejected> {
    let Command::SidebarPageUpsert(up) = command else { return Ok(None) };
    let pin = up.deliverable.is_some() || up.wiki_page.is_some();
    if pin || (up.origin.is_some() && !up.reset) {
        return Ok(None);
    }
    let target = pill_proto::SidebarPageUpsert { page: up.page.clone(), id: up.id.clone(), project: up.project.clone(), home: up.home, slug: up.slug.clone(), ..Default::default() };
    let (who, id, read) = (actor.clone(), id.map(str::to_owned), up.expected_version);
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
            let Some(page) = page.filter(|page| !page.is_pin()) else { return Ok(None) };
            let was = match (read.filter(|read| *read != page.version), &id) {
                (Some(read), Some(id)) if store.recorded(id)? => as_of(&page, read),
                _ => None,
            };
            let past = was.is_some();
            let page = was.unwrap_or(page);
            Ok(Some(KeptView {
                slots: page.contracts.iter().map(|slot| slot.slot.clone()).collect(),
                origin: page.origin.clone().map(|origin| pill_proto::SidebarPageOrigin { base_contracts: page.base_contracts().map(<[_]>::to_vec), ..origin }),
                home: page.project.is_none(),
                bundle_sha256: page.bundle_sha256,
                kit_version: page.kit_version,
                past,
            }))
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
            let asked: pill_proto::SidebarPageGuideArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            if let Some(part @ pill_proto::SidebarPageGuidePart::Customize) = asked.part {
                let (settings, updates) = with.way.map_or((false, false), |way| (way.sidebar_pages.customizes(), way.sidebar_pages.updates_edited()));
                return Ok(json!({ "part": part, "guide": customize_guide(settings, updates) }));
            }
            let kit = with.way.map_or(pill_proto::SIDEBAR_PAGE_KIT_LEAST, |way| way.sidebar_pages.kit());
            let links = with.way.is_some_and(|way| way.offers_feature(VIEW_OPEN_LINKS_FEATURE));
            let said = guide(with.way.is_none_or(|way| way.offers_feature(VIEW_BADGES_FEATURE)), links, kit);
            Ok(if with.way.is_some_and(|way| way.sidebar_pages.customizes()) { said } else { without_customize(said) })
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
            let (html, outline) = (asked.html, asked.outline);
            let section = asked.section.clone().filter(|name| !name.trim().is_empty());
            let who = actor.clone();
            let (rev, answer) = record.read(move |store| Ok((store.revision(), store.sidebar_page_read(&who, &asked, now)))).await.map_err(|err| err.to_string())?;
            let (mut page, bundle, version) = answer.map_err(|err| err.to_string())?;
            page["rev"] = json!(rev);
            if outline || section.is_some() {
                if bundle.is_empty() {
                    return Err("a pin has no sections: open what it pins".into());
                }
                let pages = with.way.ok_or("a page's bundle is read on the hub")?.sidebar_pages.clone();
                let parts = tokio::task::spawn_blocking(move || {
                    let content = pages.bundle(&bundle).ok_or_else(|| format!("the bundle of version {version} is not kept on this hub"))?;
                    page_parts(&content, outline, section.as_deref(), html)
                });
                let parts = parts.await.map_err(|err| err.to_string())??;
                // What a patch of it names, and no more of the page.
                let mut said: serde_json::Map<String, Value> = ["id", "title", "version", "read_version", "rev"].into_iter().map(|key| (key.to_owned(), page[key].take())).collect();
                said.extend(parts);
                return Ok(Value::Object(said));
            }
            // The settings the version read has, what is chosen for each, and
            // the revision a change of them is made from, which a reset does
            // not start again: worked out here, never kept twice. A pin has
            // none. Nor is any said where the bundle is not kept: which it has
            // is not known, and a change is refused for the same reason.
            if let Some(way) = with.way.filter(|way| way.sidebar_pages.customizes()) {
                let (pages, blob) = (way.sidebar_pages.clone(), bundle.clone());
                let block = if bundle.is_empty() { None } else { tokio::task::spawn_blocking(move || pages.settings(&blob)).await.map_err(|err| err.to_string())? };
                if let Some(block) = block {
                    let kept: Option<pill_proto::SidebarPageCustom> = page.get("custom").and_then(|custom| serde_json::from_value(custom.clone()).ok());
                    let (values, revs, rev) = kept.map(|kept| (kept.values, kept.revs, kept.rev)).unwrap_or_default();
                    let at = page["custom_rev"].as_u64().unwrap_or_default().max(rev);
                    page["customize"] = json!({ "controls": block.controls(), "values": block.chosen(&values, &revs), "rev": at });
                }
            } else if let Some(row) = page.as_object_mut() {
                // Chosen while they were offered: nothing is said of them now.
                row.remove("custom");
                row.remove("custom_rev");
                for version in row.get_mut("versions").and_then(Value::as_array_mut).into_iter().flatten() {
                    version.as_object_mut().map(|version| version.remove("custom"));
                }
            }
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
                    let asked: pill_proto::SidebarPageActionRunArgs = crate::tool_args::from_args(args.clone()).map_err(shaped(name))?;
                    crate::sidebar_page_actions::thread_may_run(record, with.way, thread, &asked.page, &asked.action).await?;
                    crate::sidebar_page_actions::Asker::Thread(thread.clone())
                }
                _ => return Err("a page's action is run by the member viewing it or a thread that sees it: check it with `sidebar_page_action_preflight`".into()),
            };
            let asked: pill_proto::SidebarPageActionRunArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let actions = with.way.and_then(|way| way.page_actions.get()).ok_or("this hub runs no page's actions")?;
            // By the hub's local key alone once a device is paired, only an
            // action of the hub's own machine.
            actions.run(&asked.page, &asked.action, asked.args, asker, &with.shown).await
        }
        "sidebar_page.action_preflight" => {
            let asked: pill_proto::SidebarPageActionPreflightArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            // An approved action's check resolves its interpreter and its
            // dependencies on its machine.
            let held = crate::sidebar_page_actions::may_preflight(record, with.way, actor, &asked.page, asked.action.as_deref()).await?;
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
                held.allows(action.target_node.as_ref())?;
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

/// What `sidebar_page.read` answers of a page read by its sections: its
/// `outline`, one `section` with its text, and the whole of it only where
/// that is asked for too.
fn page_parts(content: &str, outline: bool, section: Option<&str>, html: bool) -> Result<serde_json::Map<String, Value>, String> {
    let parts = crate::sidebar_page_sections::Outline::of(content);
    let mut said = serde_json::Map::new();
    if outline {
        let (listed, more) = parts.listed();
        said.insert("outline".to_owned(), json!(listed));
        if more > 0 {
            said.insert("more".to_owned(), json!(more));
        }
    }
    if let Some(name) = section {
        said.insert("section".to_owned(), parts.section(name)?);
    }
    if html {
        said.insert("html".to_owned(), json!(content));
    }
    Ok(said)
}

// ---- A patch ----

/// The tool that edits part of a View's page: the hub's own, sent on as the
/// thread's `sidebar_page.upsert` of the page whole.
pub const PATCH_TOOL: &str = "sidebar_page_patch";
/// The command it is published with.
const PUBLISH: &str = "sidebar_page.upsert";

/// The tool, as a thread is offered it: never core (found with `tool_find`).
pub fn patch_spec() -> pill_proto::wire::ToolSpec {
    let text = |description: &str| json!({ "type": "string", "description": description });
    pill_proto::wire::ToolSpec {
        name: PATCH_TOOL.to_owned(),
        description: "Edit part of a View's page without sending the rest: each `find` becomes its `replace`, all or none, as a new version checked as any publish is. Read `outline` or a `section` with `sidebar_page_read` first.".to_owned(),
        input: crate::tools::compact_schema(json!({
            "type": "object",
            "properties": {
                "page": text("The View, `spg_…`."),
                "expected_version": { "type": "integer", "minimum": 1, "description": "The live version you read: refused if it moved on." },
                "note": text("What this version changes."),
                "onto": text("Start from this built-in version (`2.0.0`) as shipped, not the live page: send every edit to keep; any other page edit is dropped (slots merge)."),
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": pill_proto::SIDEBAR_PAGE_PATCH_EDITS_MOST,
                    "items": {
                        "type": "object",
                        "properties": {
                            "section": text("Its name in the `outline`; left out, the whole page."),
                            "find": text("Exact text, there once."),
                            "replace": { "type": "string" },
                        },
                        "required": ["find", "replace"],
                    },
                },
            },
            "required": ["page", "expected_version", "edits"],
        })),
        label: Some("Edit a View".to_owned()),
        reads: false,
    }
}

/// `sidebar_page_patch` by `thread`: the edits made here on the version it
/// read, and the page they make sent as its own `sidebar_page.upsert`, down
/// the one way every publish takes ([`crate::way_in::WayIn`]). It is linted,
/// held to its slots, run and weighed there as any other, so a patch does
/// nothing that publish may not; `shown` and `call` are the tool call's own,
/// as they are for that command.
///
/// The View is read only where the record would take this thread's publish
/// there: else the thread hears what a read of it would say.
pub async fn patch(way: &crate::way_in::WayIn, thread: &pill_proto::ThreadId, call: &str, shown: pill_proto::Shown, mut args: Value) -> Result<Value, (String, crate::tools::ArgsWrong)> {
    use crate::tools::{command_answer, command_id, refusal, take_idempotency_key, ArgsWrong};
    let failed = |error: String| (error, ArgsWrong::None);
    let key = take_idempotency_key(&mut args).map_err(|why| (why, ArgsWrong::Shape))?;
    let asked: pill_proto::SidebarPagePatchArgs = crate::tool_args::from_args(args).map_err(|err| (shaped(PATCH_TOOL)(err), ArgsWrong::Shape))?;
    asked.check().map_err(|why| (why, ArgsWrong::Refused))?;
    let actor = Actor::Thread { thread: thread.clone() };
    let id = command_id(thread, call, "sidebar_page.patch", key.as_deref());

    let (who, page, sent, now) = (actor.clone(), asked.page.clone(), id.clone(), way.clock.now());
    let found = way
        .record
        .read(move |store| {
            let target = pill_proto::SidebarPageUpsert { page: Some(page.clone()), ..Default::default() };
            if store.sidebar_page_publish_target(&who, &target)?.is_some() {
                if let Some(found) = store.find::<pill_proto::SidebarPage>(page.as_str())? {
                    return Ok(Ok((found, store.recorded(&sent)?)));
                }
            }
            Ok(Err(store.sidebar_page_read(&who, &SidebarPageReadArgs { page: Some(page), ..Default::default() }, now).err()))
        })
        .await
        .map_err(|err| failed(err.to_string()))?;
    let (live, again) = found.map_err(|why| {
        failed(match why {
            Some(pill_record::StoreError::Refused(rejected)) => refusal(&rejected),
            Some(why) => why.to_string(),
            None => "a pin has no page to edit, and no other View may be edited but where this thread may publish it".to_owned(),
        })
    })?;
    // Sent again, its answer lost: made on the version it was made on then,
    // so it is the same publish and the record answers as it did.
    let read = match asked.expected_version {
        version if version == live.version => Some(live.clone()),
        version if again => as_of(&live, version),
        _ => None,
    };
    let Some(read) = read else {
        return Err(failed(refusal(&Rejected::Conflict { reason: format!("the page is at version {} now: read it again", live.version) })));
    };

    let (pages, version) = (way.sidebar_pages.clone(), read.version);
    let made = tokio::task::spawn_blocking(move || patched(&pages, &read, asked)).await.map_err(|err| failed(err.to_string()))?;
    let (up, lines) = made.map_err(|why| (why, ArgsWrong::Refused))?;
    let up = serde_json::to_value(&up).map_err(|err| failed(err.to_string()))?;
    let applied = Box::pin(way.send_shown(shown, actor, Some(id), PUBLISH, up, Vec::new())).await.map_err(|rejected| failed(refusal(&rejected)))?;
    let mut answer = command_answer(&applied);
    answer["lines"] = json!(lines);
    if matches!(applied.output, pill_proto::Output::SidebarPage { version: now, .. } if now == version) {
        answer["note"] = json!("the edits change nothing: no new version");
    }
    Ok(answer)
}

/// A View as it was at one of its kept versions: its page and that one's kit,
/// its slots, its actions and what it was made of. None where that is not kept.
pub(crate) fn as_of(page: &pill_proto::SidebarPage, version: u32) -> Option<pill_proto::SidebarPage> {
    let kept = page.kept(version)?.clone();
    let mut was = page.clone();
    was.versions.retain(|one| one.version <= version);
    was.origin = kept.origin.or_else(|| page.origin.clone().map(|origin| pill_proto::SidebarPageOrigin { state: kept.origin_state.unwrap_or(origin.state), ..origin }));
    was.kit_version = kept.kit_version.unwrap_or(page.kit_version);
    (was.version, was.bundle_sha256, was.contracts, was.actions) = (version, kept.bundle_sha256, kept.contracts, kept.actions);
    Some(was)
}

/// What is left to do where a View's slots cannot be merged by themselves.
const ONTO_WHOLE: &str = "publish the page whole with `sidebar_page_upsert`, its `contracts` and `takes_update`";

/// The publish a patch makes of a View as it was read, and the lines each
/// edit is on in it: the live page with the edits made, or (`onto`) the
/// built-in version named, as it ships, with these edits alone. Onto that go
/// the View's own slots too, merged with that version's by name as an update
/// merges them ([`crate::stock_view_merge`]): the page it ships reads its own.
pub(crate) fn patched(pages: &SidebarPages, page: &pill_proto::SidebarPage, asked: pill_proto::SidebarPagePatchArgs) -> Result<(pill_proto::SidebarPageUpsert, Vec<[usize; 2]>), String> {
    use crate::stock_view_merge::{merge, Side};
    let onto = asked.onto.as_deref().map(str::trim).filter(|version| !version.is_empty());
    let mut up = pill_proto::SidebarPageUpsert { page: Some(asked.page), expected_version: Some(asked.expected_version), note: asked.note, takes_update: onto.map(str::to_owned), ..Default::default() };
    let html = match onto {
        None => pages.bundle(&page.bundle_sha256).ok_or_else(|| format!("the bundle of version {} is not kept on this hub: publish the page whole with `sidebar_page_upsert`", page.version))?,
        Some(version) => {
            if !pages.updates_edited() {
                return Err(STOCK_VIEW_EDITS_NOT_OFFERED.to_owned());
            }
            let spec = update_named(pages, "onto", version, page.origin.as_ref(), page.project.is_none())?;
            let theirs = spec.contracts();
            match page.base_contracts() {
                Some(base) => {
                    let side = |slots| Side { html: "", slots };
                    let merged = merge(side(base), side(&page.contracts), side(&theirs));
                    let Some((_, slots)) = merged.result else {
                        let names: Vec<String> = merged.clashes.iter().filter_map(|clash| clash.name.as_ref()).map(|name| format!("`{name}`")).collect();
                        return Err(format!("`onto`: this View and {version} each changed the slot {}: {ONTO_WHOLE}", names.join(", ")));
                    };
                    up.contracts = Some(slots).filter(|slots| *slots != page.contracts);
                }
                // With nothing kept of the slots it was made with, whose is
                // whose is not known: only the same ones need no telling apart.
                None if page.contracts == theirs => {}
                None => return Err(format!("`onto`: the slots this View was made with are not kept on this hub, so its own cannot be told from those of {version}: {ONTO_WHOLE}")),
            }
            spec.html.to_owned()
        }
    };
    let made = crate::sidebar_page_sections::patch(&html, &asked.edits, onto)?;
    up.html = Some(made.html);
    Ok((up, made.lines))
}

/// Views' badges and icons of their own (`pill_proto::features`): where the
/// hub does not offer them no screen draws either, so neither the guide nor
/// a tool says anything of them.
pub const VIEW_BADGES_FEATURE: &str = "sidebar_view_badges";

/// Views' third kit (`pill_proto::features`): where the hub does not offer
/// it no View that needs it is published, and the guide and the lint are kit
/// 2's. One made before still opens.
pub const VIEWS_KIT_3_FEATURE: &str = "views_kit_3";

/// Web pages opened from a View (`pill_proto::features`): where the hub does
/// not offer it the app opens none, and the guide has a View copy the address.
pub const VIEW_OPEN_LINKS_FEATURE: &str = "view_open_links";

/// Views' settings (`pill_proto::features`): where the hub does not offer
/// them none is changed, whoever asks, and a read and the guide say nothing
/// of them. A block a View declares them in is held to its rule either way.
pub const VIEW_CUSTOMIZE_FEATURE: &str = "view_customize";

/// An edited built-in View's updates, and Reset to built-in
/// (`pill_proto::features`): where the hub does not offer them no edited View
/// is listed among the updates, none is reset, and no publish `takes_update`.
pub const STOCK_VIEW_EDITS_FEATURE: &str = "stock_view_edits";

/// The refusal to each of those there.
pub const STOCK_VIEW_EDITS_NOT_OFFERED: &str = "this hub does not offer an edited built-in View's updates, or a reset";

/// The brands a View's icon may be, sorted: each built-in integration's own
/// mark, by its folder, and the few no integration carries
/// ([`pill_proto::PAGE_ICON_BRAND_EXTRAS`]). Read from what this hub was
/// built with, so a new integration's is here with no list to keep.
pub fn brand_icons() -> &'static [&'static str] {
    static BRANDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    BRANDS.get_or_init(|| {
        let mut brands: Vec<&'static str> = crate::integrations::built_in_folders().chain(pill_proto::PAGE_ICON_BRAND_EXTRAS.iter().copied()).collect();
        brands.sort_unstable();
        brands.dedup();
        brands
    })
}

/// Whether an icon's file is an SVG: by its name, or by how its text begins
/// (a byte order mark and space passed over). Anything else is held to be a
/// picture, by its bytes ([`crate::pictures::Pictures::check`]).
pub fn is_svg_file(name: &str, bytes: &[u8]) -> bool {
    let named = name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"));
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start();
    named || text.starts_with(b"<svg") || text.starts_with(b"<?xml")
}

/// `sidebar_page.guide`: how to build a page, whole (`badges`: whether this
/// hub offers Views' badges and icons of their own; `links`: whether it has
/// them open web pages; `kit`: the newest kit it offers).
fn guide(badges: bool, links: bool, kit: u32) -> Value {
    let rules: Vec<Value> = crate::sidebar_page_lint::RULES
        .iter()
        .map(|rule| {
            let fix = crate::sidebar_page_lint::fix_of(rule, kit);
            // Where a setting may be put, but for the badge where none is offered.
            json!({ "rule": rule, "fix": if badges { fix.to_owned() } else { fix.replace(BADGE_PLACE_SAID, " or layout") } })
        })
        .collect();
    let mut said = json!({
        "guide": guide_said(badges, links, kit),
        "kit": kit,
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
    });
    if badges {
        said["brand_icons"] = json!(brand_icons());
    }
    if kit >= 3 {
        // `<pill-icon>` alone draws these, beside `icons`.
        said["kit_icons"] = json!(pill_proto::SIDEBAR_PAGE_KIT_ICONS);
    }
    said
}

/// What [`GUIDE`] says of badges and icons of a View's own, beside the
/// section `Icons and badges`: each written there once, and left out with
/// it where the hub does not offer them.
const BADGES_SAID: [&str; 3] = [
    "- `pill.badge?.set({ count?, tone?, icon?, label? })` and `pill.badge?.clear()`:",
    "interface Badge {",
    "  badge: {\n    set(badge: Badge): Promise<null>;\n    clear(): Promise<null>;\n  };",
];

/// What [`GUIDE`] says under kit 3 of a web page: that a View opens none, and
/// what is said instead where the hub has them opened
/// ([`VIEW_OPEN_LINKS_FEATURE`]).
const WEB_PAGE_SAID: [&str; 2] = [
    " (never a web page: copy its address with `pill.clipboard.write`, under a `link` icon)",
    ", or in a press a web page (`kind: \"url\"`, `id` its `https://` address; `true` once allowed)",
];

/// [`guide_text`] where the hub has Views open web pages. Kit 2's says
/// nothing of them, so it is the same.
pub fn guide_text_with_links(kit: u32) -> String {
    let [never, opened] = WEB_PAGE_SAID;
    guide_text(kit).replacen(never, opened, 1)
}

/// The guide as this hub gives it, for the newest `kit` it offers: whole, or
/// without a word of badges and icons of a View's own; `links`: with how a
/// View opens a web page.
fn guide_said(badges: bool, links: bool, kit: u32) -> String {
    let whole = if links { guide_text_with_links(kit) } else { guide_text(kit) };
    if badges {
        return whole;
    }
    let mut said = match whole.split_once("## Icons and badges\n") {
        Some((before, rest)) => format!("{before}## {}", rest.split_once("\n## ").map_or("", |(_, after)| after)),
        None => whole,
    };
    for part in BADGES_SAID {
        if let Some((before, rest)) = said.split_once(part) {
            said = format!("{before}{}", rest.split_once('\n').map_or("", |(_, after)| after));
        }
    }
    said.replace(", `sidebar_page.badge_set`", "")
}

/// The badge as a place for a setting, as the `customize` rule's fix says it.
const BADGE_PLACE_SAID: &str = ", layout or badge";

/// What [`GUIDE`] says of a View's settings, in its lint rules.
const CUSTOMIZE_SAID: &str = " Settings: customize.";

/// The guide's answer where the hub does not offer Views' settings
/// ([`VIEW_CUSTOMIZE_FEATURE`]): the same without a word of them.
fn without_customize(mut said: Value) -> Value {
    if let Some(text) = said["guide"].as_str() {
        said["guide"] = json!(text.replacen(CUSTOMIZE_SAID, "", 1));
    }
    if let Some(rules) = said["lint_rules"].as_array_mut() {
        rules.retain(|rule| rule["rule"] != "customize");
    }
    said
}

/// How to change a View there is (`sidebar_page.guide` with `part`), read when
/// it is needed: the guide itself is full. `settings`: whether this hub offers
/// Views' settings; `updates`: whether it offers an edited built-in View's
/// updates. Not a word is said of either where it does not.
fn customize_guide(settings: bool, updates: bool) -> String {
    let when = |on: bool, text: &'static str| if on { text } else { "" };
    CUSTOMIZE_GUIDE
        .replace("{{block}}", when(settings, "`pill-customize` (the settings block), "))
        .replace("{{setting}}", when(settings, "- **A setting**, where the View has one: `sidebar_page_read` says them under `customize`, and `sidebar_page_customize` chooses for everyone who sees the View. No new version, and a built-in View stays built in.\n"))
        .replace("{{onto}}", when(updates, "- `onto: \"2.0.0\"` starts from that version of the built-in View as this hub ships it, not from the live page: send every edit of the member's to keep, as any other is dropped. Each `find` is text of that version, which `sidebar_page_read` does not show. Slots the member changed are kept, and its new ones come with it.\n"))
        .replace("{{prefer}}", when(settings, "- **A setting before a rewrite.** Asked twice to change the same thing, give it a control in the `pill-customize` block (the `customize` lint rule says its shape).\n"))
}

/// [`customize_guide`], but for what only some hubs offer.
const CUSTOMIZE_GUIDE: &str = r#"# Changing a View

Make the lightest change that does it:
{{setting}}- **`sidebar_page_patch`**: part of the page. You read and send that part alone.
- **`sidebar_page_upsert`** with the whole `html` or a `path`: a new design, or the View's `actions` or `contracts`, which a patch leaves as they are.

## Read a part
- `sidebar_page_read` with `outline: true` answers each section's `name`, `kind`, `lines`, `bytes` and `hash`, and the live `version`. A section whose `hash` is as it was has not changed.
- With `section: "drawDetail"` it answers that one's text. Read `html` only to redo the page.
- A section is what the page marks, and what it does not is found: {{block}}`#rows` (an element's `id`), `.row` (style rules in a row that begin with that class; `css`: with none), `drawDetail` (what a script declares at its top) and `mount()` (a long call there). The second of a name is `name~2`.

## Patch it
```json
{ "page": "spg_…", "expected_version": 7, "note": "Add an Owner column",
  "edits": [{ "section": "drawDetail", "find": "[\"State\", r.state]", "replace": "[\"State\", r.state], [\"Owner\", r.owner]" }] }
```
- `find` is the page's exact text, spaces and line ends too, there once in its section (in the page, with none named). To add, find what it goes beside and say that again in `replace`.
- Every `find` is looked for in the page as you read it, not as another edit leaves it. All land or none does: a refusal says which edit, and whether it matched 0 times or more than once.
- `expected_version` is the live version you read. Refused as moved on, somebody published since: read the sections again and patch that.
- At most 32 edits and 256 KiB.
{{onto}}- The page is then published whole, as `sidebar_page_upsert` would: linted, run, and live at once as a new version. The answer has that version and the `lines` each edit is on now.

## Write one that is easy to change
- **Mark its parts**: `/*columns:begin*/ … /*columns:end*/` in a script or a style, `<!--list:begin--> … <!--list:end-->` in the markup. A name is lower-case letters, digits and `-` (32 at most, a letter first), once in the page, never one part inside another.
- **What people change comes first**: tabs, sorts, columns, sections and labels as lists at the top of the script, before any function. Another tab is then one line.
{{prefer}}- **The kit's helpers before your own drawing**, and named functions at the top of the script, so each is a section.
"#;

/// `text` as `kit` says it: what `{{2}}…{{/2}}` holds under kit 2,
/// `{{3}}…{{/3}}` under kit 3, all else as it is. No span holds another.
fn kit_said(text: &str, kit: u32) -> String {
    let (own, other) = if kit >= 3 { ("3", "2") } else { ("2", "3") };
    let mut said = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(&format!("{{{{{other}}}}}")) {
        said.push_str(before);
        rest = after.split_once(&format!("{{{{/{other}}}}}")).map_or("", |(_, after)| after);
    }
    said.push_str(rest);
    said.replace(&format!("{{{{{own}}}}}"), "").replace(&format!("{{{{/{own}}}}}"), "")
}

/// The guide whole, for a hub that offers `kit`: [`GUIDE`] with what
/// `pill.call` carries written in from the bridge's own lists, so it never
/// says more than the bridge does, and under kit 3 how to compose.
pub fn guide_text(kit: u32) -> String {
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
    kit_said(GUIDE, kit).replace("{{compose}}", &format!("{GUIDE_COMPOSE}```html\n{GUIDE_SKELETON}```\n")).replace("{{pill.call}}", &call)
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

/// How to compose a View on kit 3, said in [`GUIDE`] before any signature;
/// then [`GUIDE_SKELETON`].
const GUIDE_COMPOSE: &str = r#"## Compose (kit 3)
Take the shape that fits. Never open with a row of number cards.
- **Workbench**: many things, one open at a time (pull requests, tickets, leads, runs): `<main class="u-page u-wb">`, a `groupedList`, a detail with `tabs`, `layout: "full"`.
- **Ledger**: rows compared by their columns (invoices, assets): `filterBar` and `dataGrid`, `layout: "full"`.
- **Board**: things moving through stages: `kanban`, `layout: "full"`.
- **Readout**: a few numbers watched over time: one chart over its table, `layout: "wide"`.
- **Log**: something written daily: a short form over its last entries, `layout: "reading"`.

To look native:
1. Group by what to do next: `Needs attention` first, done last.
2. A row is an icon in its tone, a title, and one line of facts (`web#203 · 1 check failed · +123 −12`), never the group's name. A short time ends it (`pill.ui.ago`).
3. A hue is a meaning, always beside an icon or a word: `data-tone="ok|warn|fault|info|merged|muted"`. Colour only what needs a look.
4. Counts and labels, never a sentence: `3 failed · 12 passed`.
5. One strong button (`.pri`) at most, for what to do next. The rest are plain, or icon buttons (`.u-ib`) in a bar. A composer is one `.u-panel` holding its `textarea.u-input` and buttons.
6. No cards round a list, a pane or a section: space and one hairline part them.
7. Draw empty, loading and failed too: `.u-empty` with the one thing to do, `.u-sk`, `.u-fail` with Try again. No match: say so, offer Clear, empty the detail.
8. Look at 1440, 834 and 390 wide, Dark and Light.

### A workbench to start from
Publish it as is, then make its rows, groups and tabs the member's own. On Home, name a `project` in its feed's `filter`, or it spans all.
"#;

/// The workbench the guide gives to start from: it is published as it is,
/// and works, over the project's items.
pub const GUIDE_SKELETON: &str = r#"<main class="u-page u-wb">
  <div id="wb">
    <section class="u-split-list u-pane" aria-label="Work">
      <div class="u-bar"><div id="show"></div><span class="u-grow"></span><button type="button" class="u-ib" id="new" aria-label="New item"><pill-icon name="plus"></pill-icon></button></div>
      <div class="u-pane-body"><div id="list"></div></div>
    </section>
    <section class="u-split-detail u-pane" aria-label="Item">
      <div class="u-bar"><button type="button" class="u-ib u-bar-back" aria-label="Back to work"><pill-icon name="chevron-left"></pill-icon></button><h2 class="u-bar-t" id="title">Pick an item</h2></div>
      <div class="u-bar" data-foot><div id="tabs"></div><span class="u-grow"></span><div class="u-acts"><button type="button" class="u-btn soft" id="talk">Discuss</button><button type="button" class="u-btn" id="open">Open</button></div></div>
      <div class="u-pane-body" data-pad><div id="about"><p id="body" class="u-prose"></p><div id="agent"></div></div><dl id="facts" class="u-insp-kv" hidden></dl></div>
    </section>
  </div>
</main>
<script>
const $ = (id) => document.getElementById(id);
const KIND = { stuck: ["Needs attention", "alert-circle", "fault"], working: ["In progress", "loader", "warn"], open: ["Open", "clock", "muted"], later: ["Later", "pause", "muted"] };
const kindOf = (r) => (r.stuck ? "stuck" : r.claim ? "working" : r.state === "later" ? "later" : "open");
const HELD = { agent: "An agent", member: "A person", outside: "Someone outside", time: "Waiting", system: "Pill", none: "Nobody" };
const fact = ([k, v]) => { const d = document.createElement("div"), t = document.createElement("dt"), w = document.createElement("dd"); t.textContent = k; w.textContent = v; d.append(t, w); return d; };
let rows = [], at = null, all = false, none = "Loading";
const split = pill.ui.splitPane($("wb"), { label: "work", fill: true, size: 42, stack: 720 });
const list = pill.ui.groupedList($("list"), { label: "Work", groups: [], follow: true, empty: none, onSelect: (id) => { at = id; draw(); split.show("detail"); } });
pill.ui.tabs($("show"), { label: "Show", tabs: [{ id: "open", label: "Open" }, { id: "all", label: "All" }], onChange: (t) => { all = t === "all"; draw(); } });
pill.ui.tabs($("tabs"), { label: "Item", tabs: [{ id: "about", label: "Overview", panel: $("about") }, { id: "facts", label: "Details", panel: $("facts") }] });
const agent = pill.ui.agentActivity($("agent"), { label: "Agent", thread: null });
let shownBody = null;
function draw() {
  const shown = rows.filter((r) => all || r.state === "open"), r = shown.find((x) => x.id === at) || shown[0];
  at = r ? r.id : null;
  list.update({ selected: at, empty: none, groups: Object.entries(KIND).map(([id, [label, name, tone]]) => ({ id, label, rows: shown.filter((x) => kindOf(x) === id).map((x) => ({ id: x.id, title: x.title, icon: { name, tone, label, spin: id === "working" }, meta: x.stuck ? [x.stuck.reason] : [], at: x.stuck ? x.stuck.at : undefined })) })) });
  $("title").textContent = r ? r.title : none;
  agent.update({ thread: r && r.claim ? r.claim.thread : null });
  $("facts").replaceChildren(...(r ? [["State", KIND[kindOf(r)][0]], ["Held by", HELD[r.holder?.kind] || "Pill"]].map(fact) : []));
  if (!r || shownBody === at) return;
  shownBody = at; $("body").textContent = "";
  pill.call("record.rows", { collection: "items", id: at, fields: ["body"] }).then((a) => { if (shownBody === r.id) $("body").textContent = a.answer.rows[0].body; }).catch(() => {});
}
$("open").addEventListener("click", () => at && pill.open({ kind: "item", id: at }));
$("talk").addEventListener("click", () => { const r = rows.find((x) => x.id === at); if (r) pill.discuss({ title: r.title, facts: [["Item", r.title]] }); });
$("new").addEventListener("click", () => pill.discuss({ title: "New item", prompt: "What needs doing?" }));
pill.data.subscribe("items", { filter: { state: ["open", "later"] }, sort: "-rev", fields: ["id", "title", "state", "holder", "claim", "stuck", "rev"] }, (c) => { none = "Could not load"; if (Array.isArray(c)) { rows = c[c.length - 1]; none = "Nothing open"; } draw(); });
pill.ready();
</script>
"#;

/// How to build a View (and pin a deliverable), as `sidebar_page_guide`
/// gives it, but for what [`guide_text`] writes in: what `pill.call` carries
/// (`{{pill.call}}`), how to compose on kit 3 (`{{compose}}`), and which
/// words are a kit's own (`{{2}}…{{/2}}` where the hub offers kit 2,
/// `{{3}}…{{/3}}` where it offers kit 3; [`kit_said`]).
pub const GUIDE: &str = r#"# Views (kit {{2}}2{{/2}}{{3}}3{{/3}})

A View is a small tool the member's agents build on demand and pin to a project's sidebar (or Home's). The tools keep their names (`sidebar_page_*`).

## When to make one
- Make one when the member asks, or says yes to your suggestion.
- Asked for one outright, build and publish it right away, from project data, `pill.store` or a clean `.u-empty` state. No matching record, or an integration not connected yet, is a follow-up to mention, never a reason to wait.
- Suggest one only for a durable, project-core tool: it replaces an external server or tool, gets used daily or weekly, or is a live or scheduled operational view. Never for a one-off review, a test, a preview or a diff. Suggest at most once per artifact and remember a no. To suggest, publish with `status: "draft"`: it stays off the sidebar until the member pins it.
- A project's View by default.
- Home Views (`home: true`) are first-class: the member's personal mini-apps (calorie, workout, habit and finance trackers) and dashboards that span projects. Keep their personal data in `pill.store` with `{ scope: "member" }`.

{{3}}{{compose}}
{{/3}}## Pinning deliverables
- Pin a lasting deliverable (a report, a deck, a model) rather than rebuilding it as a View: `sidebar_page_upsert` with `deliverable: "del_..."` and no `html` or `actions`. `slug`, `title` and `icon` are optional, taken from the deliverable's name and type, except the slug on Home or another project's sidebar: an opaque `del-…` (use the slug the upsert returns). `project` or `home: true` says which sidebar.
- Pinning the same deliverable again on that sidebar is the same pin. Only a deliverable you may see is pinned, never an archived one, and never into or out of a sealed compartment.
- Suggest a pin (`status: "draft"`) only for a long-lasting, human-facing, valuable deliverable the member returns to; never a one-off log, diff, test output or preview.
- A pin opens the deliverable: it has no store, datasets, actions or versions. Rename, move or hide it as any View. Unpinning (`sidebar_page_delete`, the member's) removes the pin alone: the deliverable is kept.
- A project wiki doc pins the same way, to its own project's sidebar alone: `wiki_page: "wk_..."` (title from the doc, icon `book-open`). Not `wiki_pin`: this pin never puts the doc in agents' prompts.

## Publish
`sidebar_page_upsert` with `slug` (kebab-case, unique on its sidebar), `title` (the sidebar label: at most 24 characters, no "Dashboard" suffix, no project name), `icon` (one of `icons`), `layout` (`reading` 760px for forms, `wide` 960px for dashboards and trackers, the default; {{2}}`full` only for Kanban boards and dense grids{{/2}}{{3}}`full` as Compose says{{/3}}) and `html`: one pre-bundled `index.html`, 2 MiB at most, every script and style inline, every asset a `data:` URI. Built and tested a bundle? Send its `path` instead (relative, in your folder; absolute, any file your thread may read), read byte for byte: `expected_sha256` refuses any other bundle. The same `slug` (or `page`) publishes a new version, live at once. It is linted first: a problem says the line, the rule and the fix. Rename, re-icon, move or reorder with `sidebar_page_update_meta`; hide with `sidebar_page_archive`; bring back an older version with `sidebar_page_revert` (as a new version). After a member reports a broken View, read `sidebar_page_diagnostics`{{2}}, then `sidebar_page_read` with `html: true`, fix and publish again.{{/2}}{{3}} and fix it. To edit part of a View: `sidebar_page_guide` with `part: "customize"`.{{/3}}

## Icons and badges
- A View's icon is the first of these that fits:
  - It is about one outside service or platform (GitHub, Slack, Stripe): that brand's mark, `custom_icon: { kind: "brand", brand: "github" }`, any of `brand_icons`.
  - It is general work (a board, a budget, a calendar): the standard `icon` that fits, alone.
  - The member asks for one of their own, or no other fits: a file in your folder, `custom_icon: { kind: "file", path: "icon.svg" }`. A square SVG (under 8 KiB, only shapes and plain paints; `currentColor` follows Dark and Light), PNG, JPEG, GIF or WebP (1 MiB at most). `{ kind: "svg", svg }` sends the SVG's text itself.
- Say the standard `icon` too: it stands in wherever the other cannot be drawn. `custom_icon: { kind: "none" }` goes back to it. Pinned deliverables and wiki docs take them too.
- A badge says how much waits in the View, at the end of its sidebar row and in All views. `sidebar_page_badge_set` sets it from an agent or a routine (`badge: { count: 4, label: "Pull requests to decide" }`), `pill.badge?.set` from the View itself; it stays until it is set again.
  - `attention` (the default), a filled pill, only for what waits on the member: a `count`, one of `icons`, or both. Count down as they decide, and clear it at 0 (`count: 0`, or `badge` left out).
  - `neutral`, plain digits, for a total worth seeing that asks nothing.
  - Leave it off when nothing is worth counting. Past 99 it reads `99+`; `label` says what is counted, in its tooltip and to a screen reader. A pin has none.

## The canvas
- The host draws the title bar, the menu and the skeleton; your page starts below them. No `<h1>` (start at `<h2>`), no back button{{3}} but a pane's own `.u-bar-back`{{/3}}.
- Wrap content in `<main class="u-page">` (it owns the `--u-gutter`). One vertical scroll{{3}} (in a `.u-wb` page, each pane's own){{/3}}. Put buttons that must stay reachable in `<div class="u-actionbar">`; the host keeps it above the keyboard and safe areas (`--u-kb`, `--u-safe-b`).
- `<html>` carries `data-frame="desk|phone"` and `data-pointer="fine|coarse"`. A tablet with the sidebar open is still `desk`, about 500px wide: reflow grids and calendars by `.u-page`'s own width (`@container u-page (max-width: …)`), never by `data-frame` alone.
- A calendar or schedule keeps its month or period switcher (`.u-seg`) at every width. Under `@container u-page (max-width: 640px)`, and on a phone, a compact agenda takes the 7-column month grid's place: date headings over `.u-list` rows, {{2}}or `pill.ui.timeline`{{/2}}{{3}}`pill.ui.timeline` or a `groupedList`{{/3}}, never a dense table. Dates stay short, on one line (`white-space: nowrap`).
- Call `pill.ready()` once your first view is drawn: until then the host shows its skeleton, and after 5 s without it offers Roll back and Fix with agent.

## pill-kit.css (kit {{2}}2{{/2}}{{3}}3{{/3}})
Loaded for you; never link a stylesheet or a font. Its tokens follow Dark and Light live: write `var(--u-…)` or `currentColor`, never a color literal (a `var(--x, #fff)` fallback is a literal too).
- Surfaces and ink: `--u-ground` (the page), `--u-panel` (one step up), `--u-step` (a second step, the most), `--u-rule` (hairlines), `--u-text`, `--u-text-2` (secondary), {{2}}`--u-fault`, `--u-ok`, {{/2}}`--u-focus`, `--u-select`.{{2}} Never nested cards.{{/2}}
{{3}}- Inks: `--u-ok` (passed, ready), `--u-warn` (running, behind), `--u-fault` (failed, blocked), `--u-info` (waiting on someone), `--u-merged` (landed), `--u-added` and `--u-deleted` (`+N`, `−N`); `--u-text-3` for delimiters and durations, on the ground or a panel.
- Tints, their grounds: `--u-tint-ok`, `--u-tint-warn`, `--u-tint-fault`, `--u-tint-info`, `--u-tint-merged`, `--u-tint-added`, `--u-tint-deleted`.
{{/3}}- Layout and metrics: `--u-safe-b`, `--u-kb`, `--u-gutter`, `--u-row`, `--u-tap`, `--u-fs`, `--u-fs-input` (a field's own size: never raise it to 16px, the app never zooms into one).
- Type and radii: `--u-sans`, `--u-mono`, `--u-r`, `--u-r-s`, `--u-r-pill`. A radius is one of those, or 0, 6px, 8px, 12px, 16px, 999px, 9999px or 50%.
- Primitives: `.u-page`, `.u-list` of `.u-row`s, `.u-btn` with `.pri` (or `data-kind="pri"`), `.quiet` or `.danger`, `.u-input`, `.u-seg` (a segmented switch), `.u-table` with `data-prio="1|2|3"` on each `<th>` and `<td>` (`3` shows only in `layout: "full"` past 960px, `2` past 720px, neither on a phone; at 560px or less, or on a phone, rows become stacked cards unless 2+ `.u-num` columns show), never a plain `<table>`, `.u-num` (tabular mono, right-aligned, true minus, never red or green), `.u-chip` (text only), `.u-empty`, `.u-sk` (skeleton), `.u-actionbar`, and `<pill-icon name="…">` with the icon names below.
- Rows and cards: `.u-list` draws the hairlines between the `.u-row`s straight in it, so add no `border-bottom`: the round corners of a row to press or choose bend it. Two lines go in one `.u-two` straight in the row, the second a `.u-sub`: more room, and 12px corners where it has any. A card is a `.u-panel`, never a box of your own: switches, fields and rows in it take their tones from it.
- A Kanban board (`.u-kanban`) is the exception: a column is a `.u-kcol[data-col]`, a card a `.u-kcard[data-id]`, all that `pill.ui.kanban` finds (a `.u-panel` there sinks into the column). A `.u-seg.u-kanban-seg` of `[data-col]` buttons in it switches a phone's one column.
{{2}}- Helpers (their signatures in the contract below): `pill.ui.virtualTable` for long tables, `pill.ui.num` to format a number, `pill.ui.kanban` (desktop columns, a phone `.u-seg`; `.moveTo(cardId)` for a keyboard or menu move). Kit 2: `pill.ui.filterBar(el, { label, tabs, count, onChange })` (search, state tabs, live count, Clear), `pill.ui.dataGrid(el, { label, columns, rows, selected, onSelect })` (one Tab stop, arrows, Enter; phone row cards), `pill.ui.splitPane(el, { label })` over a `.u-split-list` and a `.u-split-detail` (an adjustable separator; a phone shows one, with Back), `pill.ui.diffViewer(el, { label, before, after })` (escaped, Removed and Added said in words) and `pill.ui.timeline(el, { label, events })`.
{{/2}}{{3}}- Workbench: a `.u-pane` is `.u-bar`s over one `.u-pane-body` (`data-pad` insets words). In a bar: `.u-bar-t` (the title), `.u-grow` (the room), `.u-ib`, `.u-bar-back` (Back, shown while one pane is). `data-foot` puts a bar's `.u-acts` at a phone's foot.
- Parts: `.u-tone[data-tone]` (a word), `.u-chip[data-tone]` (`data-tint`: on its tint, two at most in a header), `.u-diffstat` (a `.u-add` and a `.u-del`), `.u-tally` (counts, worst first, an empty `.u-sep` between), `.u-isec` (a section: `.u-isec-h`, `.u-isec-t`), `.u-avatar`, `.u-ago`, `.u-prose` (words to read), `.u-insp-kv` (a `dl` of facts), `.u-dim`.
- Icons: a `<pill-icon>` takes the 54 in `kit_icons` too; a View's own `icon` never does. `data-tone` inks it, `data-spin` turns a `loader`, `size="14"` sits beside words, `label` says it aloud unless its word stands by. One sign a state: `check-circle` passed, `alert-circle` failed, `loader` running, `clock` queued, `pause` waiting, `skip` skipped, `git-pr-draft` draft, `git-merge` merged, `git-pr-closed` closed.
- Helpers, on `pill.ui`, signed below: `num`, `virtualTable`, `kanban`, `filterBar`, `dataGrid`, `diffViewer`, `timeline`; `splitPane` over a `.u-split-list` and a `.u-split-detail`; kit 3's `groupedList`, `tabs`, `splitButton`, `checksLedger`, `agentActivity`, `patchViewer`, `ago`.
- **Kit 3 only**: every tint and `data-tint`, `data-spin`, the inks above but `--u-ok` and `--u-fault`, every `data-tone` but `fault`, `kit_icons`, kit 3's seven helpers, a menu's `anchor` and `"-"`, and the Workbench and Parts classes but `.u-grow`, `.u-chip` and `.u-insp-kv`. Using one stamps `kit_version: 3`: an older app stops opening it.
{{/3}}- No orange anywhere (it is the pill.dev logo's alone), no emoji.

## pill.charts (colorless)
`pill.charts.bar(el, spec)` (or `.stackedBar`, `.line`, `.sparkline`, `.render(el, spec)`). At most 3 series, told apart by tone and dash, labelled directly (no legend). A fixed readout line shows the value under the pointer. No pie, donut, gauge or filled area.
- `from`: a number the value axis always reaches. `from: 0` stands a `line` or `sparkline` of 5, 6, 7 on zero instead of filling the height with the change; bars reach zero anyway.
- `partialFrom`: the index, from 0, of the first period still in progress (`labels.length - 1` for today). A line is dashed into it and ends in an open ring; its bars are tinted with a dashed edge: still one series, each value said once.
- Gridlines are whole numbers with `decimals: 0`, and with no `decimals` where every value (and `from`) is whole. Give `decimals: 1` or more for fractional ones.

## window.pill
{{pill.call}}
- `pill.data.list(collection, opts?)` and `pill.data.subscribe(collection, opts?, cb)`: rows read through the hub with `record.rows` under this View's own scope, its collections and fields as `record.rows` under `pill.call` says; `subscribe` polls while the View is visible and notifies on change. The hub answers a `filter`'s `state` (asks and notices are the open ones unless it names another, or `all`) and `project` (its id) over the whole collection{{3}}, and an `id` (`filter: { id }`, beside those too) with that one row you may see, in any state, never a closed item{{/3}}; the app then follows `next_cursor` for at most 5 pages near 4 KB each (1000 rows) and applies the rest of `filter`, `sort` and `limit` to those before the View is handed any. A list of states (`state: ["open", "answered"]`, at most 16) is one such read each, with its own 5 pages: unsorted, the rows come grouped by state, in the order listed. Without `fields`, rows are `brief`, and `filter` and `sort` take only a brief row's keys; `fields` names the keys of a whole row to give instead (a name no whole row has is refused; `subscribe` tells `cb` the `FeedError` and ends), and with it `filter` and `sort` may use any key of a whole row. An app not yet updated refuses `fields` with `bad_args`. Past 5 pages the rest is left out silently: for every row, follow `next_cursor` with `pill.call("record.rows", …)` instead.
- `pill.store`: the View's own state, shared by everyone who sees it, compare-and-set per key (an agent's: `sidebar_page_store_get` / `sidebar_page_store_set` with `expected_rev`). In `pill.store.set(key, value, { expectedRev? })`, `expectedRev` is the key's own `entry_rev` (0: not set), never `rev` (the hub's revision). Add `{ scope: "member" }` to any `pill.store` call for the viewing member's own state instead: synced across their devices, never read or written by another member or an agent.
- `window.localStorage` works as in a browser, kept in the viewing member's own store of this View and synced live across their devices (another device's change fires `storage`), for non-secret UI state only (filters, folded sections, the last tab), never a token or a password. A key is 1 to 120 characters with no control character (else `setItem` throws `TypeError`); a value is at most 64 KiB as JSON; at most 500 keys and 256 KiB together, keys and values (else `QuotaExceededError`). These are apart from `pill.store`'s own 500 member keys. `window.sessionStorage` lasts while the View stays open and is never synced.
- `pill.auth.status`, `.connect`, `.disconnect`, `.subscribe`: the viewing member signs in once, in a sheet Pill draws (never a form of the View's own): their credentials stay encrypted on their Pill Hub, never readable by this View's code, nor by another member or an agent. `provider` is 1 to 64 of `a-z`, `0-9`, `_` and `-`; `scope` is `page` (this View only, the default) or `workspace` (all their Views; refused for a View in a sealed project); `loginUrl` (`https://` only) is the provider's own page the sheet links to. Use the sign-in only through an action's `auth_refs`.
- `pill.actions.cached`, `pill.actions.run`, `pill.actions.subscribe`: a named dataset, its content in `data`, how fresh in `state`, filled by an action or pushed by an agent or routine with `sidebar_page_dataset_put` (`data`, `path` or `attachment`). `run` of an action with a `dataset` answers no `data`: read it with `cached`; one without answers `{ state: "ran", data, ms }`.
- `pill.files`: `list` and `read` answer in the envelope of a `pill.call` read, `{ tool, read: true, answer }`: a folder's entries at `answer.page.entries` (each `{ name, kind, size, modified, hidden }`, `kind` one of `file`, `folder`, `link` or `other`; `answer.page.after` when there are more), a file's content at `answer.piece.text` (`answer.piece.base64` when it is not text; at most 256 KiB a read, from `answer.piece.offset`, of the file's `answer.piece.size` bytes). For the next page or piece, use `pill.call("files.list_on_node", { node, path, after: answer.page.after })`, or `pill.call("files.read_from_node", { node, path, offset })` with `offset` at `answer.piece.offset + answer.piece.length`. `pill.export.csv({ filename, rows })`, `rows` lists (the first your header) or objects (a header of every key they name, in order). `node` names a machine by its name (a `places` row's `name`), or `"hub"` for the hub's kept files; `pill.call("files.list_on_node", { place, path })` (or `files.read_from_node`) takes a place's `id` instead: a connected place. A View is never given a place's node, so Agent-Managed servers are not named through places. A View reads as itself, not as its viewer: its project's own folders (a Home View, none) and, of the hub's kept files, its own project's. For any other folder ask its machine's owner, whose yes lasts: `pill.call("sidebar_page.allow_paths", { node, paths: ["/srv/reports"], why })` (or `place` for `node`) answers `{ ask, state: "asked" }`; or ask as you publish, with `sidebar_page_allow_paths`. Keys, logins and Pill's own data are never read; a `.env` is asked about each time.
- `pill.dirty` and `pill.saved()`: unsaved edits, so the host asks before leaving (search boxes and `[data-pill-transient]` never count). A `<form>` calls `e.preventDefault()` in its `submit`: the sandbox never navigates.
- Host overlays: {{2}}`pill.menu(items)` (1 to 40 `{ id, label, danger?, disabled? }`; answers the id chosen or null){{/2}}{{3}}`pill.menu({ items, anchor? })` (1 to 40 `MenuItem`s, `"-"` a rule between groups; `anchor`, the button pressed, opens it there, on a phone a sheet){{/3}}, `pill.confirm`, `pill.toast`, `pill.select`, `pill.open({ kind, id })` to open a thread, item, outcome or wiki page{{3}} (never a web page: copy its address with `pill.clipboard.write`, under a `link` icon){{/3}}.
- `pill.clipboard.write(text)` copies (answers true once copied). Call it from the member's own tap, click or key handler: a call from elsewhere (on load, a timer, a subscription) copies nothing and answers false.
- `pill.badge?.set({ count?, tone?, icon?, label? })` and `pill.badge?.clear()`: set it whenever what waits changes. Always write `pill.badge?.set({ … }).catch(() => {})` and `pill.badge?.clear().catch(() => {})`: an app from before badges has no `pill.badge`, and it is refused on a View not pinned yet, in a preview of an earlier version, in a workspace that asks before commands, and by a hub from before badges.
- `pill.route.get()`, `.set`, `.subscribe`: query parameters in the page's URL.
- Errors are reported for you. A refused call rejects with an `Error` whose `code` says why (`bad_args`, `unsupported`). A `subscribe` with no callback, or given what cannot be copied (a function), throws; other bad arguments, or a feed past 64 open (8 of `contract`), reach its callback as a `FeedError` (`contract`'s: a `reset`). The publish check refuses a page for any of these, or an unhandled rejection, as it starts; not for a collection `pill.data` does not read.

### The contract, exact
```ts
type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Row = Record<string, Json>;
type Stop = () => void;
interface FeedError { error: { code: string; message: string } }
type DatasetState = "fresh" | "stale" | "refreshing" | "failed" | "never-ran";
interface Dataset { name: string; state: DatasetState; data?: Json; last_good?: { sha256: string; bytes: number; at: number } | null; last_attempt?: { at: number; ok: boolean; error?: string } | null; stale_after_ms?: number | null; refreshing_since?: number | null; waiting?: string | null; updated_at?: number }
interface ActionRun { state: DatasetState | "ran"; dataset?: string; bytes?: number; ms?: number; data?: Json }
type StoreScope = "page" | "member";
interface StoreEntry { key: string; value: Json; entry_rev: number; rev: number; updated_at?: number; scope?: "member" }
interface StoreSet { kind: "sidebar_page_store"; page: string; key: string; entry_rev: number; scope: StoreScope }
interface StoreChange { page: string; scope: StoreScope; key: string; value?: Json; entry_rev: number; removed: boolean; updated_at: number }
type AuthKind = "api_key" | "bearer" | "oauth" | "cookies";
type AuthScope = "page" | "workspace";
interface AuthStatus { connected: boolean; provider: string; scope: AuthScope; kind?: AuthKind; account_label?: string; updated_at?: number; expires_at?: number; expired: boolean; version?: number }
type ContractResult = { ok: true; data: Json; rev: string | null } | { ok: false; code: "unavailable" | "unsupported" | "invalid" | "conflict" | "confirmation_required" | "denied" | "rate_limited" | "unknown_outcome"; retryAfterMs?: number };
interface DataQuery { filter?: Record<string, Json>; sort?: string | string[]; limit?: number; fields?: string[] } // limit 1 to 10000; fields 1 to 64
{{2}}interface MenuItem { id: string; label: string; danger?: boolean; disabled?: boolean }
{{/2}}{{3}}interface MenuItem { id: string; label: string; hint?: string; checked?: boolean; danger?: boolean; disabled?: boolean } // hint: 40 characters
type Tone = "ok" | "warn" | "fault" | "info" | "merged" | "muted";
interface Handle { update(opts: object): void; focus(): void; destroy(): void }
interface Sign { name: string; tone?: Tone; label: string; spin?: boolean }
interface WorkRow { id: string; title: string; icon: Sign; meta?: (string | { text: string; tone?: Tone })[]; diff?: { add: number; del: number }; avatar?: { name: string; initials?: string; image?: string; icon?: string }; at?: number | string; unread?: boolean } // image: a data: URI
interface WorkGroup { id: string; label: string; count?: number | false; open?: boolean; keep?: boolean; rows: WorkRow[] } // keep: drawn empty too
interface Check { name: string; state: "failed" | "running" | "queued" | "passed" | "cancelled" | "skipped"; ms?: number; url?: string }
interface PatchFile { path: string; status?: "added" | "removed" | "modified" | "renamed"; from?: string; additions: number; deletions: number; patch?: string; open?: boolean } // patch: its hunks
{{/3}}interface Badge { count?: number; tone?: "attention" | "neutral"; icon?: string; label?: string } // count 0 to 999999; label 1 to 80 characters
interface ChartSpec { type?: "bar" | "stacked-bar" | "line" | "sparkline"; labels?: string[]; series: { name: string; values: (number | null)[]; emphasis?: "primary" | "muted" }[]; renderer?: "svg" | "canvas"; height?: number; unit?: string; decimals?: number; from?: number; partialFrom?: number; label?: string }
interface ChartHandle { update(spec: ChartSpec): void; select(index: number | null): void; destroy(): void }
interface Column { key: string; label: string; prio?: 1 | 2 | 3; num?: boolean; width?: string; decimals?: number }
declare const pill: {
  readonly kit: {{2}}2{{/2}}{{3}}3{{/3}};
  ready(): void;
  dirty(dirty?: boolean): void;
  saved(): void;
  call(tool: string, args?: Record<string, Json>): Promise<Json>; // a read: { tool, read: true, answer }; a command: { tool, command, via, output, revision, replayed? }
  data: {
    list(collection: string, opts?: DataQuery): Promise<Row[]>;
    subscribe(collection: string, opts: DataQuery | undefined, cb: (changes: Row[][] | FeedError) => void): Stop; // changes held together: the last is now
    subscribe(collection: string, cb: (changes: Row[][] | FeedError) => void): Stop;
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
{{2}}  menu(items: MenuItem[] | { items: MenuItem[]; anchor?: Json }): Promise<string | null>;
{{/2}}{{3}}  menu(items: (MenuItem | "-")[] | { items: (MenuItem | "-")[]; anchor?: Element }): Promise<string | null>;
{{/3}}  confirm(opts: { title: string; body?: string; confirm?: string; confirmLabel?: string; danger?: boolean }): Promise<boolean>;
  select(opts: { title?: string; options: { id: string; label: string }[]; multiple?: boolean }): Promise<Json>;
  toast(message: string, action?: { label: string }): Promise<Json>;
  badge: {
    set(badge: Badge): Promise<null>;
    clear(): Promise<null>;
  };
  discuss(brief: { title: string; subject?: string; kind?: string; facts?: [string, string][]; instruction?: string; prompt?: string; context?: string }): Promise<null>; // in a tap or a key press only: a new discussion with Hive on this View's project, prefilled for the member to send. `context` is never carried: use `facts` and `instruction`, which the member sees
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
    filterBar(el: Element, opts: { label: string; placeholder?: string; query?: string; tabs?: { id: string; label: string; count?: number }[]; active?: string | null; count?: string; shortcut?: string; onChange?: (s: { query: string; tab: string | null }) => void }): {{2}}{ update(opts: object): void; focus(): void; destroy(): void }{{/2}}{{3}}Handle{{/3}};
    dataGrid(el: Element, opts: { label: string; columns: (Column & { sub?: string })[]; rows: Row[]; key?: string; selected?: string | null; render?: (row: Row, col: Column) => string | Node; onSelect?: (row: Row) => void; empty?: string }): {{2}}{ update(opts: object): void; focus(): void; destroy(): void }{{/2}}{{3}}Handle{{/3}};
    splitPane(el: Element, opts: { label: string; size?: number; detail?: number; min?: number; max?: number; fill?: boolean; stack?: number; backButton?: boolean; show?: "list" | "detail"; back?: string; onBack?: () => void }): {{2}}{ show(which: "list" | "detail"): void; update(opts: object): void; focus(): void; destroy(): void }{{/2}}{{3}}Handle & { show(which: "list" | "detail"): void }{{/3}};
    diffViewer(el: Element, opts: { label: string; before: { label: string; text: string }; after: { label: string; text: string } }): {{2}}{ changes(): number; update(opts: object): void; focus(): void; destroy(): void }{{/2}}{{3}}Handle & { changes(): number }{{/3}};
{{2}}    timeline(el: Element, opts: { label: string; events: { id: string; at: string; title: string; detail?: string }[] }): { update(opts: object): void; focus(): void; destroy(): void };
{{/2}}{{3}}    timeline(el: Element, opts: { label: string; events: { id: string; at: string; title: string; detail?: string; icon?: Sign }[]; compact?: boolean }): Handle;
    groupedList(el: Element, opts: { label: string; groups: WorkGroup[]; selected?: string | null; follow?: boolean; empty?: string; onSelect?: (id: string) => void; onFold?: (group: string, open: boolean) => void }): Handle; // follow: the arrows choose as they walk
    tabs(el: Element, opts: { label: string; tabs: { id: string; label: string; count?: number; panel?: Element }[]; active?: string; onChange?: (id: string) => void }): Handle; // at most 5
    splitButton(el: Element, opts: { label: string; icon?: string; kind?: "pri"; disabled?: boolean; menuLabel: string; items: (MenuItem | "-")[]; onPress?: () => void; onChoose?: (id: string) => void }): Handle;
    checksLedger(el: Element, opts: { label: string; checks: Check[]; most?: number; onOpen?: (check: Check) => void }): Handle; // past `most` (8), the passed and skipped fold
    agentActivity(el: Element, opts: { label: string; thread: string | null; verb?: string; facts?: [string, string][]; empty?: { text?: string; action: string; onStart: () => void }; discuss?: Parameters<typeof pill.discuss>[0] }): Handle; // at most 4 facts
    patchViewer(el: Element, opts: { label: string; files: PatchFile[]; view?: "unified" | "split"; switcher?: boolean; onView?: (view: string) => void }): Handle & { goTo(path: string): void };
    ago(at: number | string, now?: number): string;
{{/3}}  };
  readonly icons: readonly string[];
};
```

## Actions (scripts on a node)
Declare `actions: [{ name, interpreter: "sh"|"py", script, target_node?, timeout_ms?, args_schema?, dataset?, env?, secret_refs?, auth_refs?, stale_after_ms?, schedule_ms? }]`: one file each (`py` with PEP 723 dependencies through `uv`). Its arguments arrive as JSON on stdin (never argv), checked first against `args_schema` (the keywords `type`, `properties`, `required`, `additionalProperties`, `items`, `enum`, `const`, `minimum`/`maximum`, `minLength`/`maxLength`, `minItems`/`maxItems`); its stdout is one JSON value (1 MiB at most) that fills `dataset`; stderr's tail goes to `sidebar_page_diagnostics`. `timeout_ms` is 1 s to 2 min (30 s by default); `target_node` defaults to where you run: your node, or your own cloud sandbox while it lasts. Name secrets by environment name: `secret_refs: { "GITHUB_TOKEN": "github" }` (a hub secret; `node:<name>` reads the node's keychain), never a value; `env` holds plain values only. `schedule_ms` (1 min to a week) keeps the dataset warm; `stale_after_ms` says when it reads stale. A failed run never replaces the last good data, and a node that is away refreshes when it is back. What runs is hashed whole (script, dependencies, schema, environment, secret names, timeout, node): only that node's owner approves a hash to run there, kept so a revert asks nothing again. Publishing approves a plain action where you run. One on another machine, or with `schedule_ms`, `secret_refs` or `auth_refs`, waits for the owner's yes in the View, unless they told you to in this turn. From a cloud sandbox, an isolated VM or an Agent-Managed server, one on a machine outside it always waits, and you never run or preflight it. A thread that only reads approves none; one waiting still waits when published again. A publish with new actions is preflighted on their nodes; run `sidebar_page_action_preflight` yourself after fixing one.

### The member's sign-ins (`auth_refs`)
Name the viewing member's own sign-ins (from `pill.auth.connect`) by environment name: `auth_refs: { "GITHUB": "github" }` (this View's own; `workspace:github` for the one all their Views share), at most 8. The run is given `GITHUB` (the key, the bearer or `oauth` access token, or for `cookies` the path of a 0600 cookie jar, also in `GITHUB_COOKIE_JAR`), `GITHUB_TOKEN_TYPE`, `GITHUB_REFRESH_TOKEN` and `GITHUB_EXPIRES_AT` for `oauth`, `GITHUB_HEADERS_FILE` (a JSON object of extra headers) when it has any, and `GITHUB_WRITEBACK_FILE`: write a renewed sign-in there as JSON of the same kind (`{ "kind": "oauth", "access_token": "…", "expires_at": 1900000000000 }`, `expires_at` in milliseconds since the epoch) and Pill keeps it when the run exits 0, unless the member signed in again meanwhile: a field left out keeps its value (the old `refresh_token`, headers and label too), and a field Pill does not know (`expires_in`) refuses the whole write-back. A cookie jar the script changed (`curl -b "$GITHUB" -c "$GITHUB"`) is kept on its own. What it prints is scrubbed of every value. Such an action runs only when the member viewing the View runs it, only on a machine that member owns, and answers them alone: it never fills a `dataset` and has no `schedule_ms` (the publish is refused), it is refused while its machine is away, and its failures go back to that member, never to `sidebar_page_diagnostics`. Without a sign-in a run is refused with `auth_required`; one expired that cannot be renewed with `auth_expired`: offer `pill.auth.connect` then.

## Lint rules (a publish is refused on any)
Core: raw-color, shadow, gradient (CSS, SVG `<linearGradient>`/`<radialGradient>`, canvas), radius, font, emoji (raw or `&#…;`; a symbol drawn as text, `✓` or `★`, passes), h1, position-fixed, viewport-height (`100vh`, `dvh`, `svh`, `lvh`), inline-handler (`on…=` attributes, `javascript:` URIs), eval (`eval`, `new Function`, string timers: `setTimeout("…")`), external-url (`http(s)://`, `ws(s)://` or `//` in `src`, `href`, `url()`, `@import`, `fetch`, XHR, `WebSocket`, `import()`; `<meta http-equiv="refresh">`; `location.reload`/`assign`/`replace`/`href =`). Structure: empty (only `<html>`, `<head>`, `<body>`, `<meta>`, `<title>` or comments), size (2 MiB), script-src (`<script src>`, SVG `<script href>`), stylesheet-link, embed (`<iframe>`, `<frame>`, `<object>`, `<embed>`, `<base>`, `<fencedframe>`), icon (a `<pill-icon>` off the list). SDK: clipboard-api (`navigator.clipboard.writeText`, `readText`, `write` or `read`). {{2}}Kit 2{{/2}}{{3}}Kit{{/3}}: kit-api (a `pill.…` not declared above), undeclared-port (`pill.contract.call`/`subscribe` with a slot name no slot has, or none of the View's `contracts`), port-escape (`pill.call` of `view_contract.*`, `view_offer.*`, `integration(s).*`, `secrets.*` or `sidebar_page.contract_store_*`; `parent.postMessage`, `top.postMessage`, `window.top`), unlabelled-control (an icon-only button or link with no `aria-label` or `title`; an input, select or textarea with no `aria-label`, `placeholder` or `<label>`), status-dot (a decorative dot: say the state {{2}}in words with `.u-chip`{{/2}}{{3}}with a `<pill-icon data-tone>` and its label, or in words with `.u-chip`{{/3}}), drag-only (`draggable="true"` or `dragstart` with no keyboard way: `aria-keyshortcuts` and `keydown`, a Move control, or `pill.menu`). Settings: customize. The page runs in a sandbox with no network or other origin: read everything through `window.pill`.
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
        let guide = guide_text(2);
        for kit in [2, 3] {
            let guide = guide_text(kit);
            assert!(!guide.contains("{{") && !guide.contains("}}"), "every part written in, and no kit's mark left");
        }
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

    /// Where the hub offers badges and icons of a View's own, the guide says
    /// how to pick an icon and when to badge; elsewhere not a word of
    /// either, and the rest just as it was.
    #[test]
    fn the_guide_says_badges_and_icons_only_where_they_are_offered() {
        let (on, off) = (guide(true, false, 2), guide(false, false, 2));
        let (text, less) = (on["guide"].as_str().unwrap(), off["guide"].as_str().unwrap());
        for said in ["`custom_icon: { kind: \"brand\", brand: \"github\" }`", "the standard `icon` that fits", "`custom_icon: { kind: \"file\", path: \"icon.svg\" }`", "`sidebar_page_badge_set`", "`pill.badge?.set({ … }).catch(() => {})`", "`pill.badge?.clear().catch(() => {})`", "clear it at 0"] {
            assert!(text.contains(said), "{said}");
        }
        for part in BADGES_SAID {
            assert_eq!(GUIDE.matches(part).count(), 1, "{part}");
        }
        // An older app has no `pill.badge` at all: never taught without `?.`.
        assert!(!text.contains("pill.badge."), "a View that calls `pill.badge.` stops in an app from before badges");
        for word in ["badge", "Badge", "custom_icon", "brand_icons"] {
            assert!(!serde_json::to_string(&off).unwrap().contains(word), "{word}");
        }
        // A setting's places, but for the badge.
        let place = |said: &Value| said["lint_rules"].as_array().unwrap().iter().find(|rule| rule["rule"] == "customize").unwrap()["fix"].as_str().unwrap().to_owned();
        assert!(place(&on).contains("`at` show, layout or badge;") && place(&off).contains("`at` show or layout;"));
        for kept in ["## Publish\n", "## The canvas\n", "- `pill.route.get()`", "interface ChartSpec {", "  discuss(brief:", "`ask.raise`, `sidebar_page.allow_paths`"] {
            assert!(less.contains(kept) && text.contains(kept.trim_end_matches("`sidebar_page.allow_paths`").trim_end_matches(", ")), "{kept}");
        }
        assert!(less.len() < text.len());
    }

    /// Where the hub does not offer Views' settings the guide says nothing of
    /// them, in its words or its rules, and the rest just as it was.
    #[test]
    fn the_guide_says_settings_only_where_they_are_offered() {
        for kit in [2, 3] {
            let on = guide(true, true, kit);
            assert_eq!(on["guide"].as_str().unwrap().matches(CUSTOMIZE_SAID).count(), 1, "kit {kit}");
            let off = without_customize(on.clone());
            // But where to read how a View is changed, whatever is offered.
            let part = "`sidebar_page_guide` with `part: \\\"customize\\\"`";
            assert_eq!(off.to_string().matches(part).count(), usize::from(kit == 3), "kit {kit}");
            assert!(!off.to_string().replace(part, "").contains("customize"), "kit {kit}");
            assert_eq!(off["guide"].as_str().unwrap(), on["guide"].as_str().unwrap().replace(CUSTOMIZE_SAID, ""));
            assert_eq!(off["lint_rules"].as_array().unwrap()[..], on["lint_rules"].as_array().unwrap()[..25]);
        }
    }

    /// The part of the guide on changing a View says every way there is here,
    /// lightest first, and nothing of what this hub does not offer.
    #[test]
    fn the_guide_to_changing_a_view_says_only_what_is_offered() {
        for (settings, updates) in [(true, true), (true, false), (false, true), (false, false)] {
            let said = customize_guide(settings, updates);
            assert!(!said.contains("{{") && !said.contains("}}") && said.len() < 5 * 1024, "{} bytes", said.len());
            for always in ["`sidebar_page_patch`", "`sidebar_page_upsert`", "`outline: true`", "`section: \"drawDetail\"`", "`expected_version`", "/*columns:begin*/", "<!--list:begin-->"] {
                assert!(said.contains(always), "{always}");
            }
            assert_eq!((said.contains("sidebar_page_customize"), said.contains("pill-customize"), said.contains("`onto")), (settings, settings, updates));
            assert!(said.find("`sidebar_page_patch`") < said.find("`sidebar_page_upsert`"));
            assert!(!settings || said.find("`sidebar_page_customize`") < said.find("`sidebar_page_patch`"));
        }
        // What it says of a patch is what a patch is held to.
        let said = customize_guide(true, true);
        assert!(said.contains(&format!("At most {} edits and {} KiB", pill_proto::SIDEBAR_PAGE_PATCH_EDITS_MOST, pill_proto::SIDEBAR_PAGE_PATCH_BYTES_MOST / 1024)));
        // Its marks are marks, and its example is a patch.
        let json = said.split("```json\n").nth(1).and_then(|rest| rest.split("```").next()).unwrap().replace("spg_…", "spg_01JD0000000000000000000001");
        let example: pill_proto::SidebarPagePatchArgs = serde_json::from_str(&json).unwrap();
        assert!(example.check().is_ok() && example.edits.len() == 1);
    }

    /// Where the hub offers kit 2, the guide's answer is kit 2's: its number,
    /// its icons, and rules whose words name nothing of kit 3's.
    #[test]
    fn a_sidebar_page_guide_says_the_kit_its_hub_offers() {
        let (two, three) = (guide(true, false, 2), guide(true, false, 3));
        assert_eq!((&two["kit"], &three["kit"]), (&json!(2), &json!(3)));
        assert!(two.get("kit_icons").is_none());
        assert_eq!(three["kit_icons"], json!(pill_proto::SIDEBAR_PAGE_KIT_ICONS));
        assert_eq!(two["icons"], three["icons"], "a View's own icon is one of the same 27");
        let words = two.to_string();
        for newer in ["--u-tint-", "--u-merged", "kit_icons", "chevron-down", "u-wb"] {
            assert!(!words.contains(newer), "{newer}");
        }
        assert!(three["lint_rules"].to_string().contains("--u-tint-merged"));
    }

    /// Where the hub does not offer kit 3 the guide is kit 2's to the letter,
    /// as it was before there was another; where it does, how to compose
    /// comes before any signature, and every name kit 3 adds is said.
    #[test]
    fn the_guide_says_kit_3_only_where_it_is_offered() {
        use crate::sidebar_page_lint::{KIT3_CLASSES, KIT3_HELPERS, KIT3_TOKENS};
        let two = kit_said(GUIDE, 2);
        // Kit 2's words, before `pill.call`'s are written in. Changed on
        // purpose? Say the new hash. By a kit 3 edit? Put it in `{{3}}`.
        assert_eq!(Pages::blob_of(&two), "sha256:318b96c3c790ce3fcea962f03f04bb5f53f5b0927d6281d38428cc69454777f5");
        assert_eq!(guide_said(true, false, 2), guide_text(2));
        let words = |text: &str, name: &str| text.match_indices(name).any(|(at, _)| !text[at + name.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-'));
        for badges in [true, false] {
            let (old, new) = (guide_said(badges, false, 2), guide_said(badges, false, 3));
            for helper in KIT3_HELPERS {
                assert!(!old.contains(&format!("{helper}(")) && new.contains(&format!("    {helper}(")) && new.contains(&format!("`{helper}`")), "{helper}");
            }
            for token in KIT3_TOKENS {
                let token = format!("--u-{token}");
                assert!(!words(&old, &token) && new.contains(&format!("`{token}`")), "{token}");
            }
            for class in KIT3_CLASSES {
                assert!(!words(&old, &format!(".{class}")), "{class}");
            }
            for newer in ["kit 3", "kit_icons", "Compose", "data-tone", "data-spin", "filter: { id }", "checked?", "Workbench"] {
                assert!(!old.contains(newer) && new.contains(newer), "{newer}");
            }
            assert!(new.starts_with("# Views (kit 3)
") && new.contains("
  readonly kit: 3;
") && !new.contains("kit 2)"));
            let at = |part: &str| new.find(part).unwrap_or_else(|| panic!("{part}"));
            assert!(at("## When to make one
") < at("## Compose (kit 3)
") && at("## Compose (kit 3)
") < at("## Pinning deliverables
"), "composition is read before any signature");
            assert_eq!(new.matches(GUIDE_SKELETON).count(), 1);
            assert_eq!((new.to_lowercase().contains("badge"), new.contains("custom_icon")), (badges, badges), "badges {badges}");
        }
        // Each of kit 3's classes the guide teaches is one the kit has.
        let taught = kit_said(GUIDE, 3) + GUIDE_COMPOSE;
        for class in ["u-wb", "u-pane", "u-pane-body", "u-bar", "u-bar-t", "u-bar-back", "u-ib", "u-acts", "u-tone", "u-diffstat", "u-add", "u-del", "u-tally", "u-sep", "u-isec", "u-isec-h", "u-isec-t", "u-avatar", "u-ago", "u-prose", "u-dim"] {
            assert!(words(&taught, &format!(".{class}")) && KIT3_CLASSES.contains(&class), "{class}");
        }
        // Which of it is kit 3's alone, and what using it costs: true of the
        // stamp itself, so an edit to a kit 2 View can keep off it.
        let only = taught.lines().find(|line| line.starts_with("- **Kit 3 only**: ")).expect("what is kit 3's alone");
        assert!(only.contains("`kit_version: 3`") && only.contains("an older app stops opening it"), "{only}");
        assert!(only.contains("kit 3's seven helpers") && KIT3_HELPERS.len() == 7, "{only}");
        let named = taught.lines().find(|line| line.starts_with("- Helpers, on `pill.ui`")).expect("the helpers");
        let helpers = named.split_once("kit 3's ").expect("kit 3's last").1;
        for helper in KIT3_HELPERS {
            assert!(helpers.contains(&format!("`{helper}`")), "{helper}");
        }
        // Kit 2's are named beside them, so the line is all a View is taught.
        let ui = crate::sidebar_page_lint::KIT_API.iter().find(|(name, _)| *name == "ui").expect("pill.ui").1;
        for helper in ui.iter().filter(|helper| !matches!(**helper, "windowOf" | "shownColumns")) {
            assert!(named.contains(&format!("`{helper}`")), "{helper}");
        }
        let needs = |html: &str| crate::sidebar_page_lint::kit_needed(html, 3);
        for (kept, page) in [
            ("`--u-ok`", "<p style=\"color:var(--u-ok)\"></p>"),
            ("`--u-fault`", "<p style=\"color:var(--u-fault)\"></p>"),
            ("`fault`", "<p class=\"u-chip\" data-tone=\"fault\"></p>"),
            ("`.u-grow`", "<p class=\"u-grow\"></p>"),
            ("`.u-chip`", "<p class=\"u-chip\"></p>"),
            ("`.u-insp-kv`", "<dl class=\"u-insp-kv\"></dl>"),
        ] {
            assert!(only.contains(kept) && needs(page) == 2, "{kept} is kit 2's too");
        }
        // What is said of it that is no name of a class, a token or a helper.
        for (said, page) in [
            ("`data-tint`", "<p class=\"u-chip\" data-tone=\"fault\" data-tint></p>"),
            ("`data-spin`", "<pill-icon name=\"clock\" data-spin></pill-icon>"),
            ("a menu's `anchor`", "<script>pill.menu({ items, anchor: b })</script>"),
            ("`\"-\"`", "<script>pill.menu([a, \"-\", b])</script>"),
        ] {
            assert!(only.contains(said) && needs(page) == 3, "{said} is kit 3's alone");
        }
        // A `splitPane` with neither pane throws, and the smoke check's
        // stand-in does not look for them.
        assert!(named.contains("`splitPane` over a `.u-split-list` and a `.u-split-detail`;"));
        for page in ["<p style=\"color:var(--u-text-3)\"></p>", "<p style=\"color:var(--u-warn)\"></p>", "<p class=\"u-chip\" data-tone=\"ok\"></p>", "<pill-icon name=\"check\"></pill-icon>", "<p class=\"u-prose\"></p>"] {
            assert_eq!(needs(page), 3, "{page}");
        }
        assert!(!taught.contains("Kit 2:"), "no part of kit 3's guide is headed kit 2");
        // And each icon it gives a state is one a View draws there.
        let signs = taught.split("One sign a state: ").nth(1).and_then(|rest| rest.split(".
").next()).unwrap();
        let named: Vec<&str> = signs.split('`').skip(1).step_by(2).collect();
        assert_eq!(named.len(), 9, "{signs}");
        for icon in named {
            assert!(pill_proto::SIDEBAR_PAGE_ICONS.contains(&icon) || pill_proto::SIDEBAR_PAGE_KIT_ICONS.contains(&icon), "{icon}");
        }
        assert_eq!(pill_proto::SIDEBAR_PAGE_KIT_ICONS.len(), 54, "say the new count in the guide");
    }

    /// A tablet beside its sidebar is a `desk` frame about 500px wide: on
    /// either kit the guide says to reflow by the page's own width, what a
    /// calendar keeps and turns into there, and how a table gives way; and
    /// which classes draw a list's lines, a row of two lines, a card, and a
    /// Kanban board's own columns and cards, the only ones it finds.
    #[test]
    fn the_guide_teaches_responsive_calendars_and_tables() {
        for kit in [2, 3] {
            let guide = guide_text(kit);
            let line = |start: &str| guide.lines().find(|line| line.starts_with(start)).unwrap_or_else(|| panic!("kit {kit}: {start}"));
            let frame = line("- `<html>` carries `data-frame");
            for said in ["A tablet with the sidebar open is still `desk`", "`@container u-page (max-width: …)`", "never by `data-frame` alone"] {
                assert!(frame.contains(said), "kit {kit}: {said}");
            }
            let calendar = line("- A calendar or schedule ");
            for said in ["keeps its month or period switcher (`.u-seg`) at every width", "`@container u-page (max-width: 640px)`, and on a phone, a compact agenda", "date headings over `.u-list` rows", "`pill.ui.timeline`", "never a dense table", "`white-space: nowrap`"] {
                assert!(calendar.contains(said), "kit {kit}: {said}");
            }
            assert_eq!(calendar.contains("`groupedList`"), kit == 3, "kit {kit}");
            let primitives = line("- Primitives: ");
            for said in ["`.u-list` of `.u-row`s", "`.u-table` with `data-prio=\"1|2|3\"` on each `<th>` and `<td>`", "`3` shows only in `layout: \"full\"` past 960px, `2` past 720px, neither on a phone", "at 560px or less, or on a phone, rows become stacked cards unless 2+ `.u-num` columns show", "never a plain `<table>`"] {
                assert!(primitives.contains(said), "kit {kit}: {said}");
            }
            let rows = line("- Rows and cards: ");
            for said in ["`.u-list` draws the hairlines between the `.u-row`s straight in it", "add no `border-bottom`: the round corners of a row to press or choose bend it", "in one `.u-two` straight in the row, the second a `.u-sub`: more room, and 12px corners where it has any", "A card is a `.u-panel`, never a box of your own", "take their tones from it"] {
                assert!(rows.contains(said), "kit {kit}: {said}");
            }
            let board = line("- A Kanban board (`.u-kanban`) is the exception: ");
            for said in ["a column is a `.u-kcol[data-col]`, a card a `.u-kcard[data-id]`", "all that `pill.ui.kanban` finds", "a `.u-panel` there sinks into the column", "`.u-seg.u-kanban-seg` of `[data-col]` buttons"] {
                assert!(board.contains(said), "kit {kit}: {said}");
            }
        }
    }

    /// A web page is said to be opened only where the hub has Views open them,
    /// in kit 3's guide alone: kit 2's is the same to the letter.
    #[test]
    fn the_guide_says_a_view_opens_a_web_page_only_where_that_is_offered() {
        let [never, opened] = WEB_PAGE_SAID;
        for badges in [true, false] {
            assert_eq!(guide_said(badges, true, 2), guide_said(badges, false, 2));
            let (off, on) = (guide_said(badges, false, 3), guide_said(badges, true, 3));
            assert_eq!((off.matches(never).count(), off.contains("kind: \"url\"")), (1, false));
            assert_eq!(on, off.replace(never, opened));
            assert!(!on.contains("never a web page") && on.contains("kind: \"url\""));
        }
    }

    /// The guide's workbench is published as it is where kit 3 is offered,
    /// stamped 3; a hub that offers kit 2 turns it away in the right words.
    #[test]
    fn the_guides_skeleton_is_published_as_it_is() {
        let (two, dir) = pages();
        let three = two.clone().with_kit(&["feat:views_kit_3".to_owned()]);
        let linted = crate::sidebar_page_lint::check_with_slots(GUIDE_SKELETON, None, 3);
        assert_eq!(crate::sidebar_page_lint::report(&linted, 3), None);
        assert_eq!(crate::sidebar_page_lint::kit_needed(GUIDE_SKELETON, 3), 3);
        // It starts as loading, says nothing is open only once it has read
        // that, and says so when the feed is refused: in one place, so a
        // press of Open or All before then says no other.
        for said in ["all = false, none = \"Loading\";", "groups: [], follow: true, empty: none,", "selected: at, empty: none,", "r ? r.title : none;", "(c) => { none = \"Could not load\"; if (Array.isArray(c)) { rows = c[c.length - 1]; none = \"Nothing open\"; } draw(); });\npill.ready();\n"] {
            assert_eq!(GUIDE_SKELETON.matches(said).count(), 1, "{said}");
        }
        for word in ["\"Loading\"", "\"Nothing open\"", "\"Could not load\""] {
            assert_eq!(GUIDE_SKELETON.matches(word).count(), 1, "{word} is said by `none` alone");
        }
        let up = || Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some("Work".into()), html: Some(GUIDE_SKELETON.into()), ..Default::default() });
        let none = HashSet::new();
        let mut made = up();
        prepare(&three, &agent(), &none, &mut made).unwrap();
        assert!(matches!(&made, Command::SidebarPageUpsert(up) if up.kit == Some(3)), "{made:?}");
        let why = prepare(&two, &agent(), &none, &mut up()).unwrap_err().to_string();
        assert!(why.contains("this hub offers kit 2"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The kit a publish is stamped with is read from its bundle: the one it
    /// sends, names or goes on with. No one but the hub says it.
    #[test]
    fn a_sidebar_page_publish_is_given_the_kit_its_bundle_needs() {
        let (pages, dir) = pages();
        assert_eq!(pages.kit(), 2, "until the hub says otherwise");
        let said = |id: &str| vec!["feat:capsules".to_owned(), id.to_owned()];
        assert_eq!(pages.clone().with_kit(&said("views_kit_3")).kit(), 2, "a feature is said whole");
        let pages = pages.with_kit(&said("feat:views_kit_3"));
        assert_eq!(pages.kit(), 3);
        let none = HashSet::new();
        let workbench = PAGE.replace("u-page", "u-page u-wb");
        let up = |html: Option<&str>, bundle: &str| Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some("Board".into()), html: html.map(str::to_owned), bundle_sha256: bundle.into(), ..Default::default() });
        let kit_of = |kept: Option<&KeptView>, mut command: Command| {
            prepare_kept(&pages, &member(), &none, kept, &mut command).unwrap();
            let Command::SidebarPageUpsert(up) = command else { panic!("a publish") };
            up.kit
        };
        // A bundle sent. A Kit 1 page edited is as any that needs no more.
        assert_eq!(kit_of(None, up(Some(PAGE), "")), Some(2));
        assert_eq!(kit_of(None, up(Some(&workbench), "")), Some(3));
        let (plain, newer) = (pages.keep_bundle(PAGE).unwrap(), pages.bundles.put(&workbench).unwrap());
        let on = |bundle: &str, kit_version: u32| KeptView { bundle_sha256: bundle.into(), kit_version, ..Default::default() };
        assert_eq!(kit_of(Some(&on(&newer, 3)), up(Some(PAGE), "")), Some(2), "back to kit 2 once it uses nothing of 3's");
        // None sent: the one it goes on with, or names.
        assert_eq!(kit_of(Some(&on(&plain, 1)), up(None, "")), Some(2));
        assert_eq!(kit_of(Some(&on(&newer, 3)), up(None, "")), Some(3));
        assert_eq!(kit_of(Some(&on(&newer, 3)), up(None, &plain)), Some(2));
        assert_eq!(kit_of(Some(&on(&plain, 2)), up(None, &newer)), Some(3));
        // Its bytes gone from this hub: as it was stamped, never past what is known.
        let gone = Pages::blob_of("gone");
        assert_eq!([0, 1, 2, 3, 9].map(|kit| kit_of(Some(&on(&gone, kit)), up(None, ""))), [2, 2, 2, 3, 3].map(Some));
        // A stock View's, from the bundle this release ships.
        let spec = &crate::stock_views::STOCK_VIEWS[0];
        assert_eq!(kit_of(None, up(None, &crate::stock_views::bundle_sha256(spec))), Some(spec.kit));

        // Said by anyone else, refused, on a pin too.
        for actor in [agent(), member()] {
            for mut said in [
                Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { html: Some(PAGE.into()), kit: Some(2), ..Default::default() }),
                Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { home: true, deliverable: Some("del_01JD0000000000000000000001".parse().unwrap()), kit: Some(3), ..Default::default() }),
            ] {
                let why = prepare(&pages, &actor, &none, &mut said).unwrap_err();
                assert!(matches!(&why, Rejected::NotAllowed { reason } if reason.contains("publish without `kit`")), "{why:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub that offers kit 2 takes no bundle that needs kit 3, whether or
    /// not a lint rule names what it uses; a View that has one already goes
    /// on with it.
    #[test]
    fn a_sidebar_page_that_needs_kit_3_is_published_only_where_it_is_offered() {
        let (pages, dir) = pages();
        let none = HashSet::new();
        let up = |html: Option<&str>, bundle: &str| Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some("Board".into()), html: html.map(str::to_owned), bundle_sha256: bundle.into(), ..Default::default() });
        let why = |kept: Option<&KeptView>, mut command: Command| prepare_kept(&pages, &member(), &none, kept, &mut command).unwrap_err().to_string();
        // A rule names it: told by the rule, and why.
        let icon = why(None, up(Some("<main class=\"u-page\"><pill-icon name=\"check\"></pill-icon></main><script>pill.ready();</script>"), ""));
        assert!(icon.contains("[icon]") && icon.contains("this hub offers kit 2") && icon.starts_with("the page was not published"), "{icon}");
        // No rule does: refused all the same, naming what it found.
        let workbench = PAGE.replace("u-page", "u-page u-wb");
        let class = why(None, up(Some(&workbench), ""));
        assert!(class.contains("the page was not published: `.u-wb` is kit 3's, and this hub offers kit 2"), "{class}");
        assert_eq!(files_in(&dir), 0);
        // Named by its hash: as a bundle new to the View.
        let newer = pages.bundles.put(&workbench).unwrap();
        let plain = KeptView { bundle_sha256: pages.keep_bundle(PAGE).unwrap(), kit_version: 2, ..Default::default() };
        assert!(why(Some(&plain), up(None, &newer)).contains("this hub offers kit 2"));
        assert!(why(None, up(None, &newer)).contains("this hub offers kit 2"));
        // Its own already (made while the hub offered it): it goes on, still kit 3's.
        let made = KeptView { bundle_sha256: newer.clone(), kit_version: 3, ..Default::default() };
        for bundle in ["", newer.as_str()] {
            let mut again = up(None, bundle);
            prepare_kept(&pages, &member(), &none, Some(&made), &mut again).unwrap();
            assert!(matches!(&again, Command::SidebarPageUpsert(up) if up.kit == Some(3)), "{again:?}");
        }
        // Its bytes sent again are the bundle it has; one byte more are not,
        // nor are they another View's to send.
        let mut again = up(Some(&workbench), "");
        prepare_kept(&pages, &member(), &none, Some(&made), &mut again).unwrap();
        assert!(matches!(&again, Command::SidebarPageUpsert(up) if up.kit == Some(3) && up.bundle_sha256 == newer), "{again:?}");
        assert!(why(Some(&made), up(Some(&format!("{workbench}\n")), "")).contains("this hub offers kit 2"));
        assert!(why(Some(&plain), up(Some(&workbench), "")).contains("this hub offers kit 2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What may be a page's own is refused by no hub: one that offers kit 2
    /// stamps it 2 (Open PRs and Open Issues tone their own chips), one that
    /// offers kit 3 stamps it 3, and a View stamped 3 stays so on the bundle
    /// it has.
    #[test]
    fn a_sidebar_page_with_signs_that_may_be_its_own_is_published_under_either_kit() {
        let (two, dir) = pages();
        let three = two.clone().with_kit(&["feat:views_kit_3".to_owned()]);
        let none = HashSet::new();
        let up = |html: Option<&str>, bundle: &str| Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { title: Some("Board".into()), html: html.map(str::to_owned), bundle_sha256: bundle.into(), ..Default::default() });
        let kit_of = |pages: &SidebarPages, kept: Option<&KeptView>, mut command: Command| {
            prepare_kept(pages, &member(), &none, kept, &mut command).unwrap_or_else(|why| panic!("{why}"));
            let Command::SidebarPageUpsert(up) = command else { panic!("a publish") };
            up.kit
        };
        let page = |rest: &str| format!("<main class=\"u-page\"><h2>Pull requests</h2></main>{rest}<script>pill.ready();</script>");
        for rest in [
            "<style>.pr-pill-chip[data-tone=\"ok\"] { color: var(--u-ok); }</style><span class=\"pr-pill-chip\" data-tone=\"ok\">Ready</span>",
            "<script>li.append(icon(r.kind === \"user\" ? \"users\" : \"folder\"));</script>",
            "<script>input.setAttribute(\"name\", \"filter\");</script>",
            "<script>const { tabs } = state; draw(tabs);</script>",
            "<script>const ui = pill.ui; ui.num(1); draw(fmt.ago(r.at));</script>",
        ] {
            let html = page(rest);
            assert_eq!((kit_of(&two, None, up(Some(&html), "")), kit_of(&three, None, up(Some(&html), ""))), (Some(2), Some(3)), "{rest}");
            let blob = two.bundles.put(&html).unwrap();
            assert_eq!((kit_of(&two, None, up(None, &blob)), kit_of(&three, None, up(None, &blob))), (Some(2), Some(3)), "{rest}, by its hash");
            // Going on with it, by nothing, by its hash or by its bytes.
            for stamped in [2, 3] {
                let on = KeptView { bundle_sha256: blob.clone(), kit_version: stamped, ..Default::default() };
                for command in [up(None, ""), up(None, &blob), up(Some(&html), "")] {
                    assert_eq!(kit_of(&two, Some(&on), command), Some(stamped), "{rest}, stamped {stamped}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every brand is one the app draws: each integration's folder and the
    /// extras, once each, sorted, and none that is no slug.
    #[test]
    fn the_brands_are_the_integrations_and_the_extras() {
        let brands = brand_icons();
        assert!(brands.windows(2).all(|pair| pair[0] < pair[1]));
        for brand in ["github", "x", "linear", "slack", "stripe", "youtube", "notion"] {
            assert!(brands.binary_search(&brand).is_ok(), "{brand}");
        }
        let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
        for brand in brands {
            assert_eq!(pill_proto::page_icon_brand(brand).as_deref(), Ok(*brand));
            assert!(pill_proto::PAGE_ICON_BRAND_EXTRAS.contains(brand) != plugins.join(brand).join("icon.svg").is_file(), "{brand} has one mark");
        }
    }

    #[test]
    fn an_icons_file_is_an_svg_by_its_name_or_its_words() {
        assert!(is_svg_file("mark.SVG", b"anything"));
        assert!(is_svg_file("mark", b"\xef\xbb\xbf \n<svg/>") && is_svg_file("mark.txt", b"<?xml version=\"1.0\"?><svg/>"));
        assert!(!is_svg_file("mark.png", b"\x89PNG\r\n\x1a\n") && !is_svg_file("svg", b"<html>"));
    }

    /// The guide's `record.rows` names exactly the collections the bridge
    /// lets a View read, in its order, and no other; and the fields kept off
    /// their rows, their own keys and those deeper in them, each of them,
    /// apart from those that stay with no machine named in them.
    #[test]
    fn the_guide_names_the_views_record_collections_and_no_other() {
        use crate::sidebar_page_bridge::{ALLOWED_RECORD_COLLECTIONS, BLOCKED_RECORD_COLLECTIONS, VIEW_MACHINELESS_FIELDS, VIEW_UNSAID_FIELDS, VIEW_UNSAID_NESTED_FIELDS};
        let name = |collection: &pill_proto::reads::RowCollection| serde_json::to_value(collection).unwrap().as_str().unwrap().to_owned();
        let guide = guide_text(2);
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
        // Each in its own collection's clause, said once: what its rows come
        // without, then what they name no machine in, neither said as the
        // other.
        let said_in = |collection: &pill_proto::reads::RowCollection| -> (Vec<String>, Vec<String>) {
            let opening = format!("a `{}` row ", name(collection));
            assert_eq!(annotation.matches(&opening).count(), 1, "{opening}: {annotation}");
            let clause = annotation.split(&opening).nth(1).and_then(|rest| rest.split("; ").next()).unwrap();
            let (without, machineless) = clause.split_once("names no machine in ").unwrap_or((clause, ""));
            assert!(without.is_empty() || without.starts_with("comes without "), "{clause}");
            let fields = |said: &str| said.split('`').skip(1).step_by(2).map(str::to_owned).collect();
            (fields(without), fields(machineless))
        };
        let listed = |lists: &[&[(pill_proto::reads::RowCollection, &[&str])]], collection: &pill_proto::reads::RowCollection| -> Vec<String> {
            lists.iter().flat_map(|list| list.iter()).filter(|(of, _)| of == collection).flat_map(|(_, fields)| fields.iter().map(|field| (*field).to_owned())).collect()
        };
        for (collection, _) in VIEW_UNSAID_FIELDS.iter().chain(VIEW_UNSAID_NESTED_FIELDS).chain(VIEW_MACHINELESS_FIELDS) {
            let (without, machineless) = said_in(collection);
            assert_eq!(without, listed(&[VIEW_UNSAID_FIELDS, VIEW_UNSAID_NESTED_FIELDS], collection), "{collection:?}: {annotation}");
            assert_eq!(machineless, listed(&[VIEW_MACHINELESS_FIELDS], collection), "{collection:?}: {annotation}");
        }
        // As its author reads two of them.
        for said in [
            "a `rules` row names no machine in `kind.standing.gate`",
            "a `routines` row comes without `settings.target`, `watch.status.node` or `pending.payloads` and names no machine in `does.runs_on`, `when.runs_on` and `gate.runs_on`",
        ] {
            assert!(annotation.contains(said), "{said}: {annotation}");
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
        let guide = guide_text(2);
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
            "Without `fields`, rows are `brief`, and `filter` and `sort` take only a brief row's keys",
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
                custom_icon: None,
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
            path: None,
            attachment: None,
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
        // One naming a source the way in never read is refused, whatever
        // else it carries, its `data` left as it was.
        for (path, attachment) in [(Some("out/prs.json"), None), (None, Some("att_01JD0000000000000000000001"))] {
            let mut unread = put.clone();
            let Command::SidebarPageDatasetPut(put) = &mut unread else { unreachable!() };
            (put.path, put.attachment, put.data) = (path.map(String::from), attachment.map(|id| id.parse().unwrap()), Some(json!([1])));
            let sent = unread.clone();
            let why = prepare(&pages, &agent(), &none, &mut unread).unwrap_err().to_string();
            assert!(why.contains("read by the hub on the way in"), "{why}");
            assert_eq!(unread, sent);
        }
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
        let kept = KeptView { slots: vec!["ledger".into()], bundle_sha256: kept_bundle.clone(), kit_version: 2, ..Default::default() };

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
        let older = KeptView { slots: vec!["ledger".into()], bundle_sha256: old, kit_version: 1, ..Default::default() };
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
        let text = guide_text(2);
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
        let guide = guide(true, false, 2);
        let text = guide["guide"].as_str().unwrap();
        for rule in guide["lint_rules"].as_array().unwrap() {
            assert!(text.contains(rule["rule"].as_str().unwrap()), "{rule}");
        }
        for word in [
            "pill.call", "pill.data", "pill.store.set(key, value, { expectedRev? })", "pill.actions.cached", "pill.actions.run", "pill.actions.subscribe", "pill.export.csv({ filename, rows })", "pill.dirty", "pill.saved", "pill.ui.virtualTable", "pill.ui.num", "pill.ui.kanban", "pill.charts.bar(el, spec)", ".render(el, spec)", "`from: 0` stands", "- `partialFrom`:", "ends in an open ring; its bars are tinted with a dashed edge", "from?: number; partialFrom?: number;", "whole numbers with `decimals: 0`", "--u-panel", "--u-text-2", "--u-r-pill", "--u-fs-input", ".pri", "pill.ready", "pill-kit.css", "status: \"draft\"", "durable",
            "{ scope: \"member\" }", "window.localStorage", "window.sessionStorage", "256 KiB", "non-secret", "1 to 120 characters", "64 KiB", "QuotaExceededError", "500 keys",
            "`<form>`", "e.preventDefault()",
        ] {
            assert!(text.contains(word), "{word}");
        }
        assert_eq!(guide["icons"].as_array().unwrap().len(), pill_proto::SIDEBAR_PAGE_ICONS.len());
        assert_eq!(guide["lint_rules"].as_array().unwrap().len(), 26);
        for gone in ["pill.dataset(", "pill.refresh(", "--u-raised", "--u-ink", "--u-line", "--u-font", "--u-r-1", "data-virtual"] {
            assert!(!text.contains(gone), "{gone} is no longer the kit's");
        }
        assert_eq!(guide["kit"], 2);
    }
}
