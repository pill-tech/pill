//! Stock Built-In Views: the Views a signed release of Pill ships, each a
//! template (`template_id` at `template_version`) embedded in the hub's
//! own binary. The record keeps a stock View made of one as any other
//! View, with its lineage ([`SidebarPageOrigin`]): built in until its
//! first edit of its bundle, actions or contracts forks it (copy on write,
//! its lineage kept), and built in again once brought back to the stock
//! bundle it was made of (`pill_record`'s `sidebar_page` reducer).
//!
//! - The registry ([`STOCK_VIEWS`]) is every package under
//!   `pill/crates/hub/stock_views/<niche>/<slug>/` (`manifest.json`,
//!   `index.html`, `sample.json`), embedded by `build.rs` in template-id
//!   order: a niche lands as folders of its own, never an edit to a shared
//!   file. Every helper takes the registry it reads (`&[StockViewSpec]`), so
//!   tests hold realistic stock Views to it.
//! - A stock bundle a publish names is written to the hub's bundles on
//!   disk as any View's is ([`crate::sidebar_pages::prepare`]), so the
//!   sweep's keep-set protects it as long as a version names it: a later
//!   release that bumps or drops the template, or a hub rolled back past
//!   one, still serves every base, fork and revert. The embedded copy is
//!   served only while one is not on disk yet
//!   ([`crate::sidebar_pages::SidebarPages::bundle`]).
//! - Only the hub makes a stock View (`Actor::Hub`, the record refusing
//!   anyone else's `origin`), of the exact bundle the registry hashes to
//!   (checked by the hub against this registry before the record sees it),
//!   with no actions, on a sidebar its template is for.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use pill_proto::view_offers::StockViewUpdate;
use pill_proto::{
    sidebar_page_contracts, sidebar_page_icon, sidebar_page_label, sidebar_page_semver, sidebar_page_template_id, ProjectId, SidebarPage, SidebarPageLayout, SidebarPageOrigin, SidebarPageOriginState,
    SidebarPageUpsert, ViewContractFallback, ViewContractMode, ViewContractSlot, SIDEBAR_PAGE_BUNDLE_MOST, SIDEBAR_PAGE_DATASET_MOST, SIDEBAR_PAGE_KIT_LEAST, SIDEBAR_PAGE_KIT_VERSION,
};

/// The refusal to a stock View on a sidebar its template is not for.
pub fn scope_refusal(spec: &StockViewSpec, home: bool) -> Option<String> {
    let fine = if home { spec.scope.home() } else { spec.scope.project() };
    (!fine).then(|| format!("the stock View `{}` sits only on {}", spec.template_id, if home { "a project's sidebar" } else { "Home's sidebar" }))
}

/// The refusal to a stock View made with a newer kit than the hub offers
/// ([`SidebarPages::kit`]).
pub fn kit_refusal(spec: &StockViewSpec, offered: u32) -> Option<String> {
    (spec.kit > offered).then(|| format!("the stock View `{}` is made with kit {}, and this hub offers kit {offered}", spec.template_id, spec.kit))
}

use crate::pages::Pages;
use crate::sidebar_pages::SidebarPages;

/// Which sidebars a stock View may sit on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockViewScope {
    /// A project's sidebar.
    Project,
    /// Home's.
    Home,
    /// Either.
    Both,
}

impl StockViewScope {
    /// Whether it may sit on Home's sidebar.
    pub fn home(self) -> bool {
        matches!(self, StockViewScope::Home | StockViewScope::Both)
    }

    /// Whether it may sit on a project's sidebar.
    pub fn project(self) -> bool {
        matches!(self, StockViewScope::Project | StockViewScope::Both)
    }
}

/// A [`ViewContractSlot`] as a stock View embeds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewContractSlotSpec {
    pub slot: &'static str,
    pub contract: &'static str,
    pub mode: ViewContractMode,
    pub optional: bool,
    /// None: the sidebar's own ([`ViewContractSlot::fallback_on`]).
    pub fallback: Option<ViewContractFallback>,
}

impl ViewContractSlotSpec {
    pub fn to_slot(&self) -> ViewContractSlot {
        ViewContractSlot { slot: self.slot.to_owned(), contract: self.contract.to_owned(), mode: self.mode, optional: self.optional, fallback: self.fallback }
    }
}

/// One stock View a release ships.
#[derive(Clone, Copy, Debug)]
pub struct StockViewSpec {
    /// Dotted lowercase, e.g. `finance.budget`; unique in the registry.
    pub template_id: &'static str,
    /// `major.minor.patch`.
    pub template_version: &'static str,
    /// The kit it is made with, as its manifest says: linted under it, and
    /// published or offered as an update only by a hub that offers it. What a
    /// View of it is stamped with is read from its bundle, as any View's.
    pub kit: u32,
    /// Its sidebar label.
    pub title: &'static str,
    /// One of the page icons.
    pub icon: &'static str,
    pub scope: StockViewScope,
    pub layout: SidebarPageLayout,
    pub contracts: &'static [ViewContractSlotSpec],
    /// Its one pre-bundled `index.html`, linted as any View's.
    pub html: &'static str,
    /// Where the hub keeps `html` (`sha256:<hex>`, [`Pages::blob_of`]), as
    /// the build worked it out, so nothing reads the megabytes of bundles in
    /// the program only to name them; held to `html` by
    /// [`validate_stock_views`]. Empty (a registry made by hand, in tests):
    /// hashed when asked for ([`bundle_sha256`]). One made of another spec
    /// with `html` changed says it anew, or empty.
    pub bundle_sha256: &'static str,
    /// Sample data it renders before a connection fills its slots: JSON.
    pub sample_json: &'static str,
}

impl StockViewSpec {
    /// Its contract slots, as the record keeps them.
    pub fn contracts(&self) -> Vec<ViewContractSlot> {
        self.contracts.iter().map(ViewContractSlotSpec::to_slot).collect()
    }

    /// The lineage a View made of it starts with: built in.
    pub fn origin(&self) -> SidebarPageOrigin {
        SidebarPageOrigin { template_id: self.template_id.to_owned(), template_version: self.template_version.to_owned(), base_sha256: bundle_sha256(self), state: SidebarPageOriginState::BuiltIn }
    }

    /// The hub's publish that makes a View of it on a sidebar (`project`,
    /// or Home's), named by its stock bundle's hash alone: sent as
    /// `Actor::Hub`, the only caller the record takes an `origin` from.
    /// Refused on a sidebar its template is not for. Send it through
    /// [`publish`], never straight to the record: only that writes its
    /// bundle to disk and holds it to this release's registry.
    pub fn upsert(&self, project: Option<ProjectId>, slug: &str) -> Result<SidebarPageUpsert, String> {
        if let Some(refused) = scope_refusal(self, project.is_none()) {
            return Err(refused);
        }
        Ok(SidebarPageUpsert {
            home: project.is_none(),
            project,
            slug: Some(slug.to_owned()),
            title: Some(self.title.to_owned()),
            icon: Some(self.icon.to_owned()),
            layout: Some(self.layout),
            bundle_sha256: bundle_sha256(self),
            actions: Some(Vec::new()),
            contracts: Some(self.contracts()),
            origin: Some(self.origin()),
            note: Some(format!("Built-in {} {}", self.template_id, self.template_version)),
            ..Default::default()
        })
    }

    /// The hub's publish that brings a View of an earlier version of this
    /// template to this one, named by `page`, never found by its slug. Its
    /// title, icon, layout, status and place are left as the member has
    /// them. Its note says an update: a reset of a View to the version it
    /// was made of would give a `note` of its own. Send it through
    /// [`publish`], which also refuses it for a View on a sidebar this
    /// template is not for.
    pub fn upgrade(&self, page: pill_proto::SidebarPageId) -> SidebarPageUpsert {
        SidebarPageUpsert {
            page: Some(page),
            bundle_sha256: bundle_sha256(self),
            actions: Some(Vec::new()),
            contracts: Some(self.contracts()),
            origin: Some(self.origin()),
            note: Some(format!("Updated to {}", self.template_version)),
            ..Default::default()
        }
    }
}

/// The one way the hub publishes a stock View ([`StockViewSpec::upsert`],
/// [`StockViewSpec::upgrade`]): checked and staged as any publish
/// ([`crate::sidebar_pages::stage`]: this release's registry, its exact
/// contracts, a kit this hub offers, a sidebar its template is for, a new
/// View's or an upgraded one's), taken by the record as the hub's, then its
/// bundle written to disk, so the sweep keeps it while a version names it.
/// The record refuses `Actor::Hub` nowhere here, unlike the way in
/// (`way_in::apply_now_unboxed`), which takes no hub command.
///
/// Taken, it runs the one hook every command does
/// ([`crate::view_contracts::ViewContracts::after_events`], M5): an upgrade
/// or reset lets the View's contract leases go and tells their members'
/// devices (`lines`) to open again, its new bundle already on disk. Should
/// that write fail, the leases are let go all the same (the record has
/// moved on), and the failure is said.
pub async fn publish(
    record: &crate::record::Record,
    pages: &SidebarPages,
    contracts: &crate::view_contracts::ViewContracts,
    lines: Option<&crate::clients::Lines>,
    up: SidebarPageUpsert,
) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    let mut command = pill_proto::Command::SidebarPageUpsert(up);
    let staged = crate::sidebar_pages::stage(record, pages, &pill_proto::Actor::Hub, &mut command, Default::default()).await?;
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut nonce).map_err(|err| pill_proto::Rejected::Failed { error: format!("no id for the stock publish: {err}") })?;
    let id = format!("stock-view:{}", nonce.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let applied = record.hub(id, command).await?;
    // On disk first, so a device told to open again finds the new bundle.
    let committed = staged.map(|staged| staged.commit().map_err(|error| pill_proto::Rejected::Failed { error })).transpose();
    if !applied.replayed {
        let at = applied.events.last().map_or(0, |event| event.at);
        Box::pin(contracts.after_events(record, lines, &applied.events, at)).await;
    }
    committed?;
    Ok(applied)
}

/// A stock View package's own words besides its [`StockViewSpec`]: where
/// it sits (`stock_views/<niche>/<slug>/`), the workflow it serves and its
/// one-line summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StockViewPackage {
    pub template_id: &'static str,
    pub niche: &'static str,
    pub slug: &'static str,
    /// Dotted lowercase, e.g. `cybersecurity.findings_triage`.
    pub workflow_id: &'static str,
    pub summary: &'static str,
}

// `STOCK_VIEWS` and `STOCK_VIEW_PACKAGES`, one entry each per package.
include!(concat!(env!("OUT_DIR"), "/stock_views.rs"));

/// The most a package's summary holds, in characters.
pub const STOCK_VIEW_SUMMARY_MOST: usize = 160;

/// Checks the packages a release ships beyond [`validate_stock_views`]:
/// one package per spec, in its order; each named by its folder (`<niche>.<slug>`);
/// each slot's contract one the starter catalog holds; its workflow id
/// dotted lowercase; its summary one line of at most
/// [`STOCK_VIEW_SUMMARY_MOST`] characters. Every problem, one a line.
pub fn validate_packages(specs: &[StockViewSpec], packages: &[StockViewPackage]) -> Result<(), String> {
    let mut problems = Vec::new();
    if specs.len() != packages.len() {
        problems.push(format!("{} specs but {} packages", specs.len(), packages.len()));
    }
    for (spec, package) in specs.iter().zip(packages) {
        let at = format!("stock_views/{}/{}", package.niche, package.slug);
        let mut say = |problem: String| problems.push(format!("{at}: {problem}"));
        if spec.template_id != package.template_id {
            say(format!("its package names `{}`, its spec `{}`", package.template_id, spec.template_id));
        }
        if spec.template_id != format!("{}.{}", package.niche, package.slug) {
            say(format!("`{}` is not its folder's `{}.{}` (not of its niche, or another slug)", spec.template_id, package.niche, package.slug));
        }
        for slot in spec.contracts {
            if pill_proto::view_contracts::contract_spec(slot.contract).is_none() {
                say(format!("its slot `{}` names `{}`, which no starter contract is", slot.slot, slot.contract));
            }
        }
        if sidebar_page_template_id(package.workflow_id).is_err() {
            say(format!("its workflow id `{}` is not dotted lowercase words", package.workflow_id));
        }
        let summary = package.summary;
        if summary.trim() != summary || summary.contains('\n') || summary.chars().count() > STOCK_VIEW_SUMMARY_MOST {
            say(format!("its summary is not one line of at most {STOCK_VIEW_SUMMARY_MOST} characters"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Where a stock View's bundle is kept (`sha256:<hex>`): the hash of its
/// `html`, as any bundle the hub keeps, read from the spec where the build
/// said it ([`StockViewSpec::bundle_sha256`]).
pub fn bundle_sha256(spec: &StockViewSpec) -> String {
    if spec.bundle_sha256.is_empty() {
        Pages::blob_of(spec.html)
    } else {
        spec.bundle_sha256.to_owned()
    }
}

/// A registry's specs by their bundle's hash.
pub type StockIndex = Arc<HashMap<String, &'static StockViewSpec>>;

/// Indexes a registry's specs by their bundle's hash.
pub fn index(specs: &'static [StockViewSpec]) -> StockIndex {
    Arc::new(specs.iter().map(|spec| (bundle_sha256(spec), spec)).collect())
}

/// [`STOCK_VIEWS`]' bundles by their hash, as the build worked it out:
/// indexed when first asked for, and no bundle read for it.
pub fn embedded() -> &'static StockIndex {
    static INDEX: OnceLock<StockIndex> = OnceLock::new();
    INDEX.get_or_init(|| index(STOCK_VIEWS))
}

/// A registry's newest spec of a template.
pub fn find<'a>(specs: &'a [StockViewSpec], template_id: &str) -> Option<&'a StockViewSpec> {
    specs.iter().filter(|spec| spec.template_id == template_id).max_by_key(|spec| sidebar_page_semver(spec.template_version).unwrap_or_default())
}

/// Checks a registry as a release ships it: every problem, one a line.
/// Each spec's id, version, label, icon and slots as the record holds a
/// View's; its bundle at most 2 MiB and passed by the publish linter
/// ([`SidebarPages::check_bundle_with_slots`], its `pill.contract` calls
/// held to its own slots, under the kit its manifest says), using nothing
/// that is surely a newer kit's; its sample JSON; and each template once.
pub fn validate_stock_views(specs: &[StockViewSpec]) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut seen = HashMap::new();
    for spec in specs {
        let at = format!("{}@{}", spec.template_id, spec.template_version);
        let mut say = |problem: String| problems.push(format!("{at}: {problem}"));
        if let Err(err) = sidebar_page_template_id(spec.template_id) {
            say(err);
        }
        if let Err(err) = sidebar_page_semver(spec.template_version) {
            say(err);
        }
        if let Err(err) = sidebar_page_label(spec.title) {
            say(err);
        }
        if let Err(err) = sidebar_page_icon(spec.icon) {
            say(err);
        }
        let slots = spec.contracts();
        if let Err(err) = sidebar_page_contracts(&slots, spec.scope.home()) {
            say(err);
        }
        if spec.html.len() > SIDEBAR_PAGE_BUNDLE_MOST {
            say(format!("its bundle is over {} MiB", SIDEBAR_PAGE_BUNDLE_MOST / (1024 * 1024)));
        }
        let kits = SIDEBAR_PAGE_KIT_LEAST..=SIDEBAR_PAGE_KIT_VERSION;
        if !kits.contains(&spec.kit) {
            say(format!("its kit {} is not {} to {}", spec.kit, kits.start(), kits.end()));
        }
        let needs = crate::sidebar_page_lint::kit_needed(spec.html, spec.kit);
        if needs > spec.kit {
            say(format!("its manifest says kit {}, and its bundle needs kit {needs}", spec.kit));
        }
        // Its `pill.contract` calls name only the slots it declares.
        let names: Vec<&str> = spec.contracts.iter().map(|slot| slot.slot).collect();
        match SidebarPages::check_bundle_with_slots(spec.html, (!names.is_empty()).then_some(names.as_slice()), spec.kit) {
            Ok(blob) if blob != bundle_sha256(spec) => say("its bundle hashes otherwise than the hub keeps it".into()),
            Ok(_) => {}
            Err(lint) => say(format!("its bundle fails the publish linter:\n{lint}")),
        }
        if spec.sample_json.len() > SIDEBAR_PAGE_DATASET_MOST {
            say(format!("its sample data is over {} MiB", SIDEBAR_PAGE_DATASET_MOST / (1024 * 1024)));
        }
        if let Err(err) = serde_json::from_str::<serde_json::Value>(spec.sample_json) {
            say(format!("its sample data is not JSON: {err}"));
        }
        if seen.insert(spec.template_id, spec.template_version).is_some() {
            say("the registry ships this template twice: once, at its newest version".into());
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// A newer stock version of the template a View was made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockUpgrade {
    pub latest_version: String,
    pub latest_sha256: String,
    /// Whether the View was edited since (forked): upgrading it would set
    /// the member's edits aside.
    pub is_forked: bool,
}

/// The upgrade a stock View has, when the registry ships its template at
/// a newer version than it was made of; none for a custom View, a
/// template no longer shipped, one as new or newer, or a version made with a
/// newer kit than the hub offers (`kit`, [`SidebarPages::kit`]), which it
/// would refuse to publish.
pub fn upgrade_available(page: &SidebarPage, specs: &[StockViewSpec], kit: u32) -> Option<StockUpgrade> {
    let origin = page.origin.as_ref()?;
    let had = sidebar_page_semver(&origin.template_version).ok()?;
    let latest = find(specs, &origin.template_id).filter(|latest| kit_refusal(latest, kit).is_none())?;
    let newest = sidebar_page_semver(latest.template_version).ok()?;
    (newest > had).then(|| StockUpgrade { latest_version: latest.template_version.to_owned(), latest_sha256: bundle_sha256(latest), is_forked: origin.state == SidebarPageOriginState::Forked })
}

/// The update a member may take on a stock View: its newer version, where
/// the View is still built in, its template is still for the sidebar it
/// sits on and the hub offers the kit it is made with (`kit`). A forked View
/// has none: its edits are the member's to keep.
pub fn update_of(page: &SidebarPage, specs: &[StockViewSpec], kit: u32) -> Option<StockViewUpdate> {
    let origin = page.origin.as_ref().filter(|origin| origin.state == SidebarPageOriginState::BuiltIn)?;
    let upgrade = upgrade_available(page, specs, kit)?;
    if scope_refusal(find(specs, &origin.template_id)?, page.project.is_none()).is_some() {
        return None;
    }
    Some(StockViewUpdate { page: page.id.clone(), version: page.version, from: origin.template_version.clone(), to: upgrade.latest_version })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{Rank, Revision, SidebarPageStatus};

    const BUDGET_HTML: &str = r#"<main class="u-page">
  <h2>Budget</h2>
  <section class="u-card">
    <p class="u-muted">Spent this month</p>
    <p id="spent">0</p>
  </section>
</main>
<script>
  const spent = document.getElementById("spent");
  pill.ready();
</script>"#;

    const BUDGET_HTML_2: &str = r#"<main class="u-page">
  <h2>Budget</h2>
  <section class="u-card">
    <p class="u-muted">Spent this month</p>
    <p id="spent">0</p>
    <p class="u-muted">Left to spend</p>
    <p id="left">0</p>
  </section>
</main>
<script>
  const spent = document.getElementById("spent");
  const left = document.getElementById("left");
  pill.ready();
</script>"#;

    /// Kit 3's tokens, classes, icons and helpers, each named outright.
    const BUDGET_HTML_3: &str = r#"<style>.on-track { background: var(--u-tint-ok); }</style>
<main class="u-page u-wb">
  <h2>Budget</h2>
  <p class="on-track"><pill-icon name="check" data-tone="ok" label="On track"></pill-icon> On track</p>
  <div id="rows"></div>
</main>
<script>
  pill.ui.groupedList(document.getElementById("rows"), { label: "Spending", groups: [] });
  pill.ready();
</script>"#;

    /// Kit 3's by a helper reached through another name alone: a sign that
    /// may be a page's own, so only the manifest surely says its kit.
    const BUDGET_HTML_3_UNSURE: &str = r#"<main class="u-page">
  <h2>Budget</h2>
  <div id="rows"></div>
</main>
<script>
  const ui = pill.ui;
  ui.groupedList(document.getElementById("rows"), { label: "Spending", groups: [] });
  pill.ready();
</script>"#;

    const LEDGER: ViewContractSlotSpec =
        ViewContractSlotSpec { slot: "ledger", contract: "finance.transactions@1", mode: ViewContractMode::ReadOnly, optional: false, fallback: None };
    const LIMITS: ViewContractSlotSpec =
        ViewContractSlotSpec { slot: "limits", contract: "finance.budgets@1", mode: ViewContractMode::ReadWrite, optional: true, fallback: Some(ViewContractFallback::MemberStore) };
    const PROJECT_STORE: &[ViewContractSlotSpec] = &[ViewContractSlotSpec { fallback: Some(ViewContractFallback::ProjectStore), ..LEDGER }];

    const TWICE: &[ViewContractSlotSpec] = &[LEDGER, LEDGER];
    const NINE: &[ViewContractSlotSpec] = &[LEDGER; 9];
    const BAD_SLOT: &[ViewContractSlotSpec] = &[ViewContractSlotSpec { slot: "Ledger", ..LEDGER }];
    const BAD_MAJOR: &[ViewContractSlotSpec] = &[ViewContractSlotSpec { contract: "finance.transactions@0", ..LEDGER }];

    const BUDGET: StockViewSpec = StockViewSpec {
        template_id: "finance.budget",
        template_version: "1.0.0",
        kit: 2,
        title: "Budget",
        icon: "wallet",
        scope: StockViewScope::Project,
        layout: SidebarPageLayout::Wide,
        contracts: &[LEDGER, LIMITS],
        html: BUDGET_HTML,
        bundle_sha256: "",
        sample_json: r#"{"ledger":[{"amount":12.5,"category":"food"}]}"#,
    };

    const HABITS: StockViewSpec = StockViewSpec {
        template_id: "personal.habits",
        template_version: "0.3.1",
        kit: 2,
        title: "Habits",
        icon: "check-square",
        scope: StockViewScope::Home,
        layout: SidebarPageLayout::Reading,
        contracts: &[ViewContractSlotSpec { slot: "streaks", contract: "personal.habits@2", mode: ViewContractMode::ReadWrite, optional: false, fallback: Some(ViewContractFallback::MemberStore) }],
        html: "<main class=\"u-page\"><h2>Habits</h2></main><script>pill.ready();</script>",
        bundle_sha256: "",
        sample_json: "[]",
    };

    static REGISTRY: &[StockViewSpec] = &[BUDGET, HABITS];
    static UPGRADED: &[StockViewSpec] = &[StockViewSpec { template_version: "1.1.0", html: BUDGET_HTML_2, ..BUDGET }, HABITS];

    /// The next release's, retrofitted to kit 3.
    static RETROFITTED: &[StockViewSpec] = &[StockViewSpec { template_version: "2.0.0", kit: 3, html: BUDGET_HTML_3, ..BUDGET }, HABITS];
    static RETROFITTED_UNSURE: &[StockViewSpec] = &[StockViewSpec { template_version: "2.0.0", kit: 3, html: BUDGET_HTML_3_UNSURE, ..BUDGET }];

    /// The same Views on a hub that offers kit 3.
    fn offering_kit_3(pages: SidebarPages) -> SidebarPages {
        pages.with_kit(&[format!("{}{}", pill_proto::features::FEATURE_PREFIX, crate::sidebar_pages::VIEWS_KIT_3_FEATURE)])
    }

    /// The kit a hub offers in these tests, where it is not the question.
    const KIT: u32 = SIDEBAR_PAGE_KIT_LEAST;

    fn stock_page(spec: &StockViewSpec, state: SidebarPageOriginState) -> SidebarPage {
        SidebarPage {
            id: "spg_01JD0000000000000000000001".parse().unwrap(),
            project: None,
            deliverable: None,
            wiki_page: None,
            slug: "budget".into(),
            title: spec.title.into(),
            icon: spec.icon.into(),
            icon_custom: None,
            badge: None,
            layout: spec.layout,
            rank: Rank::first(),
            status: SidebarPageStatus::Pinned,
            version: 1,
            ever_pinned: true,
            last_good_version: None,
            bundle_sha256: bundle_sha256(spec),
            kit_version: SIDEBAR_PAGE_KIT_VERSION,
            actions: Vec::new(),
            created_by_thread: None,
            created_at: 1,
            updated_at: 1,
            versions: Vec::new(),
            approved: Vec::new(),
            read_grants: Vec::new(),
            origin: Some(SidebarPageOrigin { state, ..spec.origin() }),
            contracts: spec.contracts(),
            author: None,
            custom: None,
            custom_rev: 0,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    /// The index names each View by the build's hash alone: one whose bundle
    /// is another is found by what the build said, so `html` was never read.
    #[test]
    fn the_index_is_made_without_reading_a_bundle() {
        static SAID: &[StockViewSpec] = &[StockViewSpec { bundle_sha256: "sha256:said", ..BUDGET }, HABITS];
        let made = index(SAID);
        assert_eq!(made.get("sha256:said").map(|spec| spec.template_id), Some(BUDGET.template_id));
        assert!(!made.contains_key(&Pages::blob_of(BUDGET_HTML)));
        assert!(made.contains_key(&Pages::blob_of(HABITS.html)), "one made by hand says none, and is hashed");
        assert_eq!(embedded().len(), STOCK_VIEWS.len());
    }

    #[test]
    fn the_shipped_stock_views_are_their_packages_valid_and_findings_ships() {
        // Every package under stock_views/, held to the hub's rules and its own linter.
        assert_eq!(validate_stock_views(STOCK_VIEWS), Ok(()));
        assert_eq!(validate_packages(STOCK_VIEWS, STOCK_VIEW_PACKAGES), Ok(()));
        // Each bundle named by the build as the hub names it, so none is
        // read to be found; a wrong word of it does not pass.
        for spec in STOCK_VIEWS {
            assert_eq!(spec.bundle_sha256, Pages::blob_of(spec.html), "{}", spec.template_id);
            // The kit its manifest says is the one its View is stamped with.
            assert_eq!(spec.kit, crate::sidebar_page_lint::kit_needed(spec.html, SIDEBAR_PAGE_KIT_VERSION), "{}", spec.template_id);
        }
        let stale = StockViewSpec { html: BUDGET_HTML_2, bundle_sha256: STOCK_VIEWS[0].bundle_sha256, ..BUDGET };
        assert!(validate_stock_views(&[stale]).unwrap_err().contains("hashes otherwise"));
        // In template-id order, each template once.
        assert!(STOCK_VIEWS.windows(2).all(|w| w[0].template_id < w[1].template_id), "sorted by template id");
        // The first approved niche's View: Findings, as its manifest says.
        let findings = find(STOCK_VIEWS, "cybersecurity.findings").expect("Findings ships");
        assert_eq!((findings.template_version, findings.title, findings.icon), ("1.0.0", "Findings", "shield"));
        assert_eq!(findings.scope, StockViewScope::Project);
        assert_eq!(findings.layout, SidebarPageLayout::Full);
        assert_eq!(
            findings.contracts,
            &[ViewContractSlotSpec { slot: "findings", contract: "security.findings@1", mode: ViewContractMode::ReadWrite, optional: false, fallback: Some(ViewContractFallback::ProjectStore) }]
        );
        let package = STOCK_VIEW_PACKAGES.iter().find(|p| p.template_id == "cybersecurity.findings").unwrap();
        assert_eq!((package.niche, package.slug, package.workflow_id), ("cybersecurity", "findings", "cybersecurity.findings_triage"));
        // Its sample is the one its bundle shows unconnected, word for word.
        let html = findings.html;
        let inline = &html[html.find("/*sample:begin*/").unwrap() + 16..html.find("/*sample:end*/").unwrap()];
        let inline: serde_json::Value = serde_json::from_str(inline).unwrap();
        assert_eq!(inline, serde_json::from_str::<serde_json::Value>(findings.sample_json).unwrap());
        // The embedded index serves it by its hash.
        assert!(embedded().contains_key(&bundle_sha256(findings)));
    }

    /// `build.rs` writes each file's text into the program as a literal.
    #[test]
    fn every_shipped_stock_view_carries_its_files_byte_for_byte() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("stock_views");
        assert!(!STOCK_VIEWS.is_empty());
        assert_eq!(STOCK_VIEWS.len(), STOCK_VIEW_PACKAGES.len());
        for (view, package) in STOCK_VIEWS.iter().zip(STOCK_VIEW_PACKAGES) {
            let dir = root.join(package.niche).join(package.slug);
            assert_eq!(view.template_id, package.template_id);
            let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
            assert_eq!(manifest["kit"], view.kit, "{}", view.template_id);
            for (file, carried) in [("index.html", view.html), ("sample.json", view.sample_json)] {
                assert!(std::fs::read(dir.join(file)).unwrap() == carried.as_bytes(), "{}: {file}", view.template_id);
            }
        }
    }

    #[test]
    fn a_package_off_its_niche_or_its_catalog_is_refused() {
        // A starter contract (`accounting.ledger@1`): BUDGET's own are a test catalog's.
        let spec = StockViewSpec { contracts: &[ViewContractSlotSpec { slot: "ledger", contract: "accounting.ledger@1", mode: ViewContractMode::ReadOnly, optional: false, fallback: None }], ..BUDGET };
        let fine = StockViewPackage { template_id: "finance.budget", niche: "finance", slug: "budget", workflow_id: "finance.budgeting", summary: "Track a monthly budget." };
        assert_eq!(validate_packages(&[spec], &[fine]), Ok(()));
        let off = StockViewPackage { niche: "legal", ..fine };
        assert!(validate_packages(&[spec], &[off]).unwrap_err().contains("not of its niche"));
        let renamed = StockViewPackage { slug: "budgets", ..fine };
        assert!(validate_packages(&[spec], &[renamed]).unwrap_err().contains("another slug"));
        let wrong = StockViewSpec { contracts: &[ViewContractSlotSpec { slot: "ledger", contract: "finance.nothing@1", mode: ViewContractMode::ReadOnly, optional: false, fallback: None }], ..spec };
        assert!(validate_packages(&[wrong], &[fine]).unwrap_err().contains("no starter contract"));
        let flow = StockViewPackage { workflow_id: "Budgeting", ..fine };
        assert!(validate_packages(&[spec], &[flow]).unwrap_err().contains("workflow id"));
        let long = StockViewPackage { summary: "two\nlines", ..fine };
        assert!(validate_packages(&[spec], &[long]).unwrap_err().contains("one line"));
        assert!(validate_packages(&[spec], &[]).unwrap_err().contains("1 specs but 0 packages"));
    }

    #[test]
    fn stock_views_validate_through_the_real_publish_linter() {
        assert_eq!(validate_stock_views(REGISTRY), Ok(()));
        assert_eq!(validate_stock_views(UPGRADED), Ok(()));
        // Its bundle hash is the one the hub keeps any bundle under.
        assert_eq!(bundle_sha256(&BUDGET), SidebarPages::check_bundle(BUDGET_HTML).unwrap());
        assert!(pill_proto::sidebar_page_blob(&bundle_sha256(&BUDGET)));
        // A bundle the publish linter refuses is refused here, its rule named.
        let h1 = StockViewSpec { html: "<main class=\"u-page\"><h1>Budget</h1></main><script>pill.ready();</script>", ..BUDGET };
        let err = validate_stock_views(&[h1]).unwrap_err();
        assert!(err.starts_with("finance.budget@1.0.0: its bundle fails the publish linter") && err.contains("h1"), "{err}");
        let handler = StockViewSpec { html: "<main class=\"u-page\"><button onclick=\"go()\">Go</button></main><script>pill.ready();</script>", ..BUDGET };
        assert!(validate_stock_views(&[handler]).unwrap_err().contains("inline-handler"));
        // Its `pill.contract` calls name the slots it declares, and no other.
        let ported = StockViewSpec { html: "<main class=\"u-page\"><h2>Budget</h2></main><script>pill.contract.call('ledger', 'list'); pill.contract.subscribe('limits', () => {}); pill.ready();</script>", ..BUDGET };
        assert_eq!(validate_stock_views(&[ported]), Ok(()));
        let stray = StockViewSpec { html: "<main class=\"u-page\"><h2>Budget</h2></main><script>pill.contract.call('ledgers', 'list'); pill.ready();</script>", ..BUDGET };
        let err = validate_stock_views(&[stray]).unwrap_err();
        assert!(err.contains("undeclared-port") && err.contains("ledgers"), "{err}");
        // Held to its own slots, never a bare publish's syntax alone.
        assert!(SidebarPages::check_bundle(stray.html).is_ok());
        // Each field as the record holds a View's.
        let bad = [
            (StockViewSpec { template_id: "budget", ..BUDGET }, "dotted lowercase"),
            (StockViewSpec { template_id: "Finance.Budget", ..BUDGET }, "dotted lowercase"),
            (StockViewSpec { template_version: "1.0", ..BUDGET }, "major.minor.patch"),
            (StockViewSpec { template_version: "1.0.0-beta", ..BUDGET }, "major.minor.patch"),
            (StockViewSpec { template_version: "01.0.0", ..BUDGET }, "major.minor.patch"),
            (StockViewSpec { icon: "rocket", ..BUDGET }, "page icons"),
            (StockViewSpec { title: "Budget Dashboard", ..BUDGET }, "Dashboard"),
            (StockViewSpec { title: "A budget for every single month", ..BUDGET }, "at most 24"),
            (StockViewSpec { sample_json: "{not json", ..BUDGET }, "not JSON"),
            (StockViewSpec { contracts: TWICE, ..BUDGET }, "twice"),
            (StockViewSpec { contracts: BAD_SLOT, ..BUDGET }, "slot's name"),
            (StockViewSpec { contracts: BAD_MAJOR, ..BUDGET }, "major version"),
            (StockViewSpec { contracts: NINE, ..BUDGET }, "at most 8"),
            // A Home View has no project store to fall back to, said outright.
            (StockViewSpec { scope: StockViewScope::Home, contracts: PROJECT_STORE, ..BUDGET }, "member_store"),
            (StockViewSpec { scope: StockViewScope::Both, contracts: PROJECT_STORE, ..BUDGET }, "member_store"),
        ];
        for (spec, said) in bad {
            let err = validate_stock_views(&[spec]).unwrap_err();
            assert!(err.contains(said), "{said:?}: {err}");
        }
        // Left out, a slot falls back as its sidebar says: fine for Home and both.
        assert_eq!(validate_stock_views(&[StockViewSpec { scope: StockViewScope::Both, ..BUDGET }]), Ok(()));
        assert_eq!(validate_stock_views(&[StockViewSpec { scope: StockViewScope::Home, ..BUDGET }]), Ok(()));
        assert_eq!(validate_stock_views(&[StockViewSpec { contracts: PROJECT_STORE, ..BUDGET }]), Ok(()), "a project's View may say its project store");
        // A template shipped twice.
        let err = validate_stock_views(&[BUDGET, StockViewSpec { template_version: "1.1.0", html: BUDGET_HTML_2, ..BUDGET }]).unwrap_err();
        assert!(err.contains("twice"), "{err}");
        // Every problem said, one a line.
        let err = validate_stock_views(&[StockViewSpec { icon: "rocket", template_version: "x", ..BUDGET }]).unwrap_err();
        assert_eq!(err.lines().count(), 2, "{err}");
    }

    /// A stock View is linted under the kit its manifest says: a kit 3 one may
    /// use all of kit 3, a kit 2 one nothing that is surely its.
    #[test]
    fn a_stock_view_is_held_to_the_kit_its_manifest_says() {
        assert_eq!(validate_stock_views(RETROFITTED), Ok(()));
        assert_eq!(validate_stock_views(RETROFITTED_UNSURE), Ok(()));
        assert_eq!(crate::sidebar_page_lint::kit3_sure_sign(BUDGET_HTML_3_UNSURE), None);
        // Kit 3 refuses nothing a kit 2 View does.
        assert_eq!(validate_stock_views(&[StockViewSpec { kit: 3, ..BUDGET }]), Ok(()));
        let err = validate_stock_views(&[StockViewSpec { kit: 2, ..RETROFITTED[0] }]).unwrap_err();
        assert!(err.contains("finance.budget@2.0.0: its manifest says kit 2, and its bundle needs kit 3") && err.contains("fails the publish linter"), "{err}");
        // Each sure sign by itself.
        for sign in ["<p class=\"u-wb\">x</p>", "<pill-icon name=\"check\" label=\"Done\"></pill-icon>", "<style>p { background: var(--u-tint-ok); }</style>", "<script>pill.ui.ago(0);</script>"] {
            let html: &'static str = Box::leak(format!("<main class=\"u-page\"><h2>Budget</h2></main>{sign}<script>pill.ready();</script>").into_boxed_str());
            assert_eq!(validate_stock_views(&[StockViewSpec { kit: 3, html, ..BUDGET }]), Ok(()), "{sign}");
            assert!(validate_stock_views(&[StockViewSpec { html, ..BUDGET }]).unwrap_err().contains("needs kit 3"), "{sign}");
        }
        for kit in [0, SIDEBAR_PAGE_KIT_LEAST - 1, SIDEBAR_PAGE_KIT_VERSION + 1] {
            let err = validate_stock_views(&[StockViewSpec { kit, ..BUDGET }]).unwrap_err();
            assert!(err.contains(&format!("its kit {kit} is not 2 to 3")), "{err}");
        }
    }

    #[test]
    fn a_stock_views_publish_is_the_hubs_built_in_lineage_of_its_exact_bundle() {
        let up = BUDGET.upsert(Some("prj_01JD0000000000000000000001".parse().unwrap()), "budget").unwrap();
        let origin = up.origin.clone().unwrap();
        assert_eq!((origin.template_id.as_str(), origin.template_version.as_str(), origin.state), ("finance.budget", "1.0.0", SidebarPageOriginState::BuiltIn));
        assert_eq!(origin.base_sha256, up.bundle_sha256);
        assert_eq!(up.bundle_sha256, bundle_sha256(&BUDGET));
        assert!(up.html.is_none() && !up.home);
        assert_eq!(up.actions, Some(Vec::new()));
        assert_eq!(up.contracts.as_ref().unwrap().len(), 2);
        assert_eq!(up.contracts.as_ref().unwrap()[1], ViewContractSlot { slot: "limits".into(), contract: "finance.budgets@1".into(), mode: ViewContractMode::ReadWrite, optional: true, fallback: Some(ViewContractFallback::MemberStore) });
        assert!(pill_proto::sidebar_page_origin(&origin).is_ok());
        assert!(HABITS.upsert(None, "habits").unwrap().home);
        // Only on a sidebar its template is for.
        assert!(BUDGET.upsert(None, "budget").unwrap_err().contains("only on a project's sidebar"));
        assert!(HABITS.upsert(Some("prj_01JD0000000000000000000001".parse().unwrap()), "habits").unwrap_err().contains("only on Home's sidebar"));
        let both = StockViewSpec { scope: StockViewScope::Both, ..BUDGET };
        assert!(both.upsert(None, "budget").is_ok() && both.upsert(Some("prj_01JD0000000000000000000001".parse().unwrap()), "budget").is_ok());
        // An upgrade names its View, never a slug.
        let page: pill_proto::SidebarPageId = "spg_01JD0000000000000000000001".parse().unwrap();
        let upgrade = BUDGET.upgrade(page.clone());
        assert_eq!((upgrade.page, upgrade.slug, upgrade.origin), (Some(page), None, Some(BUDGET.origin())));
        assert!(upgrade.contracts.is_some());
    }

    #[test]
    fn upgrade_available_detects_a_newer_stock_version_alone() {
        let page = stock_page(&BUDGET, SidebarPageOriginState::BuiltIn);
        // The same version shipped: nothing.
        assert_eq!(upgrade_available(&page, REGISTRY, KIT), None);
        // A newer one: its version and bundle; built in, nothing to set aside.
        let up = upgrade_available(&page, UPGRADED, KIT).unwrap();
        assert_eq!(up, StockUpgrade { latest_version: "1.1.0".into(), latest_sha256: SidebarPages::check_bundle(BUDGET_HTML_2).unwrap(), is_forked: false });
        assert_ne!(up.latest_sha256, page.bundle_sha256);
        // Forked: said, so the member's edits are never set aside unasked.
        assert!(upgrade_available(&stock_page(&BUDGET, SidebarPageOriginState::Forked), UPGRADED, KIT).unwrap().is_forked);
        // Compared as numbers, not text: 1.10.0 is newer than 1.9.0.
        let nine = stock_page(&StockViewSpec { template_version: "1.9.0", ..BUDGET }, SidebarPageOriginState::BuiltIn);
        let ten: &[StockViewSpec] = &[StockViewSpec { template_version: "1.10.0", ..BUDGET }];
        assert_eq!(upgrade_available(&nine, ten, KIT).unwrap().latest_version, "1.10.0");
        assert_eq!(upgrade_available(&stock_page(&StockViewSpec { template_version: "2.0.0", ..BUDGET }, SidebarPageOriginState::BuiltIn), UPGRADED, KIT), None, "the registry's is older");
        let patch = stock_page(&StockViewSpec { template_version: "1.0.9", ..BUDGET }, SidebarPageOriginState::BuiltIn);
        assert!(upgrade_available(&patch, UPGRADED, KIT).is_some());
        // A custom View, or a template no longer shipped: nothing.
        assert_eq!(upgrade_available(&SidebarPage { origin: None, ..page.clone() }, UPGRADED, KIT), None);
        assert_eq!(upgrade_available(&page, &[HABITS], KIT), None);
        assert_eq!(upgrade_available(&page, &[], KIT), None);
    }

    #[test]
    fn an_update_is_only_for_an_unedited_view_on_a_sidebar_its_template_is_for() {
        let on_a_project = |state| SidebarPage { project: Some("prj_01JD0000000000000000000001".parse().unwrap()), ..stock_page(&BUDGET, state) };
        let page = on_a_project(SidebarPageOriginState::BuiltIn);
        let update = update_of(&page, UPGRADED, KIT).unwrap();
        let said = (update.page, update.version, update.from.as_str(), update.to.as_str());
        assert_eq!(said, (page.id.clone(), page.version, "1.0.0", UPGRADED[0].template_version));
        assert_eq!(update_of(&page, REGISTRY, KIT), None, "as new as the release's");
        assert_eq!(update_of(&on_a_project(SidebarPageOriginState::Forked), UPGRADED, KIT), None, "a fork keeps its edits");
        assert_eq!(update_of(&SidebarPage { project: None, ..page }, UPGRADED, KIT), None, "not for Home's sidebar");
    }

    /// A version made with a kit the hub does not offer is no update there: it
    /// would refuse to publish it.
    #[test]
    fn a_kit_3_version_is_an_update_only_where_kit_3_is_offered() {
        let page = SidebarPage { project: project(), ..stock_page(&BUDGET, SidebarPageOriginState::BuiltIn) };
        for retrofitted in [RETROFITTED, RETROFITTED_UNSURE] {
            assert_eq!((upgrade_available(&page, retrofitted, 2), update_of(&page, retrofitted, 2)), (None, None));
            assert_eq!(upgrade_available(&page, retrofitted, 3).unwrap().latest_version, "2.0.0");
            assert_eq!(update_of(&page, retrofitted, 3).unwrap().to, "2.0.0");
        }
        // A kit 2 one is an update on either.
        assert_eq!(update_of(&page, UPGRADED, 3), update_of(&page, UPGRADED, 2));
        assert!(update_of(&page, UPGRADED, 2).is_some());
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("pill-stock-views-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()))
    }

    fn on_disk(dir: &std::path::Path, blob: &str) -> bool {
        dir.join("bundles").join(&blob["sha256:".len()..]).exists()
    }

    fn project() -> Option<ProjectId> {
        Some("prj_01JD0000000000000000000001".parse().unwrap())
    }

    fn page_id() -> pill_proto::SidebarPageId {
        "spg_01JD0000000000000000000001".parse().unwrap()
    }

    fn member() -> pill_proto::Actor {
        pill_proto::Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() }
    }

    fn thread() -> pill_proto::Actor {
        pill_proto::Actor::Thread { thread: "thr_01JD0000000000000000000001".parse().unwrap() }
    }

    fn prepare(pages: &SidebarPages, actor: &pill_proto::Actor, up: SidebarPageUpsert) -> Result<crate::sidebar_pages::Staged, pill_proto::Rejected> {
        crate::sidebar_pages::prepare(pages, actor, &Default::default(), &mut pill_proto::Command::SidebarPageUpsert(up))
    }

    #[test]
    fn an_embedded_stock_bundle_is_served_by_its_hash_until_it_is_on_disk() {
        let dir = temp("served");
        let pages = SidebarPages::new(dir.clone()).with_stock_views(REGISTRY);
        let blob = bundle_sha256(&BUDGET);
        assert!(!on_disk(&dir, &blob));
        assert_eq!(pages.bundle(&blob).as_deref(), Some(BUDGET_HTML));
        assert!(pages.has_stock_bundle(&blob));
        assert_eq!(pages.stock_spec(&blob).map(|spec| spec.template_id), Some("finance.budget"));
        // On disk first: a View's own bundle as before.
        let own = pages.keep_bundle(BUDGET_HTML_2).unwrap();
        assert_eq!(pages.bundle(&own).as_deref(), Some(BUDGET_HTML_2));
        assert!(!pages.has_stock_bundle(&own));
        // A hash neither kept nor shipped: nothing.
        assert_eq!(pages.bundle(&format!("sha256:{}", "0".repeat(64))), None);
        // The shipped registry serves none (it is empty).
        let plain = SidebarPages::new(dir.clone());
        assert_eq!(plain.bundle(&blob), None);
        assert_eq!(find(UPGRADED, "finance.budget").unwrap().template_version, "1.1.0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stock_bundle_a_publish_names_is_kept_on_disk_past_a_release_that_bumps_its_template() {
        let dir = temp("r1-r2");
        let old = bundle_sha256(&BUDGET);
        // Release 1 makes a stock View: its bundle is written as any View's
        // (no smoke check: the binary's own, linted when it shipped).
        let r1 = SidebarPages::new(dir.clone()).with_stock_views(REGISTRY);
        let staged = prepare(&r1, &pill_proto::Actor::Hub, BUDGET.upsert(project(), "budget").unwrap()).unwrap();
        assert!(!staged.is_empty() && staged.html().is_none(), "{staged:?}");
        assert!(!on_disk(&dir, &old), "written only once the record took it");
        staged.commit().unwrap();
        assert!(on_disk(&dir, &old));
        // Named again once there: made new, not written again.
        prepare(&r1, &member(), SidebarPageUpsert { page: Some(page_id()), bundle_sha256: old.clone(), ..Default::default() }).unwrap().commit().unwrap();

        // Release 2 ships 1.1.0 alone: 1.0.0's bytes are no longer in the binary.
        let r2 = SidebarPages::new(dir.clone()).with_stock_views(UPGRADED);
        assert!(!r2.has_stock_bundle(&old));
        assert_eq!(r2.bundle(&old).as_deref(), Some(BUDGET_HTML), "the old base still serves");
        // The sweep keeps it while a version names it, however old.
        let path = dir.join("bundles").join(&old["sha256:".len()..]);
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
        std::fs::File::options().append(true).open(&path).unwrap().set_modified(long_ago).unwrap();
        let keep: std::collections::HashSet<String> = [old.clone()].into();
        assert_eq!(r2.collect(&keep, std::time::Duration::from_secs(3600)), 0);
        assert_eq!(r2.bundle(&old).as_deref(), Some(BUDGET_HTML));
        // A revert to it (named by its hash) is taken from disk, as is a
        // thread's republish of the base its page names.
        prepare(&r2, &member(), SidebarPageUpsert { page: Some(page_id()), bundle_sha256: old.clone(), ..Default::default() }).unwrap().commit().unwrap();
        let named: std::collections::HashSet<String> = [old.clone()].into();
        let mut theirs = pill_proto::Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(page_id()), bundle_sha256: old.clone(), ..Default::default() });
        crate::sidebar_pages::prepare(&r2, &thread(), &named, &mut theirs).unwrap().commit().unwrap();
        // The upgrade to 1.1.0 writes its own bundle too.
        let new = bundle_sha256(&UPGRADED[0]);
        prepare(&r2, &pill_proto::Actor::Hub, UPGRADED[0].upgrade(page_id())).unwrap().commit().unwrap();
        assert!(on_disk(&dir, &new) && on_disk(&dir, &old));
        // Rolled back to release 1: 1.1.0's bundle, kept, still serves.
        assert_eq!(r1.bundle(&new).as_deref(), Some(BUDGET_HTML_2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_hub_names_a_stock_origin_and_only_one_this_release_ships_where_its_template_sits() {
        let dir = temp("origin");
        let pages = SidebarPages::new(dir.clone()).with_stock_views(REGISTRY);
        let up = || BUDGET.upsert(project(), "budget").unwrap();
        let said = |r: Result<crate::sidebar_pages::Staged, pill_proto::Rejected>| r.unwrap_err().to_string();
        // Anyone but the hub: refused before anything is staged.
        for who in [member(), thread()] {
            assert!(said(prepare(&pages, &who, up())).contains("the hub's alone"));
        }
        // Not this release's: another version, template or bundle.
        let not_shipped = [
            SidebarPageOrigin { template_version: "1.1.0".into(), ..BUDGET.origin() },
            SidebarPageOrigin { template_id: "finance.savings".into(), ..BUDGET.origin() },
            SidebarPageOrigin { base_sha256: bundle_sha256(&HABITS), ..BUDGET.origin() },
            SidebarPageOrigin { base_sha256: format!("sha256:{}", "0".repeat(64)), ..BUDGET.origin() },
        ];
        for origin in not_shipped {
            let err = said(prepare(&pages, &pill_proto::Actor::Hub, SidebarPageUpsert { origin: Some(origin.clone()), ..up() }));
            assert!(err.contains("names no stock View this release ships"), "{origin:?}: {err}");
        }
        // A sidebar its template is not for: refused (the helper refuses it too).
        let home = SidebarPageUpsert { project: None, home: true, ..up() };
        assert!(said(prepare(&pages, &pill_proto::Actor::Hub, home)).contains("only on a project's sidebar"));
        let habits_on_project = SidebarPageUpsert { project: project(), home: false, ..HABITS.upsert(None, "habits").unwrap() };
        assert!(said(prepare(&pages, &pill_proto::Actor::Hub, habits_on_project)).contains("only on Home's sidebar"));
        // As shipped, where it is for: taken.
        assert!(prepare(&pages, &pill_proto::Actor::Hub, up()).is_ok());
        assert!(prepare(&pages, &pill_proto::Actor::Hub, HABITS.upsert(None, "habits").unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record of one workspace, open, and its owner.
    fn workspace(dir: &std::path::Path) -> (crate::record::Record, pill_proto::MemberId, crate::transcripts::Transcripts) {
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let outbox = crate::outbox::Outbox::with_bound(64);
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        (record, owner, transcripts)
    }

    /// F1-B residual: the hub's one way to publish a stock View writes its
    /// bundle once the record took it, and holds it to its template's own
    /// contracts and to a sidebar its template is for, on an upgrade too.
    #[tokio::test]
    async fn the_hubs_one_publish_writes_its_bundle_and_holds_its_contracts_and_sidebar() {
        let dir = temp("publish");
        std::fs::create_dir_all(&dir).unwrap();
        let (record, owner, _transcripts) = workspace(&dir);
        let contracts = crate::view_contracts::ViewContracts::open(&dir);
        let me = pill_proto::Actor::Member { member: owner.clone() };
        let create = pill_proto::Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": "Spring launch" })).unwrap());
        let made = record.apply(pill_proto::Envelope::new("project-1", me, create)).await.unwrap();
        let project: ProjectId = match &made.output {
            pill_proto::Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let pages_dir = dir.join("sidebar_pages");
        let pages = SidebarPages::new(pages_dir.clone()).with_stock_views(REGISTRY);
        let blob = bundle_sha256(&BUDGET);
        // Other slots than its template's: refused, nothing written.
        let other = SidebarPageUpsert { contracts: Some(vec![LEDGER.to_slot()]), ..BUDGET.upsert(Some(project.clone()), "budget").unwrap() };
        let why = publish(&record, &pages, &contracts, None, other).await.unwrap_err().to_string();
        assert!(why.contains("its template's own contract slots"), "{why}");
        assert!(!on_disk(&pages_dir, &blob));
        // As shipped: taken by the record, its bundle on disk after.
        publish(&record, &pages, &contracts, None, BUDGET.upsert(Some(project.clone()), "budget").unwrap()).await.unwrap();
        assert!(on_disk(&pages_dir, &blob), "the hub's publish writes the stock bundle");
        let page = record.read(|store| store.all::<SidebarPage>()).await.unwrap().into_iter().find(|p| p.slug == "budget").unwrap();
        assert_eq!((page.project.as_ref(), page.contracts.clone(), page.origin.as_ref().map(|o| o.state)), (Some(&project), BUDGET.contracts(), Some(SidebarPageOriginState::BuiltIn)));
        // A lease on it, as the member's host holds one (M5).
        let lease = contracts.lease_for_test(&owner, &page);
        assert_eq!(contracts.lease_count(), 1);
        // An upgrade naming a project's View with a Home-only template:
        // refused by the View's own sidebar, read from the record; the
        // record never moved, so the lease holds.
        let why = publish(&record, &pages, &contracts, None, HABITS.upgrade(page.id.clone())).await.unwrap_err().to_string();
        assert!(why.contains("only on Home's sidebar"), "{why}");
        assert_eq!(contracts.lease_count(), 1, "a refused publish lets no lease go");
        // A thread naming a stock origin learns nothing of where a page sits
        // (P2-9): refused in the same words for a View on a sidebar its
        // template is not for and for one not there at all.
        let mut theirs = pill_proto::Command::SidebarPageUpsert(HABITS.upgrade(page.id.clone()));
        let here = crate::sidebar_pages::stage(&record, &pages, &thread(), &mut theirs, Default::default()).await.unwrap_err().to_string();
        let mut nowhere = pill_proto::Command::SidebarPageUpsert(HABITS.upgrade("spg_01JD0000000000000000000099".parse().unwrap()));
        let there = crate::sidebar_pages::stage(&record, &pages, &thread(), &mut nowhere, Default::default()).await.unwrap_err().to_string();
        assert_eq!(here, there, "the same refusal, wherever the page is");
        assert!(here.contains("the hub's alone") && !here.contains("Home's sidebar"), "{here}");
        // Its own template's upgrade: taken.
        let r2 = SidebarPages::new(pages_dir.clone()).with_stock_views(UPGRADED);
        let upgraded = publish(&record, &r2, &contracts, None, UPGRADED[0].upgrade(page.id.clone())).await.unwrap();
        assert!(on_disk(&pages_dir, &bundle_sha256(&UPGRADED[0])));
        // M5: the hub's own upgrade lets the View's lease go, as any
        // publish does: the host opens again on the new version.
        assert!(upgraded.events.iter().any(|event| event.kind == pill_proto::EventKind::SidebarPagePublished), "{:?}", upgraded.events);
        assert_eq!(contracts.lease_count(), 0, "the upgrade let lease {lease} go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A kit 3 stock View, made new or as an update: stamped 3 where the hub
    /// offers kit 3, and refused where it does not, with the View and the disk
    /// as they were, even where its bundle shows no sure sign of kit 3.
    #[tokio::test]
    async fn a_kit_3_stock_view_is_published_only_where_kit_3_is_offered_and_is_stamped_3() {
        for (name, retrofitted) in [("kit-3", RETROFITTED), ("kit-3-unsure", RETROFITTED_UNSURE)] {
            let dir = temp(name);
            std::fs::create_dir_all(&dir).unwrap();
            let (record, _owner, _transcripts) = workspace(&dir);
            let contracts = crate::view_contracts::ViewContracts::open(&dir);
            let pages_dir = dir.join("sidebar_pages");
            let both: &'static [StockViewSpec] = Box::leak(vec![StockViewSpec { scope: StockViewScope::Home, ..BUDGET }, StockViewSpec { scope: StockViewScope::Home, ..retrofitted[0] }].into_boxed_slice());
            let (old, new) = (&both[0], &both[1]);
            let blob = bundle_sha256(new);
            let two = SidebarPages::new(pages_dir.clone()).with_stock_views(both);
            let three = offering_kit_3(two.clone());
            assert_eq!((two.kit(), three.kit()), (2, 3));
            let row = |slug: &'static str| {
                let record = record.clone();
                async move { record.read(|store| store.all::<SidebarPage>()).await.unwrap().into_iter().find(|page| page.slug == slug) }
            };

            // A kit 2 View on a hub that offers kit 3 is stamped 2 still.
            publish(&record, &three, &contracts, None, old.upsert(None, "budget").unwrap()).await.unwrap();
            let before = row("budget").await.unwrap();
            assert_eq!((before.version, before.kit_version), (1, 2));

            // Where kit 2 is offered: neither the update nor a new one.
            for up in [new.upgrade(before.id.clone()), new.upsert(None, "another").unwrap()] {
                let why = publish(&record, &two, &contracts, None, up).await.unwrap_err();
                assert!(matches!(&why, pill_proto::Rejected::Invalid { reason } if reason.contains("the stock View `finance.budget` is made with kit 3, and this hub offers kit 2")), "{name}: {why:?}");
            }
            assert_eq!((row("budget").await.unwrap(), row("another").await), (before.clone(), None));
            assert!(!on_disk(&pages_dir, &blob), "a refused publish writes nothing");

            // Where kit 3 is: both, each stamped 3.
            publish(&record, &three, &contracts, None, new.upgrade(before.id.clone())).await.unwrap();
            publish(&record, &three, &contracts, None, new.upsert(None, "another").unwrap()).await.unwrap();
            let after = row("budget").await.unwrap();
            assert_eq!((after.version, after.kit_version, after.origin.clone()), (2, 3, Some(new.origin())));
            assert_eq!(after.versions.iter().map(|version| version.kit_version).collect::<Vec<_>>(), [Some(2), Some(3)]);
            assert_eq!(row("another").await.unwrap().kit_version, 3);
            assert!(on_disk(&pages_dir, &blob));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The regression F1-B dropped, again: a thread naming a stock bundle's
    /// hash its own page does not name is refused before anything is
    /// staged, exactly as a hash no one keeps; it learns nothing of the
    /// registry.
    #[test]
    fn a_thread_naming_a_stock_hash_its_page_does_not_name_is_refused_before_staging() {
        let dir = temp("unowned");
        let pages = SidebarPages::new(dir.clone()).with_stock_views(REGISTRY);
        let stock = bundle_sha256(&BUDGET);
        let theirs = || SidebarPageUpsert { page: Some(page_id()), bundle_sha256: stock.clone(), ..Default::default() };
        let none = std::collections::HashSet::new();
        let mut command = pill_proto::Command::SidebarPageUpsert(theirs());
        let why = crate::sidebar_pages::prepare(&pages, &thread(), &none, &mut command).unwrap_err().to_string();
        assert!(why.contains("send the page's `html`"), "{why}");
        let stray = format!("sha256:{}", "0".repeat(64));
        let mut unknown = pill_proto::Command::SidebarPageUpsert(SidebarPageUpsert { bundle_sha256: stray, ..theirs() });
        assert_eq!(crate::sidebar_pages::prepare(&pages, &thread(), &none, &mut unknown).unwrap_err().to_string(), why, "the same words as a hash no one keeps");
        assert!(!on_disk(&dir, &stock), "nothing staged or written");
        // The member (or the hub) may name it.
        assert!(prepare(&pages, &member(), SidebarPageUpsert { page: Some(page_id()), bundle_sha256: stock.clone(), ..Default::default() }).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stock_view_moves_only_to_a_sidebar_its_template_is_for() {
        let dir = temp("move");
        let pages = SidebarPages::new(dir.clone()).with_stock_views(REGISTRY);
        let budget = stock_page(&BUDGET, SidebarPageOriginState::BuiltIn);
        assert!(pages.move_refusal(&budget, true).unwrap().contains("only on a project's sidebar"));
        assert_eq!(pages.move_refusal(&budget, false), None);
        // Forked, its lineage still says what it is for.
        assert!(pages.move_refusal(&stock_page(&BUDGET, SidebarPageOriginState::Forked), true).is_some());
        let habits = stock_page(&HABITS, SidebarPageOriginState::BuiltIn);
        assert!(pages.move_refusal(&habits, false).unwrap().contains("only on Home's sidebar"));
        assert_eq!(pages.move_refusal(&habits, true), None);
        // A custom View, or a template no longer shipped: anywhere.
        assert_eq!(pages.move_refusal(&SidebarPage { origin: None, ..budget.clone() }, true), None);
        let dropped = SidebarPages::new(dir.clone()).with_stock_views(&[]);
        assert_eq!(dropped.move_refusal(&budget, true), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
