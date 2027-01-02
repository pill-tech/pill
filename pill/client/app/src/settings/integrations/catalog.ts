// Settings → Integrations: the catalog and the words every screen of the area shares (INTEGRATIONS_UNIFIED_SPEC 3,
// 4, 5.1, 5.2, 6.7; the preview's `int-1-parts.js`). No page here, so the unit tests read it.
//
// - The eight categories, everyday things first, and each one's shelves.
// - A manifest read into an `Entry`: its name as a member reads it (`display_name ?? name`), its line, its shelf, the
//   tool that runs it, the names a search finds it by. Entries the catalog holds back (`HIDDEN_CATALOG_IDS`) are left
//   out of everything a member sees.
// - The search (B0.6 Rev 2): words cut at anything that is not a letter or a digit, each must begin a word or a part
//   of a joined name, five tiers of rank, the shelf's own name as the tie-break, and the other name it was found by.
// - State words, worst first; where it runs; who may use it.

import { apiOff, cleanDetails, failureCopy, noisy, redact, saysNoMore } from "./failureCopy";
import type { AccessPolicyRow, AuthKind, Category, CategoryId, ConnectionRow, Entry, Fact, Health, Level, Machine, Place, PluginRow, ProfileRow, RawInput, RawManifest, RawWay, Tier, Trigger } from "./types";
import { AUTH_KINDS, LEVELS, PROFILE_AUTH_STATES, RETIRED_WORD, STATUS_WORD, UNLISTED_WORD } from "./types";
import { ago as sayAgo } from "../../kit/say";
import { checkFailureWords, endStop } from "../../shell/refusals";
import { healthReachFallback, reachLine } from "./setupEnd";
import { midSentence } from "../connections";
import { BUNDLED_MANIFESTS } from "./roster.gen";
import { integrationSaid } from "./integrationSaid";
import type { ProductFeatureId } from "../../features";
import type { ProfileAuthState } from "./types";
import "../../i18n/catalogs/en/settingsInline";
import { t, tIn } from "../../i18n/t";
import { andNames, manyOf } from "../listWords";
import { colon, factComma, nameComma, sentences, semicolon } from "../commas";
import { agoWithin } from "../since";

export { STATUS_WORD } from "./types";
export type { StatusWord } from "./types";

/** The built-in forges Pill's Git work runs through: each profile has a Git section, and a Git account moves onto one. */
export const GIT_FORGES: readonly string[] = ["github", "gitlab", "forgejo"];

/** Whether an integration is one of {@link GIT_FORGES}. */
export const isGitForge = (id: string): boolean => GIT_FORGES.includes(id);

// ------------------------------------------------------------------ categories (3.1, 6.7)

export const CATEGORIES: readonly Category[] = [
  { id: "everyday_personal", get name() { return t("settingsInline.catalog.everydayPersonal"); }, get en() { return tIn("en", "settingsInline.catalog.everydayPersonal"); }, groups: [{ id: "mail_calendar", get name() { return t("settingsInline.catalog.mailCalendar"); }, get en() { return tIn("en", "settingsInline.catalog.mailCalendar"); } }, { id: "messaging", get name() { return t("settingsInline.catalog.messaging"); }, get en() { return tIn("en", "settingsInline.catalog.messaging"); } }, { id: "health_rides", get name() { return t("settingsInline.catalog.healthRides"); }, get en() { return tIn("en", "settingsInline.catalog.healthRides"); } }] },
  { id: "files_documents", get name() { return t("settingsInline.catalog.filesNotesDocuments"); }, get en() { return tIn("en", "settingsInline.catalog.filesNotesDocuments"); }, groups: [{ id: "docs_knowledge", get name() { return t("settingsInline.catalog.docsKnowledge"); }, get en() { return tIn("en", "settingsInline.catalog.docsKnowledge"); } }, { id: "pdfs_conversion", get name() { return t("settingsInline.catalog.pdfsConversion"); }, get en() { return tIn("en", "settingsInline.catalog.pdfsConversion"); } }] },
  { id: "web_media_design", get name() { return t("settingsInline.catalog.webMediaDesign"); }, get en() { return tIn("en", "settingsInline.catalog.webMediaDesign"); }, groups: [{ id: "web", get name() { return t("settingsInline.catalog.web"); }, get en() { return tIn("en", "settingsInline.catalog.web"); } }, { id: "video_audio_images", get name() { return t("settingsInline.catalog.videoAudioImages"); }, get en() { return tIn("en", "settingsInline.catalog.videoAudioImages"); } }, { id: "design_3d", get name() { return t("settingsInline.catalog.design3d"); }, get en() { return tIn("en", "settingsInline.catalog.design3d"); } }] },
  { id: "projects_tasks", get name() { return t("settingsInline.catalog.projectsTasks"); }, get en() { return tIn("en", "settingsInline.catalog.projectsTasks"); }, groups: [] },
  { id: "business_finance", get name() { return t("settingsInline.catalog.businessFinanceSales"); }, get en() { return tIn("en", "settingsInline.catalog.businessFinanceSales"); }, groups: [{ id: "payments_shops", get name() { return t("settingsInline.catalog.paymentsShops"); }, get en() { return tIn("en", "settingsInline.catalog.paymentsShops"); } }, { id: "accounting_finance", get name() { return t("settingsInline.catalog.accountingFinance"); }, get en() { return tIn("en", "settingsInline.catalog.accountingFinance"); } }, { id: "marketing_web_customers", get name() { return t("settingsInline.catalog.marketingWebsitesCustomers"); }, get en() { return tIn("en", "settingsInline.catalog.marketingWebsitesCustomers"); } }, { id: "people_hiring", get name() { return t("settingsInline.catalog.peopleHiring"); }, get en() { return tIn("en", "settingsInline.catalog.peopleHiring"); } }] },
  { id: "security_privacy", get name() { return t("settingsInline.catalog.securityPrivacy"); }, get en() { return tIn("en", "settingsInline.catalog.securityPrivacy"); }, groups: [{ id: "vaults_network", get name() { return t("settingsInline.catalog.passwordVaultsNetwork"); }, get en() { return tIn("en", "settingsInline.catalog.passwordVaultsNetwork"); } }, { id: "compliance_audits", get name() { return t("settingsInline.catalog.complianceAudits"); }, get en() { return tIn("en", "settingsInline.catalog.complianceAudits"); } }] },
  { id: "research_data", get name() { return t("settingsInline.catalog.researchData"); }, get en() { return tIn("en", "settingsInline.catalog.researchData"); }, groups: [{ id: "papers_reports", get name() { return t("settingsInline.catalog.papersReports"); }, get en() { return tIn("en", "settingsInline.catalog.papersReports"); } }, { id: "notebooks_data", get name() { return t("settingsInline.catalog.notebooksDataProofs"); }, get en() { return tIn("en", "settingsInline.catalog.notebooksDataProofs"); } }] },
  { id: "software_cloud", get name() { return t("settingsInline.catalog.softwareCloud"); }, get en() { return tIn("en", "settingsInline.catalog.softwareCloud"); }, groups: [{ id: "code", get name() { return t("settingsInline.nodeSpotlightModel.code"); }, get en() { return tIn("en", "settingsInline.nodeSpotlightModel.code"); } }, { id: "cloud_servers", get name() { return t("settingsInline.catalog.cloudServers"); }, get en() { return tIn("en", "settingsInline.catalog.cloudServers"); } }, { id: "app_hosting", get name() { return t("settingsInline.catalog.appHosting"); }, get en() { return tIn("en", "settingsInline.catalog.appHosting"); } }, { id: "databases", get name() { return t("settingsInline.catalog.databases"); }, get en() { return tIn("en", "settingsInline.catalog.databases"); } }, { id: "monitoring_testing", get name() { return t("settingsInline.catalog.monitoringTesting"); }, get en() { return tIn("en", "settingsInline.catalog.monitoringTesting"); } }] },
];
export const CATEGORY_IDS: readonly CategoryId[] = CATEGORIES.map((c) => c.id);
/** The category the catalog opens on (5.2): Everyday & Personal. */
export const FIRST_CATEGORY: CategoryId = "everyday_personal";
export const categoryOf = (id: string | undefined): Category | undefined => CATEGORIES.find((c) => c.id === id);

/**
 * Entries held back from every screen a member reads (the catalog, a search, Settings search, a project's or a
 * machine's list), by catalog id and by manifest id: built-ins whose sign-in is not ready yet, or whose
 * server does not start in the OS's sandbox (Microsoft Sentinel). The same ones as the
 * hub's `HIDDEN_BUILT_IN_INTEGRATIONS` (`crates/hub/src/integrations.rs`), which refuses to connect them; to offer one
 * again, take its line out of both (held 1:1 by `integrations-hidden.test.mjs`).
 */
export const HIDDEN_CATALOG_IDS: ReadonlySet<string> = new Set<string>(
  [
    "drata",
    "microsoft-sentinel",
    "quickbooks",
  ].flatMap((id) => [id, `dev.pill.${id}`]),
);
export const hidden = (id: string): boolean => HIDDEN_CATALOG_IDS.has(id);

/**
 * Built-ins drawn only where the hub says it offers each one's own feature (`feat:<feature>`): anywhere else (an older
 * hub, one told to leave it out, before the first welcome) held back as the ones above are, since that hub refuses to
 * connect them. The same ones, by the same features, as the hub's `STAGED_BUILT_IN_INTEGRATIONS`.
 */
export const STAGED_BUILT_INS: ReadonlyArray<readonly [id: string, feature: ProductFeatureId]> = [
  ["flyctl", "integration_dev_clis_native_login"],
  ["heroku", "integration_dev_clis_native_login"],
  ["netlify", "integration_dev_clis_native_login"],
  ["planetscale", "integration_dev_clis_native_login"],
  ["railway", "integration_dev_clis_native_login"],
  ["vdirsyncer", "integration_vdirsyncer"],
];
/** Each one's feature, by catalog id and by manifest id. */
export const STAGED_CATALOG_FEATURES: ReadonlyMap<string, ProductFeatureId> = new Map(
  STAGED_BUILT_INS.flatMap(([id, feature]) => [id, `dev.pill.${id}`].map((by) => [by, feature] as const)),
);
/** The features themselves, once each: what a hub is asked. */
export const STAGED_FEATURES: readonly ProductFeatureId[] = [...new Set(STAGED_CATALOG_FEATURES.values())];
/** The catalog without the ones this hub does not offer: `offers` says whether it does a feature; by default, none. */
export const withoutStaged = (cat: readonly Entry[], offers: (feature: ProductFeatureId) => boolean = () => false): Entry[] =>
  cat.filter((e) => {
    const feature = STAGED_CATALOG_FEATURES.get(e.id) ?? STAGED_CATALOG_FEATURES.get(e.manifestId);
    return !feature || offers(feature);
  });

/**
 * The order on a shelf is the catalog's, not the alphabet's (6.7 rule 6): the everyday choice first, as the roster of
 * 3.1 lists it. An entry not named here follows those of its shelf, by name.
 */
export const ROSTER_ORDER: readonly string[] = [
  "emails", "vdirsyncer", "google", "microsoft365", "wacli", "imessage", "telegram", "slack", "nextcloud-talk", "whoop", "uber",
  "notion", "confluence", "nextcloud-files", "notesmd", "ocrmypdf", "qpdf", "diff-pdf", "pandoc",
  "agent-browser", "your-browser", "ffmpeg", "imagemagick", "figma-code-connect", "excalidraw", "blender",
  "todoist", "linear", "jira",
  "stripe", "shopify", "edgartools", "wp-cli", "salesforce", "posthog", "resend", "sanity", "contentful",
  "bitwarden", "openbao", "tailscale", "trivy", "scancode-toolkit", "opa",
  "typst", "quarto", "marimo", "duckdb", "kaggle", "huggingface", "lean4",
  "github", "gitlab", "aws", "azure", "alibaba-cloud", "cloudflare", "digitalocean", "hetzner-cloud", "docker", "opentofu", "helm",
  "vercel", "netlify", "railway", "heroku", "flyctl", "supabase", "planetscale", "firebase", "neon",
  "datadog", "sentry", "better-stack", "playwright", "bruno",
];

// ------------------------------------------------------------------ words (4)

export const LEVEL_WORD: Readonly<Record<Level, string>> = { get read_only() { return t("settingsInline.setupKinds.readOnly"); }, get standard() { return t("settingsInline.catalog.standard"); }, get admin() { return t("settingsInline.catalog.admin"); } };
/** What a level lets agents do, where the manifest has no words of its own (`permissionsFor`). */
export const CAN: Readonly<Record<Level, string>> = { get read_only() { return t("settingsInline.catalog.readsOnly"); }, get standard() { return t("settingsInline.catalog.readsMakesChanges"); }, get admin() { return t("settingsInline.catalog.fullAccess"); } };
export const levelWord = (l: string | undefined): string => LEVEL_WORD[l as Level] ?? "";
export const lowLevel = (l: string | undefined): string => levelWord(l).toLowerCase();
export const rankOf = (l: string | undefined): number => LEVELS.indexOf(l as Level);
/** The lower of two levels. */
export const least = (a: Level, b: Level): Level => LEVELS[Math.min(rankOf(a), rankOf(b))] ?? "read_only";

export const TIER_WORD = { get remote() { return t("settingsInline.catalog.officialRemoteMcp"); }, get plugin() { return t("settingsInline.settings.custom2"); }, get open() { return t("settingsInline.setupKinds.openSource"); } } as const;
/**
 * The chip a row or a name carries: Custom (a plugin of the member's own, or a custom connection made before Wave B),
 * and nothing else. Open source and a vendor's hosted server carry none; "What runs" says who runs the server.
 */
export const tierChip = (t: Tier): string => (t === "plugin" ? TIER_WORD.plugin : "");

/** "Atlas", "Atlas and Northwind", then "3 projects" (`many`) or "Atlas, Northwind and 2 more". Never a mid-dot. */
export function said(names: readonly string[], many = ""): string {
  if (names.length < 3) return andNames(names);
  return many ? manyOf(names.length, many) : t("settingsInline.detailParts.more", { names: names[0]!, names2: names[1]!, n: names.length - 2 });
}
export const count = (n: number, word: string, plural = `${word}s`): string => `${n} ${n === 1 ? word : plural}`;
export const cap = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

// ------------------------------------------------------------------ a manifest, read

/** The catalog id: the folder it ships in, else its manifest id without Pill's own prefix (`dev.pill.github`). */
export const catalogId = (m: Pick<RawManifest, "id" | "folder">): string => m.folder || m.id.replace(/^dev\.pill\./, "");

const OS_WORD: Record<string, string> = { macos: "macOS", linux: "Linux", windows: "Windows" };
const ALL_OS = ["macOS", "Linux", "Windows"];

function tierOf(m: RawManifest): Tier {
  if (m.plugin || m.tier === "custom") return "plugin";
  if (m.tier === "official_remote_mcp" || m.runtime?.mode === "remote_mcp") return "remote";
  if (m.tier === "open_source_mcp" || m.runtime?.mode === "stdio_mcp") return "mcp";
  return "cli";
}

function authOf(m: RawManifest): AuthKind | "providers" {
  const a = m.auth ?? {};
  if (Array.isArray(a.providers) && a.providers.length > 1) return "providers";
  const f = (a.flow ?? (a.providers?.[0]?.flow ?? "none")) as AuthKind;
  return AUTH_KINDS.includes(f) ? f : "none";
}

/**
 * Who makes it, from its source's address: `github.com/Tencent/BrowserSkill` is Tencent's, `github.com/pill-tech/…` Pill's
 * (never a member's own plugin, whatever source it names). An owner that is the integration's own name but for its
 * capitals is spelled as the name is ("Tailscale", "KiCad"); any other as the account is, an honest credit.
 */
export function byOf(m: RawManifest): string {
  const owner = /^https:\/\/(?:github\.com|gitlab\.com|codeberg\.org)\/([^/]+)/.exec(m.upstream_repo ?? "")?.[1] ?? "";
  if (tierOf(m) === "plugin") return owner;
  if (/^https:\/\/github\.com\/pill-tech(?:\/|$)/i.test(m.upstream_repo ?? "")) return "Pill";
  return [m.display_name, m.name].find((n) => n?.trim().toLowerCase() === owner.toLowerCase())?.trim() ?? owner;
}

/** One typed name before a fixed domain of two or more names: a vendor's subdomain per company. */
const PINNED_SUBDOMAIN = /^\{([a-z][a-z0-9_]*)\}((?:\.[a-z0-9-]+){2,})$/;

/** The input a member's subdomain is typed in and the domain after it (`.bamboohr.com`), where a hosted server's host is one. */
export function pinnedSubdomain(host: string | undefined, way: { fields?: ReadonlyArray<{ name: string; type?: string }> }): { input: string; domain: string } | undefined {
  const [, input = "", domain = ""] = PINNED_SUBDOMAIN.exec(host ?? "") ?? [];
  return domain && way.fields?.some((f) => f.name === input && (f.type ?? "text") === "text") ? { input, domain } : undefined;
}

/**
 * A company's subdomain out of what was typed or pasted for it: `Acme`, `acme.bamboohr.com` and
 * `https://acme.bamboohr.com/home` are all `acme`. Anything else is left for the field's pattern, and the hub, to refuse.
 */
export function tidySubdomain(raw: string, domain: string): string {
  const v = raw
    .trim()
    .replace(/^https?:\/\//i, "")
    .replace(/[/?#].*$/s, "")
    .toLowerCase();
  return v.endsWith(domain) ? v.slice(0, -domain.length) : v;
}

/**
 * A hosted server's host. A template's host whose every placeholder is a select of a way in (`ways`) is kept as written
 * (`{region.mcp}`, filled from the chosen option by `serverHost`), and so is one typed name before a fixed domain
 * (`{subdomain}.bamboohr.com`); any other (`https://{endpoint}`: an input a member types) has no host until a profile
 * gives one, so it is "" (never a brace, never a percent-encoded one).
 */
export function hostOf(url: string | undefined, ways: readonly (RawWay | undefined)[] = []): string {
  if (!url) return "";
  const host = /^https:\/\/([^/?#]*)/i.exec(url)?.[1] ?? "";
  if (/[{}]/.test(host)) {
    if (ways.some((w) => w && pinnedSubdomain(host, w))) return host;
    const selects = new Set(ways.flatMap((w) => w?.fields ?? []).filter((f) => f.type === "select").map((f) => f.name));
    const names = [...host.matchAll(/\{([a-z][a-z0-9_]*)(?:\.[a-z][a-z0-9_]*)?\}/g)].map((m) => m[1] ?? "");
    const rest = host.replace(/\{[a-z][a-z0-9_]*(?:\.[a-z][a-z0-9_]*)?\}/g, "");
    // Kept as written: a browser's URL parser may percent-encode the braces `serverHost` fills.
    return names.length && names.every((n) => selects.has(n)) && /^[a-z0-9.:-]*$/i.test(rest) ? host.toLowerCase() : "";
  }
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

/** Whether a hosted server is the member's own (`auth.remote_mcp_api_key.allow_custom_host`, on any way in). */
export function customHostOf(m: RawManifest): boolean {
  if (m.runtime?.mode !== "remote_mcp") return false;
  const ways = [m.auth, ...(m.auth?.providers ?? [])];
  return ways.some((w) => w?.remote_mcp_api_key?.allow_custom_host === true);
}

/** What a routine can wait on as it is: not one kept for live subscriptions, nor one that runs only for one thing named to it. */
function triggersOf(m: RawManifest): Trigger[] {
  return (m.triggers ?? [])
    .filter((t) => !t.subscription_only)
    .map((t) => ({ id: t.id, name: t.name, how: t.kind === "stream" ? "stream" : "poll", every: t.kind === "stream" ? undefined : Number(t.poll_interval_secs ?? 30), ...(Object.values(t.params ?? {}).some((p) => p.required) ? { asks: true } : {}), ...(t.kind === "mcp_poll" ? { tool: true } : {}), ...(t.filter_script_supported === false ? { whole: true } : {}) }));
}

/**
 * The triggers its page lists. The routine sheet asks for no parameter, so one that needs any could only be refused
 * there: an agent sets those up. They stay in `triggers`, by which a routine already on one is named.
 */
export const listedTriggers = (e: Pick<Entry, "triggers">): Trigger[] => e.triggers.filter((t) => !t.asks);

/** A manifest as the catalog's entry (6.7 rule 1). */
export function toEntry(m: RawManifest): Entry | null {
  const id = catalogId(m);
  const cat = categoryOf(m.category)?.id;
  if (!id || !cat) return null;
  const shown = (m.display_name ?? "").trim() || m.name;
  const group = categoryOf(cat)!.groups.some((g) => g.id === m.subcategory) ? m.subcategory : undefined;
  const os = (m.runtime?.os_support ?? []).map((o) => OS_WORD[o.toLowerCase()] ?? o);
  const levels = (m.runtime?.capability_tiers ?? []).filter((l): l is Level => LEVELS.includes(l));
  const local = m.runtime?.execution_locality === "local_host_only" || m.runtime?.execution_locality === "macos_node_only";
  const tier = tierOf(m);
  const remote = tier === "remote";
  const customHost = remote && customHostOf(m);
  const line = (m.summary ?? "").trim();
  // Pill's own alone: a member's plugin says its name as they gave it, whatever id it has.
  const said = () => (tier === "plugin" ? undefined : integrationSaid(id));
  return {
    id,
    manifestId: m.id,
    get name() { return said()?.[1] ?? shown; },
    get line() { return said()?.[0] ?? line; },
    en: { name: shown, line },
    cat,
    group: group ?? (m.subcategory || undefined),
    tier,
    auth: authOf(m),
    runs: {
      name: m.display_name && m.display_name !== m.name ? m.name : undefined,
      program: remote ? undefined : (m.binary_name ?? m.runtime?.command),
      by: byOf(m),
      license: remote ? undefined : m.license,
      source: m.upstream_repo,
      host: remote && !customHost ? hostOf(m.runtime?.remote_mcp_url, [m.auth, ...(m.auth?.providers ?? [])]) || undefined : undefined,
      customHost,
      strategy: m.install?.strategy,
    },
    aliases: [...(m.aliases ?? [])],
    tags: [...(m.tags ?? [])],
    levels: levels.length ? LEVELS.filter((l) => levels.includes(l)) : [],
    triggers: triggersOf(m),
    os: os.length && !ALL_OS.every((o) => os.includes(o)) ? ALL_OS.filter((o) => os.includes(o)) : undefined,
    about: m.about,
    instead: m.instead ? { id: catalogId({ id: m.instead.id }), says: m.instead.says } : undefined,
    perMachine: !!m.runtime?.per_machine,
    // Every connected integration is reachable from other machines and cloud sandboxes by default: a manifest can no
    // longer shut it (the hub's `Entry::proxy_allowed` is always true). The one way it is off is the owner's switch,
    // `connection.proxy_allowed = false`, drawn on every entry a machine runs (not a vendor's own server, which the hub
    // calls itself for every machine). Never keyed off the hub's `runtime.proxy_opt_in`.
    proxyAllowed: true,
    proxyOptIn: tier !== "remote",
    local,
    setup: m.auth ?? {},
    setupNote: m.setup_note,
    setupUrl: m.setup_url,
    setupLabel: m.setup_label,
    setupSteps: (m.setup_steps ?? []).map((s) => s.text).filter(Boolean),
    setupStepItems: (m.setup_steps ?? []).filter((s) => !!s.text).map((s) => ({ text: s.text, ...(s.copy ? { copy: s.copy } : {}), ...(s.url ? { url: s.url } : {}) })),
    plugin: tier === "plugin",
    agentManagedNode: m.agent_managed_node === true,
    raw: m,
  };
}

/**
 * The catalog the screens read: each manifest once (a later one with the same id replaces an earlier one, so the
 * hub's answer wins over the bundled roster), the held-back entries left out, in the roster's order and then by name.
 */
export function buildCatalog(...lists: ReadonlyArray<readonly RawManifest[]>): Entry[] {
  const by = new Map<string, Entry>();
  for (const list of lists) for (const m of list) {
    const e = toEntry(m);
    if (e && !hidden(e.id) && !hidden(e.manifestId)) by.set(e.id, e);
  }
  const at = (id: string) => {
    const i = ROSTER_ORDER.indexOf(id);
    return i < 0 ? ROSTER_ORDER.length : i;
  };
  const shelfAt = (e: Entry) => {
    const c = CATEGORY_IDS.indexOf(e.cat);
    const groups = categoryOf(e.cat)!.groups;
    const g = groups.findIndex((x) => x.id === e.group);
    return c * 100 + (g < 0 ? 99 : g);
  };
  return [...by.values()].sort((a, b) => shelfAt(a) - shelfAt(b) || at(a.id) - at(b.id) || inEnglishName(a).localeCompare(inEnglishName(b)));
}
/** An entry's name in English, whatever the app speaks: what the record keeps, and what an agent is told. */
export const inEnglishName = (e: Pick<Entry, "name" | "en">): string => e.en?.name ?? e.name;
/** Its name and line in English where they are said in another language, for a search to find it by; undefined in English. */
export const englishToo = (e: Pick<Entry, "name" | "line" | "en">): Entry["en"] => (e.en && (e.en.name !== e.name || e.en.line !== e.line) ? e.en : undefined);

export const entryOf = (cat: readonly Entry[], id: string | undefined): Entry | undefined => cat.find((e) => e.id === id || e.manifestId === id);
const heldBack = new Map<string, Entry | undefined>();
/** The entries `namedEntry` gives for ones not in the catalog: they have no page. */
const pageless = new WeakSet<object>();
/**
 * An integration's entry for what already names it (an access request, a profile to sign in again), one held back from
 * the catalog too: connected before it was, it can still be asked for, and the member must read which one it is and keep
 * it signed in. Never for a list, a search or a link: a held-back entry has no page (`settingsPathOf`).
 */
export function namedEntry(cat: readonly Entry[], id: string | undefined): Entry | undefined {
  const e = entryOf(cat, id);
  if (e || !id || !(hidden(id) || STAGED_CATALOG_FEATURES.has(id))) return e;
  // Read once: the same entry each time, so what reads it is not drawn again.
  if (!heldBack.has(id)) {
    const m = BUNDLED_MANIFESTS.find((x) => x.id === id || catalogId(x) === id);
    const held = (m && toEntry(m)) ?? undefined;
    if (held) pageless.add(held);
    heldBack.set(id, held);
  }
  return heldBack.get(id);
}
/**
 * The state of a connection whose built-in is held back from the catalog (`hidden`), made before it was: it stays
 * callable (whether it runs is its server's or CLI's to say: Microsoft Sentinel's does not start in the sandbox), with
 * nothing to fix here, and is never counted as connected.
 */
export const UNLISTED: Health = { get word() { return UNLISTED_WORD(); }, fault: false, why: "", notYet: true };
/**
 * The connections made before their built-in was held back, each with its entry: it has no page, so its row disconnects it.
 * `cat`: the catalog once the hub has said what it offers; one offered only where the hub says so (`STAGED_CATALOG_FEATURES`)
 * and not in it is held back there too. Left out before then, when none of those is called Unlisted.
 */
export const unlistedOf = (connections: readonly ConnectionRow[], cat?: readonly Entry[]): Array<{ k: ConnectionRow; e: Entry }> =>
  connections.flatMap((k) => {
    const back = hidden(k.integration_id) || (!!cat && STAGED_CATALOG_FEATURES.has(k.integration_id) && !entryOf(cat, k.integration_id));
    const e = k.tier !== "custom" && back ? namedEntry([], k.integration_id) : undefined;
    return e ? [{ k, e }] : [];
  });
/** Every id the manifests of these lists go by: each one's catalog id and its own. */
export const shippedIds = (...lists: ReadonlyArray<ReadonlyArray<Pick<RawManifest, "id" | "folder">>>): ReadonlySet<string> => new Set(lists.flatMap((l) => l.flatMap((m) => [m.id, catalogId(m)])));
/** The state of a connection whose integration no catalog ships any more: nothing to fix, and never counted as connected. */
export const REMOVED: Health = { get word() { return RETIRED_WORD(); }, fault: false, why: "", notYet: true };
/** Retired built-ins whose name is not their id's words capitalized, by catalog id. Add such a one in the commit that deletes its manifest. */
const RETIRED_NAMES: ReadonlyMap<string, string> = new Map([["papis", "papis"]]);
/** A retired integration's name: its own spelling where kept, else its id's words ("actual-budget" is "Actual Budget"). */
export const retiredName = (integration: string): string => {
  const id = catalogId({ id: integration });
  return RETIRED_NAMES.get(id) ?? id.split(/[-_]+/).filter(Boolean).map(cap).join(" ");
};
/** The name of a connection with no page: its entry's where it is only held back, else its retired one's. */
export const pagelessName = (integration: string): string => namedEntry([], integration)?.name ?? retiredName(integration);
/**
 * The connections whose built-in integration is gone from the catalog (`shipped`: the ids of every manifest the app
 * and the hub have; undefined until the hub has said, when none is called gone). Not one that ships and is only not
 * offered here (held back, or with no way in this hub takes): it is kept. Not a custom one: a plugin has its own row
 * (the hub lists one it lost too), and another forge's `git` its account's.
 */
export const removedOf = (connections: readonly ConnectionRow[], shipped: ReadonlySet<string> | undefined): ConnectionRow[] =>
  shipped ? connections.filter((k) => k.tier !== "custom" && !shipped.has(k.integration_id)) : [];
/**
 * The machines a retired connection's sign-ins are on. `on`: those its profiles name themselves, the only ones a row or
 * a confirm says. `maybe`: with them, the connection's own default for a profile that names none. Setup keeps a default
 * for a hosted server too, whose sign-in Pill keeps, and nothing left says which it was.
 */
export function removedHosts(k: ConnectionRow, profiles: readonly ProfileRow[]): { on: string[]; maybe: string[] } {
  const each = (of: (p: ProfileRow) => string | undefined) => [...new Set(profiles.map(of).filter((id): id is string => !!id))];
  return { on: each((p) => p.node_id), maybe: each((p) => profileMachine(k, p)) };
}
/** What its confirm says goes: each sign-in by name, and the machine they are on (`on`) where it is one still listed. */
export function removedLead(profiles: readonly ProfileRow[], on: readonly string[], machines: readonly Machine[]): string {
  if (!profiles.length) return "";
  const one = profiles.length === 1;
  const at = on.length === 1 ? machines.find((m) => m.id === on[0])?.name : undefined;
  return t(one ? "settingsInline.catalog.signInsRemoved.yes" : "settingsInline.catalog.signInsRemoved.no", { said: said(profiles.map((p) => p.name)), v: at ? t("settingsInline.catalog.from", { at }) : "" });
}
/**
 * What its toast adds where a sign-in may be left behind: the hub's wipe does not reach a machine that is away, nor one
 * that is gone. `hosts` is `removedHosts`' `maybe`; `loaded`, that the machines have come (before, each only looks
 * gone). "" where every one is connected, or not known yet.
 */
export function removedLeft(hosts: readonly string[], machines: readonly Machine[], loaded: boolean): string {
  const at = hosts.map((id) => machines.find((m) => m.id === id));
  const away = at.flatMap((m) => (m && m.heard !== false && !m.connected ? [m.name] : []));
  const gone = loaded && at.some((m) => !m);
  if (!away.length) return gone ? t("settingsInline.catalog.signMayStill", { goneIn: GONE_IN() }) : "";
  const names = gone ? [...away, GONE_IN()] : away;
  return t(names.length === 1 ? "settingsInline.catalog.signMayStillWhichNot.one" : "settingsInline.catalog.signMayStillWhichNot.many", { said: said(names, "machines") });
}
/** An integration's page in Settings, or its profile's; none (`[]`) for one held back, which has no page. */
export const settingsPathOf = (e: Pick<Entry, "id"> | undefined, p?: Pick<ProfileRow, "id" | "slug">): string[] => (!e || hidden(e.id) || pageless.has(e) ? [] : p ? [e.id, p.slug || p.id] : [e.id]);
/**
 * The tool an integration signs in with, where it has one: its own `setup`'s, never a way's. Detail's "Moves with" and
 * the sign-in sheet's gone copy both read it, so what the sheet says is what the page draws.
 */
export const signsInWith = (catalog: readonly Entry[], e: Pick<Entry, "setup">): Entry | undefined => {
  const need = e.setup.requires_integrations?.[0];
  return need ? entryOf(catalog, need) : undefined;
};
export const inCategory = (cat: readonly Entry[], id: string): Entry[] => cat.filter((e) => e.cat === id);

/** The count the catalog's section says: "82 built in, 2 of your own". Computed, never typed. */
export function catalogNote(builtIns: number, plugins: number): string {
  return plugins ? t("settingsInline.catalog.builtOwn", { builtIns, plugins }) : t("settingsInline.catalog.built", { builtIns });
}

/** The names an entry answers to beside its own (5.1): the tool that runs, its program, what else people call it. */
export function others(e: Pick<Entry, "name" | "en" | "runs" | "aliases">): string[] {
  const seen = new Set([e.name.toLowerCase(), inEnglishName(e).toLowerCase()]);
  const out: string[] = [];
  for (const n of [e.runs.name, e.runs.program, ...e.aliases]) {
    if (!n || seen.has(n.toLowerCase())) continue;
    seen.add(n.toLowerCase());
    out.push(n);
  }
  return out;
}

/** What "What runs" says of the tool (7.1): its own name, and its program where that is another word. */
export function toolSays(e: Pick<Entry, "runs">): { name?: string; program?: string } {
  const bare = (t: string | undefined) => (t ?? "").toLowerCase().replace(/[^a-z0-9]/g, "");
  const r = e.runs;
  if (!r.name) return r.program ? { program: r.program } : {};
  return r.program && bare(r.program) !== bare(r.name) ? { name: r.name, program: r.program } : { name: r.name };
}

/** The company whose account an entry signs in with, where the entry is one of its products by another name. */
const VENDORS: ReadonlyMap<string, string> = new Map([["jira", "Atlassian"], ["confluence", "Atlassian"]]);
/**
 * The service a hosted server signs in to, in words: the integration's own name ("Notion", "CourtListener"), or its
 * company's where that is another (`VENDORS`: Jira's is Atlassian). Never the owner of its source on GitHub
 * ("freelawproject"). Not who runs the server: Adobe runs Frame.io's.
 */
export const vendorOf = (e: Pick<Entry, "id" | "name">): string => VENDORS.get(e.id) ?? e.name;

/** "Open source, MIT"; a hosted server says where it runs, never who runs it. */
export function licenseSays(e: Pick<Entry, "tier" | "runs" | "name">): string {
  if (e.tier === "remote") return e.runs.customHost ? t("settingsInline.catalog.runOwnServer") : t("settingsInline.catalog.runHostedServer");
  return e.runs.license ? t("settingsInline.catalog.openSource", { license: e.runs.license }) : t("settingsInline.setupKinds.openSource");
}

/**
 * What "Version" says of the program. One Pill never downloads (`system_binary`) has no pinned version and no download
 * to check: a helper of Pill's own comes with Pill, any other is the member's to install (true whether or not it is
 * there yet). Homebrew's (`brew_fallback`) is its current release, else the machine's own copy: neither is checked. A
 * plugin of the member's own never comes with Pill, whatever source it names.
 */
export function versionSays(e: Pick<Entry, "plugin" | "runs">): { value: string; line?: string } {
  if (e.runs.strategy === "system_binary") return { value: !e.plugin && e.runs.by === "Pill" ? t("settingsInline.catalog.comesPill") : t("settingsInline.catalog.ownInstall") };
  if (e.runs.strategy === "brew_fallback") return { value: t("settingsInline.catalog.homebrewOwnInstall") };
  return { value: t("settingsInline.catalog.pinned"), line: t("settingsInline.catalog.downloadCheckedBeforeRuns") };
}

// ------------------------------------------------------------------ the search (5.1, B0.6 Rev 2)

/** Words cut at anything that is not a letter or a digit, in lower case: "fly.io" is "fly" and "io". */
export const wordsOf = (text: string): string[] => text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
/** The words of a text and the parts of its joined names: "GitHub" also answers to "hub"; "WP-CLI" to "wp", "cli". */
export const partsOf = (text: string): string[] => [...wordsOf(text), ...(text.match(/[A-Z]+(?![a-z])|[A-Z]?[a-z]+|[0-9]+/g) ?? []).map((t) => t.toLowerCase())];
/** Whether a typed word begins one of the text's; one in Chinese, which has no spaces, stands anywhere in it. */
const hasWord = (text: string) => {
  const p = partsOf(text);
  return (w: string) => p.some((t) => t.startsWith(w) || (/\p{Script=Han}/u.test(w) && t.includes(w)));
};

/** One thing a search reads: an entry or a plugin, with what it is matched against. */
export interface Findable {
  key: string;
  name: string;
  line: string;
  /** Its shelf's own name (category and subcategory): the tie-break. */
  home: string;
  /** Its shelf, its tier and its tags: the last tier of rank. */
  near: string;
  /** Its other names, as written. */
  others: string[];
  /** Its name and line in English, where they are said in another language: found as in an app in English. */
  en?: { name: string; line: string };
}

export interface Found {
  key: string;
  /** 0 a name that starts with what was typed, 1 a name holding every word, 2 the name and line, 3 another name, 4 its shelf or tags. */
  rank: number;
  /** The other name it was found by, as written, where only that answers: said at the row's end. */
  by: string;
}

/** A name of the app's own as a search reads it: as it is shown, and in English, which finds it in any language. */
export const bothNames = (of: { name: string; en: string } | undefined): string => (!of ? "" : of.name === of.en ? of.name : `${of.name} ${of.en}`);
const shelfName = (cat: string | undefined, group: string | undefined) => {
  const c = categoryOf(cat);
  return `${bothNames(c)} ${bothNames(c?.groups.find((g) => g.id === group))}`.trim();
};
/** What a tier is called, as `bothNames` says a name. */
const tierNames = { remote: () => bothNames({ name: TIER_WORD.remote, en: tIn("en", "settingsInline.catalog.officialRemoteMcp") }), plugin: () => bothNames({ name: TIER_WORD.plugin, en: tIn("en", "settingsInline.settings.custom2") }) };

export const findableEntry = (e: Entry): Findable => ({
  key: e.id,
  name: e.name,
  line: e.line,
  home: shelfName(e.cat, e.group),
  near: `${shelfName(e.cat, e.group)} ${e.tags.join(" ")} ${e.tier === "remote" ? tierNames.remote() : ""}`,
  others: others(e),
  en: englishToo(e),
});

/** A connection with no page (retired, or held back), by its name, its other names and the id the record keeps it under. */
export const findableRemoved = (key: string, k: Pick<ConnectionRow, "integration_id">): Findable => {
  const e = namedEntry([], k.integration_id);
  const name = pagelessName(k.integration_id);
  return { key, name, line: "", home: "", near: "", others: [...new Set([...(e ? others(e) : []), k.integration_id])].filter((n) => n.toLowerCase() !== name.toLowerCase()) };
};

export const findablePlugin = (p: PluginRow): Findable => ({
  key: `plugin:${p.id}`,
  name: p.name,
  line: p.line,
  home: shelfName(p.cat, p.group),
  near: `${shelfName(p.cat, p.group)} ${tierNames.plugin()}`,
  others: [p.program, ...(p.aliases ?? [])].filter((n): n is string => !!n && n.toLowerCase() !== p.name.toLowerCase()),
});

/**
 * What the typed words find, best first (5.1). Each word must begin a word (or a part of a joined name) of the name,
 * the line, another name or the shelf. Ranked by the first of five that answers; as good, the one whose shelf's own
 * name answers too comes first; then the order given. Only marks typed ("++") find nothing.
 */
export function search(items: readonly Findable[], query: string): Found[] {
  const words = wordsOf(query);
  if (!words.length) return [];
  const typed = words.join(" ");
  const out: Array<Found & { exact: number; off: number; at: number }> = [];
  items.forEach((it, at) => {
    const names = it.en && it.en.name !== it.name ? [it.name, it.en.name] : [it.name];
    const inName = names.map(hasWord);
    const said = hasWord(`${it.name} ${it.line} ${it.en?.name ?? ""} ${it.en?.line ?? ""}`);
    const other = it.others.map((o) => [o, hasWord(o)] as const);
    // The words the row's own name and line do not answer.
    const rest = words.filter((w) => !said(w));
    const around = hasWord(it.near);
    const byOther = (w: string) => other.some(([, hit]) => hit(w));
    if (!rest.every((w) => around(w) || byOther(w))) return;
    // Another name outranks the shelf and the tags, even where a tag says the same word ("terraform" is both an
    // alias of OpenTofu and one of its tags): every word left is another name's, so it ranks 3 and says that name.
    const viaOther = rest.length > 0 && rest.every(byOther);
    const lone = viaOther ? rest : rest.filter((w) => !around(w));
    const by = lone.length ? (other.find(([, hit]) => lone.some(hit))?.[0] ?? "") : "";
    const own = names.map((n) => wordsOf(n).join(" "));
    const rank = own.some((n) => n.startsWith(typed)) ? 0 : inName.some((has) => words.every(has)) ? 1 : !rest.length ? 2 : viaOther ? 3 : 4;
    // A name said whole leads the names it begins ("Figma" before "Figma Code Connect").
    out.push({ key: it.key, rank, by, exact: own.includes(typed) ? 0 : 1, off: words.every(hasWord(it.home)) ? 0 : 1, at });
  });
  return out.sort((a, b) => a.rank - b.rank || a.exact - b.exact || a.off - b.off || a.at - b.at).map(({ key, rank, by }) => ({ key, rank, by }));
}

/** What the search's status region says. */
export const resultsSay = (n: number): string => (n ? t(n === 1 ? "settingsInline.catalog.results.one" : "settingsInline.catalog.results.many", { n: String(n) }) : t("settingsInline.catalog.noResults"));

// ------------------------------------------------------------------ addresses (2)

/** Words an address part may not be: the app's own, and this area's three. */
export const TAKEN_PARTS: ReadonlySet<string> = new Set("p t inbox needs new runs queue roles files board wiki usage assistant settings c o i all plugins add".split(" "));

/** An address part for a name the member typed: "Client A" is `client-a`; never a taken word, never one in use. */
export function slug(name: string, used: readonly string[] = []): string {
  const base = name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "profile";
  let id = TAKEN_PARTS.has(base) ? `${base}-1` : base;
  for (let n = 2; used.includes(id); n++) id = `${base}-${n}`;
  return id;
}

// ------------------------------------------------------------------ machines

const KIND_OF: Record<string, string> = { get macOS() { return t("settingsInline.catalog.mac"); }, get Linux() { return t("settingsInline.catalog.linuxMachine"); }, get Windows() { return t("settingsInline.catalog.windowsMachine"); } };
/** The machine it needs, with no article, where it does not run on every system: "Mac", "Mac or Linux machine"; else "machine". */
export const needs = (e: Pick<Entry, "os">): string => (e.os?.length ? e.os.map((o) => KIND_OF[o] ?? o).join(t("settingsInline.catalog.or")) : t("settingsInline.catalog.anyMachine"));

/** The words a distribution names itself by (`Ubuntu 24.04`, `Red Hat 9.4`, `Pop!_OS`): Linux. 1:1 with `proto::os_kind_of`. */
const LINUX_WORDS: ReadonlySet<string> = new Set(
  "linux ubuntu debian fedora centos rhel red rocky almalinux alma alpine arch manjaro opensuse suse sles nixos gentoo amazon mint pop raspbian kali void endeavouros elementary zorin oracle photon flatcar clear wolfi chainguard".split(" "),
);

/**
 * A machine's system as these screens say it (`macOS`, `Linux`, `Windows`), read from its own words for itself
 * (`macOS 27`, `Darwin`, `Ubuntu 24.04`, `Windows 11`) exactly as the hub and machine read them (`proto::os_kind_of`):
 * "" where the words are empty or name no system known for sure, so a machine of unknown system is never refused on a
 * guess.
 */
export function osWord(os: string | undefined): string {
  const said = (os ?? "").trim().toLowerCase();
  if (!said) return "";
  // Whole words only, split on anything not a letter or digit: `macOS 27`, `Mac OS X`, `OS X`, `Darwin`.
  const words = said.split(/[^\p{Alphabetic}\p{N}]+/u).filter(Boolean);
  const pair = (a: string, b: string): boolean => words.some((w, i) => w === a && words[i + 1] === b);
  if (words.some((w) => w === "macos" || w === "mac" || w === "darwin" || w === "osx") || pair("mac", "os") || pair("os", "x")) return "macOS";
  if (said.includes("windows")) return "Windows";
  return words.some((w) => LINUX_WORDS.has(w)) ? "Linux" : "";
}

export interface Eligible {
  id: string;
  name: string;
  ok: boolean;
  /** Why not, in two or three words: "Needs a Mac", "Not for Windows", "Not connected", "No screen". */
  why: string;
}

/**
 * Every machine, with whether it can keep this entry and, where not, why. `screen`: the kind needs the member at the
 * machine (a QR, a browser, an extension), so a machine with no screen cannot.
 */
export function eligible(e: Pick<Entry, "os">, machines: readonly Machine[], opts: { screen?: boolean } = {}): Eligible[] {
  return machines.map((n) => {
    const os = osWord(n.os);
    const off = !!e.os?.length && !!os && !e.os.includes(os);
    const why = off ? (e.os!.length === 1 && e.os![0] === "macOS" ? t("settingsInline.catalog.needsMac") : t("settingsInline.catalog.not", { os })) : n.heard !== false && !n.connected ? t("settingsInline.harnesses.notConnected") : opts.screen && !n.screen ? t("settingsInline.catalog.noScreen") : "";
    return { id: n.id, name: n.name, ok: !why, why };
  });
}

/** The machine a new connection starts on: the hub's when it can, else the first that can. */
export function firstHost(e: Pick<Entry, "os">, machines: readonly Machine[], opts: { screen?: boolean; here?: string } = {}): string {
  const can = eligible(e, machines, opts).filter((n) => n.ok);
  return (can.find((n) => n.id === opts.here) ?? can.find((n) => machines.find((m) => m.id === n.id)?.hub) ?? can[0])?.id ?? "";
}

/** What a machine that is no longer listed is called: on its own (a row's value), and inside a sentence. */
export const GONE = () => t("settingsInline.catalog.machineGone");
export const GONE_IN = () => t("settingsInline.catalog.machineGone2");
/** A machine's name, standing on its own (a row's value): "A machine that is gone" where it is no longer listed. */
export const machineName = (machines: readonly Machine[], id: string | undefined): string => machines.find((m) => m.id === id)?.name ?? GONE();
/** A machine's name (`machineName`), or "" while the machines are on their way (`loaded` false) and it is not among them: only looked for, never gone. */
export const listedMachine = (machines: readonly Machine[], id: string | undefined, loaded: boolean): string => (loaded || machines.some((m) => m.id === id) ? machineName(machines, id) : "");
/**
 * Where a hosted MCP server's sign-in is kept (an OAuth sign-in or an API key alike): the hub's own key store, never a
 * paired machine. The hub's machine by name where it is listed, else "This hub".
 */
export const hubName = (machines: readonly Machine[]): string => machines.find((m) => m.hub)?.name ?? t("settingsInline.catalog.hub");
/** The same inside a sentence: "Its sign-in is removed from this hub." */
export const hubIn = (machines: readonly Machine[]): string => machines.find((m) => m.hub)?.name ?? t("settingsInline.catalog.hub2");
/** A machine's name inside a sentence: "The sign-in never leaves a machine that is gone." */
export const machineIn = (machines: readonly Machine[], id: string | undefined): string => machines.find((m) => m.id === id)?.name ?? GONE_IN();

/**
 * The integrations whose every profile keeps a machine of its own (Rulings 8 and 43): Your Browser, Docker, Tailscale
 * and iMessage, beside any whose manifest says `per_machine`, a machine's own tool and a browser's extension.
 */
export const EACH_MACHINE: ReadonlySet<string> = new Set(["your-browser", "docker", "tailscale", "imessage"]);
/** Whether each profile keeps its own machine: the one rule Detail, the sheet, a machine's page and health read. */
export const eachMachine = (e: Pick<Entry, "id" | "perMachine"> & Partial<Pick<Entry, "local" | "auth">>): boolean =>
  !!e.perMachine || EACH_MACHINE.has(e.id) || !!e.local || e.auth === "extension_pair";

/** The machine a profile is on: its own where the entry keeps one for each profile, else the connection's. */
export const profileMachine = (k: ConnectionRow | undefined, p: ProfileRow | undefined): string => p?.node_id || k?.default_node_id || "";

/** Where a hosted server runs, where no address of its own can be said. */
export const YOUR_SERVER = () => t("settingsInline.catalog.server");
export const HOSTED_SERVER = () => t("settingsInline.catalog.hostedServer");

/**
 * Where a hosted server is, as the list says it: the address its profiles reach (a region's or a sandbox's is its own; the
 * way's default with none), "2 servers" where they reach several, "Hosted server" where no one address can be said.
 */
export function serverOn(e: Pick<Entry, "runs" | "setup">, profiles: readonly Pick<ProfileRow, "fields">[] = []): string {
  if (e.runs.customHost) return YOUR_SERVER();
  const hosts = new Set((profiles.length ? profiles : [undefined]).map((p) => serverHost(e.runs.host, e.setup, p?.fields)).filter(Boolean));
  return hosts.size > 1 ? t("settingsInline.catalog.servers", { n: hosts.size }) : ([...hosts][0] ?? HOSTED_SERVER());
}

/** The same on its page's own "Server" row, and whether it is an address: there "Hosted" alone, "Server" being said. */
export function serverRow(e: Pick<Entry, "runs" | "setup">, profiles?: readonly Pick<ProfileRow, "fields">[]): { says: string; address: boolean } {
  const on = serverOn(e, profiles);
  return { says: on === HOSTED_SERVER() ? t("settingsInline.catalog.hosted") : on, address: on.includes(".") };
}

/**
 * Where it runs, in words: a hosted server's own (`serverOn`), the machines its profiles are on, or its one machine.
 * `loaded`: the machines have come; one not listed before then goes unsaid (`listedMachine`).
 */
export function runsOn(e: Entry, k: ConnectionRow | undefined, profiles: readonly ProfileRow[], machines: readonly Machine[], loaded = true): string {
  if (e.tier === "remote") return serverOn(e, profiles);
  if (eachMachine(e) && profiles.length) return said([...new Set(profiles.map((p) => profileMachine(k, p)))].map((id) => listedMachine(machines, id, loaded)).filter(Boolean), "machines");
  return k?.default_node_id ? listedMachine(machines, k.default_node_id, loaded) : "";
}

// ------------------------------------------------------------------ state, in words (4)

/** Why a machine is away, "" where it is not. One not listed is gone only once the machines have come (`machinesLoaded`). */
const awayWhy = (machines: readonly Machine[], id: string, now: number, machinesLoaded = true): string => {
  const n = machines.find((m) => m.id === id);
  if (!n) return id && machinesLoaded ? t("settingsInline.catalog.machineGone3") : "";
  // Connected, or not known yet (the health has not come): nothing to say.
  if (n.connected || n.heard === false) return "";
  const seen = ago(n.seen, now);
  return seen ? t("settingsInline.catalog.notConnectedLastSeen", { name: n.name, ago: seen }) : t("settingsInline.catalog.notConnected", { name: n.name });
};

/** When a machine was last seen, as a row of its own: none where that is not known. */
export const seenFacts = (seen: number | null | undefined, now: number): Fact[] => {
  const said = ago(seen, now);
  return said ? [{ name: t("settingsInline.devices.lastSeen"), value: cap(said) }] : [];
};

/** The same as rows: the machine that is away, and when it was last seen where that is known. */
const awayFacts = (machines: readonly Machine[], id: string, now: number): Fact[] => [
  { name: t("settingsInline.projectPage.machine"), value: machineName(machines, id) },
  ...seenFacts(machines.find((m) => m.id === id)?.seen, now),
];

/** The machines a state is about, as one row, named up to four: "Machine", or "Machines" for several. */
const machinesRow = (hosts: readonly string[]): Fact => ({ name: hosts.length > 1 ? t("settingsInline.updates.machines3") : t("settingsInline.projectPage.machine"), value: nameAll(hosts, "machines") });

/** How long ago as the kit says it, inside a sentence: "just now", "3 min ago", "2 h ago", "3 d ago", then the date. "" when not known. */
export function ago(at: number | null | undefined, now: number): string {
  return agoWithin(sayAgo(at, now));
}

// ------------------------------------------------------------------ a profile's health (IH-2)

/**
 * A profile's state as the record keeps it: left out on a row from before the checks is `ok`; a word this client does not
 * know yet is `unchecked`, never said to be signed in.
 */
export function authStateOf(p: Pick<ProfileRow, "auth_state">): ProfileAuthState {
  const s = p.auth_state;
  if (s === undefined || s === null || (s as string) === "") return "ok";
  return PROFILE_AUTH_STATES.includes(s) ? s : "unchecked";
}

/** Each state as one word, the same on every screen (a status is a word, never a sentence). */
export const AUTH_STATE_WORD: Readonly<Record<ProfileAuthState, string>> = {
  get ok() { return t("settingsInline.devices.signed"); },
  get expired() { return t("settingsInline.deviceConnections.signedOut"); },
  get permission_revoked() { return t("settingsInline.catalog.notAllowed"); },
  get missing_binary() { return t("settingsInline.harnesses.notInstalled"); },
  get unreachable() { return t("settingsInline.deviceConnections.unreachable"); },
  get locked() { return t("settingsInline.catalog.locked"); },
  get unchecked() { return t("settingsInline.catalog.unchecked"); },
};

/** How a state reads: a fault the member fixes, quiet (still usable, or waiting on something else), or well. */
export type AuthTone = "ok" | "fault" | "quiet";

export function authTone(s: ProfileAuthState): AuthTone {
  if (s === "ok") return "ok";
  return s === "expired" || s === "permission_revoked" || s === "missing_binary" ? "fault" : "quiet";
}

/** Whether agents may still use it: signed in, or signed in and briefly out of reach (the record's `usable()`). */
export const authUsable = (s: ProfileAuthState): boolean => s === "ok" || s === "unreachable";

/** When it was last checked: its own test or the last check that passed, whichever is newer; 0 when never. */
export const checkedAt = (p: Pick<ProfileRow, "last_tested_at" | "health_last_ok_at">): number => Math.max(p.last_tested_at ?? 0, p.health_last_ok_at ?? 0);

/** "Last checked"'s value: "4 min ago", or "Not yet". */
export const checkedSays = (at: number, now = Date.now()): string => cap(ago(at, now)) || t("settingsInline.catalog.notYet");

/** The most characters a check's error prints on a row: the row is scanned, the whole kept on the record. */
export const HEALTH_ERROR_MOST = 140;

/** "Last error"'s value where the check's own words are not plain (JSON, ids, code): the row still says it failed. */
export const HEALTH_ERROR_FALLBACK = () => t("settingsInline.catalog.checkDidNotPass");

/** An answer that is JSON alone: nothing plain to say on the row (its fallback), kept for Details. */
const JSON_BODY = /^(?:\{|\[\s*[{"\]])/;

/**
 * Why its last check failed, short and in words: one line, cut with an ellipsis, nothing secret-shaped (`redact`); ""
 * when it passed or never failed. A tool's noisy output (a box-drawn panel, log lines, its own "run `gh auth login`"
 * hint) is said by its first plain line (`failureCopy`); anything else is the tool's sentence without the raw JSON, ids
 * or docs link the node kept with it (`checkFailureWords`). A Google API turned off since is said as what to do
 * (`apiOff`), as its setup says it. Where nothing plain is left but it never reached its server (a TLS or connection
 * traceback), that is said (`healthReachFallback`); where the tool said so itself, what and where alone (`reachLine`).
 * The whole is kept for Details (`healthErrorDetails`).
 */
export function healthError(p: Pick<ProfileRow, "last_health_error">): string {
  const raw = redact(p.last_health_error).trim();
  if (!raw) return "";
  const plain = apiOff(raw) || (noisy(raw) && !JSON_BODY.test(raw) ? failureCopy(raw, HEALTH_ERROR_FALLBACK()).summary : checkFailureWords(raw.replace(/\s+/g, " "), HEALTH_ERROR_FALLBACK()));
  const said = plain === HEALTH_ERROR_FALLBACK() ? endStop(healthReachFallback(raw)) || plain : reachLine(raw, plain);
  const one = said.replace(/\s+/g, " ").trim();
  return one.length > HEALTH_ERROR_MOST ? `${one.slice(0, HEALTH_ERROR_MOST - 1).trimEnd()}\u2026` : one;
}

/** What its last check said in full, for Details: only where it says more than `healthError`'s line; else "". */
export function healthErrorDetails(p: Pick<ProfileRow, "last_health_error">): string {
  const raw = String(p.last_health_error ?? "");
  if (!raw.trim()) return "";
  const whole = cleanDetails(raw);
  return saysNoMore(whole, healthError(p)) ? "" : whole;
}

/**
 * Whether its last check's error is worth a row: there is one, and it says more than the state already does. An error
 * that is the state's own word ("Locked") with nothing in Details is said by the Status alone.
 */
export const errorSaysMore = (p: Pick<ProfileRow, "last_health_error" | "auth_state">): boolean => {
  const said = healthError(p);
  return !!said && (!saysNoMore(said, AUTH_STATE_WORD[authStateOf(p)]) || !!healthErrorDetails(p));
};

/** The profiles whose last check's error is worth a row: the worst state first, then the newest error. */
export function failingProfiles(profiles: readonly ProfileRow[]): ProfileRow[] {
  const rank = (p: ProfileRow) => ({ fault: 0, quiet: 1, ok: 2 })[authTone(authStateOf(p))];
  return [...profiles].filter(errorSaysMore).sort((a, b) => rank(a) - rank(b) || (b.health_incident_at ?? 0) - (a.health_incident_at ?? 0));
}

// ------------------------------------------------------------------ Assistant auto re-sign-in (IH-2)

/**
 * Whether the member may let their assistant sign it in again by itself: only a sign-in the assistant can finish on the
 * machine alone (a browser session, a device code), as the hub's `auto_reauth_eligible` reads it.
 */
export const autoReauthEligible = (e: Pick<Entry, "auth">): boolean => e.auth === "browser_session" || e.auth === "device_code";

/** A hosted MCP server, its checks run by the hub itself (IH-1): an Official Remote MCP, or a plugin of one. */
export const hostedByHub = (e: Pick<Entry, "tier"> & Partial<Pick<Entry, "raw">>): boolean => e.tier === "remote" || e.raw?.runtime?.mode === "remote_mcp";

/** The standing approval's gate: the whole integration, or one profile of it by its slug. */
export const autoReauthGate = (integration: string, slug?: string): string => `integration.auto_reauth:${integration}${slug ? `:${slug}` : ""}`;

type RuleLike = Record<string, unknown>;
const objOf = (v: unknown): RuleLike => (v && typeof v === "object" && !Array.isArray(v) ? (v as RuleLike) : {});

/** A rule's gate, where it is an active standing approval; "" for any other rule. */
export function standingGate(r: RuleLike): string {
  if (r.state !== undefined && r.state !== "active") return "";
  const kind = objOf(r.kind);
  if (kind.kind !== "standing") return "";
  const gate = objOf(kind.standing).gate;
  return typeof gate === "string" ? gate : "";
}

/** Whether a gate is this integration's: the whole of it (`integration.auto_reauth:<id>`) or one profile (`…:<slug>`). */
export function autoReauthMatches(gate: string, integration: string): boolean {
  const base = autoReauthGate(integration);
  return gate === base || gate.startsWith(`${base}:`);
}

/**
 * Whether the hub honours a rule for the owner's assistant (IH-1 `use_standing`): an active standing approval, for the
 * workspace, for no one role, whose `limits.ends_at` has not passed. Any other rule allows the assistant nothing.
 */
export function honoured(r: RuleLike, now = Date.now()): boolean {
  if (!standingGate(r)) return false;
  if (r.state !== "active") return false;
  if (objOf(r.scope).kind !== "workspace") return false;
  if (r.role !== undefined && r.role !== null && r.role !== "") return false;
  const ends = objOf(objOf(objOf(r.kind).standing).limits).ends_at;
  return !(typeof ends === "number" && ends <= now);
}

/**
 * The active standing approvals for this integration, the whole of it and each of its profiles. `honouredOnly`: only
 * those the hub honours for the assistant (what the switch says); left out, every active one (what Off removes, so
 * nothing the member turned off is left allowing anything).
 */
export const autoReauthRules = <R extends RuleLike>(rules: readonly R[], integration: string, honouredOnly = false, now = Date.now()): R[] =>
  rules.filter((r) => r.state === "active" && autoReauthMatches(standingGate(r), integration) && (!honouredOnly || honoured(r, now)));

/** Where the integration stands: on for all of it, on for some profiles only, or off. Only honoured rules count. */
export function autoReauthState(rules: readonly RuleLike[], integration: string, now = Date.now()): "all" | "some" | "off" {
  const on = autoReauthRules(rules, integration, true, now);
  if (on.some((r) => standingGate(r) === autoReauthGate(integration))) return "all";
  return on.length ? "some" : "off";
}

/** Where a profile stands: on for the whole integration, on for this profile alone, or off. Only honoured rules count. */
export function autoReauthOf(rules: readonly RuleLike[], integration: string, slug?: string, now = Date.now()): "integration" | "profile" | "off" {
  const on = autoReauthRules(rules, integration, true, now).map(standingGate);
  if (on.includes(autoReauthGate(integration))) return "integration";
  return slug && on.includes(autoReauthGate(integration, slug)) ? "profile" : "off";
}

/**
 * A vault's standing state (NI-W4), said once on a page, on its Vault row: `Locked` as a chip, and how it opens under
 * the row's name, `Unlocks each time in Inbox`. Never a sentence, never a mid-dot.
 */
export const VAULT_LOCKED = { get word() { return t("settingsInline.catalog.locked"); }, get how() { return t("settingsInline.catalog.unlocksEachTimeInbox"); } } as const;

/**
 * How a locked vault reads where the hub does not offer the unlock per lease (`vault_lease` in `features.ts`): as it did
 * before there was one, with no row, no fact and no field of it.
 */
export const VAULT_CANNOT = () => t("settingsInline.catalog.pillCannotUnlockHereYet");

/** The same as one fact of the sign-in sheet, where there is no vault yet to call locked. */
export const VAULT_UNLOCKS = { get k() { return t("settingsInline.catalog.unlocks"); }, get v() { return t("settingsInline.catalog.eachTimeInbox"); } } as const;

/** The same row while a lease's unlock runs (NI-W4): the vault open for that one lease, and how long it still is. */
export const VAULT_OPEN = { get word() { return t("settingsInline.catalog.unlocked"); }, get left() { return t("settingsInline.catalog.vaultLocks"); } } as const;

/**
 * Until when a vault stands open now, read from the lease parts that show it so: the latest unlock still running of any
 * of `profiles` (a lease that names no profile draws on the integration's only one). None: it is locked.
 */
export function vaultOpenUntil(asks: readonly Record<string, unknown>[], integration: string, profiles: readonly { id: string }[], now: number): number | null {
  let until: number | null = null;
  for (const ask of asks) {
    for (const part of Array.isArray(ask.parts) ? ask.parts : []) {
      const s = (part as { spec?: Record<string, unknown> } | null)?.spec;
      if (!s || s.kind !== "secret_lease" || s.vault_state !== "unlocked") continue;
      if (String(s.vault_integration ?? "").trim().toLowerCase() !== integration) continue;
      if (s.vault_profile_id && !profiles.some((p) => p.id === s.vault_profile_id)) continue;
      const at = typeof s.vault_unlocked_until === "number" ? s.vault_unlocked_until : 0;
      if (at > now && at > (until ?? 0)) until = at;
    }
  }
  return until;
}

/** Whether an entry is a password vault that unlocks per lease (Bitwarden, OpenBao): it signs in as a vault. */
export const isLeaseVault = (e: Pick<Entry, "auth">): boolean => e.auth === "session_vault";

/**
 * Whether a profile is a vault at rest: locked, as it always stands between leases, its sign-in good. Its Vault row says
 * `Locked`; its Status and its row in a list say what any profile signed in does, never the lock a second time.
 */
export const vaultAtRest = (e: Pick<Entry, "auth">, p: Pick<ProfileRow, "auth_state">): boolean => isLeaseVault(e) && p.auth_state === "locked";

/**
 * What a profile that left its sign-in is called on every screen, by how it signs in (Settings' `againWords`): a
 * machine's permission is Not allowed, a browser Not paired, anything else Signed out (a vault too: `Locked` is how one
 * signed in stands).
 */
export function goneWord(auth: string): string {
  if (auth === "local_permission") return t("settingsInline.catalog.notAllowed");
  if (auth === "extension_pair") return t("settingsInline.catalog.notPaired");
  return t("settingsInline.deviceConnections.signedOut");
}

/**
 * What a connection that is not signed in yet is called, by how it signs in, and the fix that starts it: a machine's
 * permission is Not allowed (Allow), a browser Not paired (Pair), anything else Not signed in (Sign in). Never
 * "Connected": nothing has been checked.
 */
export function notYetWords(auth: string): { word: string; fix: string } {
  if (auth === "local_permission") return { word: t("settingsInline.catalog.notAllowed"), fix: t("settingsInline.places.allow3") };
  if (auth === "extension_pair") return { word: t("settingsInline.catalog.notPaired"), fix: t("settingsInline.catalog.pair") };
  return { word: t("settingsInline.harnesses.notSigned"), fix: t("settingsInline.harnesses.sign2") };
}

/**
 * Whether a connection's way signs in to anything (any flow but `none`): one with no profile then is not signed in yet,
 * never "Connected". With several ways, the connection's own (`way`); one that names none counts only where every way signs in.
 */
export function signsIn(e: Pick<Entry, "auth"> & { setup?: Pick<Entry["setup"], "providers"> }, k?: Pick<ConnectionRow, "way">): boolean {
  if (e.auth !== "providers") return e.auth !== "none";
  const ways = e.setup?.providers ?? [];
  const way = k?.way ? ways.find((w) => w.id === k.way) : undefined;
  if (way) return (way.flow ?? "none") !== "none";
  return ways.length > 0 && ways.every((w) => (w.flow ?? "none") !== "none");
}

/** Whether one profile signs in to anything, by its own way in; one that names none, by its connection's. */
export const profileSignsIn = (e: Parameters<typeof signsIn>[0], p: Pick<ProfileRow, "provider">, k?: Pick<ConnectionRow, "way">): boolean => signsIn(e, { way: p.provider || k?.way });

/** The flow a connection signs in with: its way's, where it has several. */
export const flowOf = (e: Pick<Entry, "auth"> & { setup?: Pick<Entry["setup"], "providers"> }, k?: Pick<ConnectionRow, "way">): string =>
  e.auth !== "providers" ? e.auth : String(e.setup?.providers?.find((w) => w.id === k?.way)?.flow ?? "none");

/** A profile's state as one word for how it signs in: `expired` in that kind's own word, every other its own. */
export const stateWordFor = (auth: string, s: ProfileAuthState): string => (s === "expired" ? goneWord(auth) : AUTH_STATE_WORD[s]);

/** `rule.add`'s arguments that turn it on: the member's own words, for the workspace, used and then said. */
export function autoReauthAdd(e: Pick<Entry, "id" | "name" | "en">): Record<string, unknown> {
  return {
    scope: { kind: "workspace" },
    text: `My assistant may sign ${inEnglishName(e)} in again.`,
    kind: { kind: "standing", standing: { gate: autoReauthGate(e.id), limits: {}, per_thing: false, never: [], notice_after_use: true } },
    private: false,
  };
}

/** What a page says under Status where the word alone leaves the member asking: why, in one short line. */
export const LOCKED_SAYS = () => t("settingsInline.catalog.lockedSays");
export const MUTE_SAYS = () => t("settingsInline.catalog.closedExtensionOff");

/** Whether a vault is shut: locked, or its time ran out. */
export const vaultShut = (k: Pick<ConnectionRow, "vault_state"> | undefined, now = Date.now()): boolean => {
  const v = k?.vault_state;
  return v?.state === "locked" || (v?.state === "unlocked" && !!v.until_ms && v.until_ms <= now);
};

/**
 * Whether a profile reads Locked, as Health reads its connection: locked itself, or its vault is shut, but for what
 * Health says first (signed out, a permission taken back, its tool gone).
 */
export function profileLocked(k: Pick<ConnectionRow, "vault_state"> | undefined, p: Pick<ProfileRow, "auth_state">, now = Date.now()): boolean {
  const st = authStateOf(p);
  return st === "locked" || (vaultShut(k, now) && st !== "expired" && st !== "permission_revoked" && st !== "missing_binary");
}

/**
 * A connection's state (section 4), the worst first: a machine that is away hides the rest; then a session that ended;
 * a browser that does not answer; a machine's own setting taken back; a tool gone from its machine (each Needs
 * attention); a vault whose time ran out, a service out of reach, a sign-in not checked or not done yet (each
 * Disconnected); else Connected, signed in or with nothing to sign in to. `status` says which of them it is.
 *
 * `perLease`: the hub offers a vault's unlock per lease (`vault_lease`). A vault at rest is then how one signed in
 * stands, so a profile that could not be reached or is not checked is said before it, never hidden behind it.
 *
 * `machinesLoaded`: the machines have come (`useMachines().loaded`). Until then one that is not listed is only on its
 * way: nothing is said of it, never that it is gone.
 */
export function health(e: Entry, k: ConnectionRow | undefined, profiles: readonly ProfileRow[], machines: readonly Machine[], now = Date.now(), online: (p: ProfileRow) => boolean | undefined = () => undefined, perLease = false, machinesLoaded = true): Health {
  if (!k) return { word: "", fault: false, why: "" };
  const pair = e.auth === "extension_pair";
  const hosts = eachMachine(e) && profiles.length ? [...new Set(profiles.map((p) => profileMachine(k, p)))] : k.default_node_id ? [k.default_node_id] : [];
  const lost = e.tier === "remote" ? undefined : hosts.find((id) => awayWhy(machines, id, now, machinesLoaded));
  if (lost) return { word: STATUS_WORD.attention, fault: true, why: awayWhy(machines, lost, now), status: t("settingsInline.catalog.notAnswering"), facts: awayFacts(machines, lost, now), hosts: [machineName(machines, lost)], ...((pair || isUnifiedChild(e.id)) && profiles.length ? { about: profiles.filter((p) => profileMachine(k, p) === lost).map((p) => p.name) } : {}) };
  // Browsers are named, up to four of them, however many are connected: the member has to know which to open or pair.
  const names = (ps: readonly ProfileRow[], many: string) => (pair ? nameAll : said)(ps.map((p) => p.name), many);
  const many = pair ? "browsers" : "profiles";
  // Which of several profiles a state is about; with one, the page is about it already.
  const affects = (ps: readonly ProfileRow[]): Pick<Health, "facts"> => (profiles.length > 1 ? { facts: [{ name: t("settingsInline.catalog.affects"), value: names(ps, many) }] } : {});
  const out = profiles.filter((p) => p.auth_state === "expired");
  if (out.length)
    return {
      word: STATUS_WORD.attention,
      fault: true,
      why: t(out.length === 1 ? (pair ? "settingsInline.catalog.noLongerPaired.oneYes" : "settingsInline.catalog.noLongerPaired.oneNo") : (pair ? "settingsInline.catalog.noLongerPaired.manyYes" : "settingsInline.catalog.noLongerPaired.manyNo"), { names: names(out, many) }),
      fix: pair ? t("settingsInline.catalog.pairAgain") : t("settingsInline.deviceConnections.signAgain"),
      status: pair ? t("settingsInline.catalog.notPaired") : t("settingsInline.deviceConnections.signedOut"),
      ...affects(out),
    };
  // A browser that did not answer, as the last poll or test here heard it: never a field of the row.
  const mute = pair ? profiles.filter((p) => online(p) === false) : [];
  if (mute.length) {
    const hosts = [...new Set(mute.map((p) => listedMachine(machines, profileMachine(k, p), machinesLoaded)).filter(Boolean))];
    const on = nameAll(hosts, "machines") || t("settingsInline.git.machine");
    return { word: STATUS_WORD.attention, fault: true, why: t(mute.length === 1 ? "settingsInline.catalog.didNotAnswerOpenThem.one" : "settingsInline.catalog.didNotAnswerOpenThem.many", { names: names(mute, "browsers"), on }), line: MUTE_SAYS(), facts: [...(affects(mute).facts ?? []), ...(hosts.length ? [machinesRow(hosts)] : [])], fix: t("settingsInline.auth.testConnection"), status: t("settingsInline.catalog.notAnswering"), about: mute.map((p) => p.name), hosts };
  }
  const revoked = profiles.filter((p) => p.auth_state === "permission_revoked");
  if (revoked.length) return { word: STATUS_WORD.attention, fault: true, why: t("settingsInline.catalog.lostPermissionMachine", { said: said(revoked.map((p) => p.name), "profiles") }), fix: t("settingsInline.setupSheet.allowAgain2"), status: t("settingsInline.catalog.notAllowed"), ...affects(revoked) };
  // Its tool is gone from its machine (IH-1): a fault, never "Connected". Install it again, then test.
  const missing = profiles.filter((p) => authStateOf(p) === "missing_binary");
  if (missing.length) return { word: STATUS_WORD.attention, fault: true, why: names(missing, many), status: AUTH_STATE_WORD.missing_binary, ...affects(missing) };
  const shut = profiles.some((p) => p.auth_state === "locked") || vaultShut(k, now);
  // Where the hub does not offer the unlock per lease, nothing here can unlock it: not usable, so never counted as ready.
  const rests = perLease && isLeaseVault(e);
  if (shut && !rests) return { word: STATUS_WORD.disconnected, fault: false, why: LOCKED_SAYS(), status: VAULT_LOCKED.word, notYet: true };
  // Two checks in a row did not reach it: still usable, so quiet, but never said to be connected and well.
  const away = profiles.filter((p) => authStateOf(p) === "unreachable");
  if (away.length) return { word: STATUS_WORD.disconnected, fault: false, why: names(away, many), status: AUTH_STATE_WORD.unreachable, ...affects(away) };
  // Not checked yet (a sign-in left before it was done, moved in from Git, or a state this client does not know): said
  // as that, never "Connected", with the sign-in that puts it right beside Test connection.
  const unchecked = profiles.filter((p) => authStateOf(p) === "unchecked");
  if (unchecked.length) return { word: STATUS_WORD.disconnected, fault: false, why: names(unchecked, many), status: AUTH_STATE_WORD.unchecked, fix: notYetWords(flowOf(e, k)).fix, notYet: true, ...affects(unchecked) };
  // A vault stands locked (NI-W4), every profile of it signed in: connected, and usable. It is unlocked for one lease at a
  // time in Inbox, with its credential typed there and never kept, and locks again once the item is fetched. Nothing here
  // offers an unlock. With no profile left it is not signed in, as below.
  if (shut && profiles.length) return { word: STATUS_WORD.connected, fault: false, why: VAULT_LOCKED.how, status: VAULT_LOCKED.word };
  // Nothing signed in yet where there is something to sign in to: never "Connected".
  if (!profiles.length && signsIn(e, k)) {
    const not = notYetWords(flowOf(e, k));
    return { word: STATUS_WORD.disconnected, fault: false, why: "", fix: not.fix, status: not.word, notYet: true };
  }
  return { word: STATUS_WORD.connected, fault: false, why: "" };
}

/**
 * A plugin's state: failing its checks or away (Needs attention), waiting for approval while in test (Disconnected), else
 * Connected. `machinesLoaded` as `health` reads it.
 */
export function pluginHealth(p: PluginRow, machines: readonly Machine[], machinesLoaded = true): Health {
  if (p.state === "error") return { word: STATUS_WORD.attention, fault: true, why: t("settingsInline.catalog.removeThenAddAgain"), fix: t("settingsInline.settings.remove3"), status: t("settingsInline.catalog.notWorking") };
  const n = machines.find((m) => m.id === p.node);
  if (p.node && (n ? n.heard !== false && !n.connected : machinesLoaded)) return { word: STATUS_WORD.attention, fault: true, why: n ? t("settingsInline.catalog.notConnected", { name: n.name }) : t("settingsInline.catalog.machineGone3"), status: t("settingsInline.catalog.notAnswering") };
  if (p.state === "test") return { word: STATUS_WORD.disconnected, fault: false, why: "", fix: t("settingsInline.devices.approve"), status: t("settingsInline.nodeSignIn.waitingApproval"), notYet: true };
  return { word: STATUS_WORD.connected, fault: false, why: "" };
}

/**
 * A line with its reason after it, as plain text: "Work, on Mac Studio, signed out" (a name or an acronym keeps its
 * case); either alone, as it is, where the other is empty.
 */
export const withReason = (line: string, reason: string | undefined): string => (line && reason ? `${line}${factComma()}${midSentence(reason)}` : line || reason || "");

/** Statuses whose `why` is whose it is, the profiles' names: never read as a sentence, however a name ends ("Acme Inc."). */
const whyNames = (status: string): boolean => status === AUTH_STATE_WORD.missing_binary || status === AUTH_STATE_WORD.unreachable || status === AUTH_STATE_WORD.unchecked;

/** A status and more of it: whose it is ("Unchecked: Work"), or a sentence after it ("Not working. Remove it, then add it again."). */
export const statusWith = (status: string, more: string): string => (!status || !more ? status || more : whyNames(status) ? `${status}${colon()}${more}` : sentences(status, more));

/**
 * Why a row is not connected, short enough for its second line: "Signed out", "Waiting for approval", a custom
 * connection's own reason ("In test"); "" when it is connected.
 */
export const statusShort = (h: Pick<Health, "word" | "status" | "why">): string => (h.word === STATUS_WORD.connected ? "" : h.status || h.why);

/** Statuses whose `why` is a sentence that already says them ("Work is signed out."): the sentence stands alone. */
const WHY_SAYS_IT = (): ReadonlySet<string> => new Set([t("settingsInline.deviceConnections.signedOut"), t("settingsInline.catalog.notPaired"), t("settingsInline.catalog.notAllowed"), t("settingsInline.catalog.notAnswering")]);

/**
 * Why it is not connected, in full (a table row's hover, a plugin's page): the reason, then whose it is or what to do
 * ("Not installed" and the profile's name), or a sentence that says both ("Work is signed out."); "" when connected.
 */
export function statusHint(h: Pick<Health, "word" | "status" | "why">): string {
  if (h.word === STATUS_WORD.connected) return "";
  if (!h.status || !h.why) return h.status || h.why;
  return WHY_SAYS_IT().has(h.status) ? h.why : statusWith(h.status, h.why);
}

/**
 * Whether a connection's or a plugin's state counts as connected: never one not usable yet (`Health.notYet`: Unchecked,
 * Not signed in, Not paired, Not allowed before a first Allow, In test). Read off the state's own flag, never its word
 * (a permission taken back is "Not allowed" too, a fault, and counts in the faults instead). The Settings sidebar's
 * "N connected" counts the ready ones alone; the Added tab's pill counts every row listed under it (Review 1 P2-3),
 * a row not ready yet listed with its honest word so its Sign in, Test connection or Approve stays a tap away.
 */
export const readyHealth = (h: Pick<Health, "notYet">): boolean => !h.notYet;

/**
 * What the Settings sidebar says of the area (2): "Needs attention" for one fault, "3 need attention"; else "10
 * connected" when every state is ready, "2 of 5 connected" when some are not ready yet ("0 of 1 connected" when none
 * is), or "Nothing connected" when there is none; and how many wait. One Unchecked, Not signed in, Not paired, Not
 * allowed or In test never counts as connected (`readyHealth`), as `integrationsWaiting` counts them.
 */
export function areaSays(states: readonly Health[]): { waits: number; says: string } {
  const faults = states.filter((s) => s.fault);
  if (faults.length === 1) return { waits: 1, says: STATUS_WORD.attention };
  if (faults.length > 1) return { waits: faults.length, says: t("settingsInline.catalog.needAttention", { n: String(faults.length) }) };
  const ready = states.filter(readyHealth).length;
  const all = states.length;
  return { waits: 0, says: !all ? t("settingsInline.catalog.nothingConnected") : ready === all ? t("settingsInline.catalog.connected", { all }) : t("settingsInline.catalog.connected2", { ready, all }) };
}

/** The profiles, as a table's cell says them: "Work and Personal", "3 profiles". */
export const profilesSay = (profiles: readonly ProfileRow[]): string => said(profiles.map((p) => p.name), "profiles");

/**
 * How a trigger is watched: "Live", or "Checked every 60 seconds". Never an inbound address. A longer wait is in minutes
 * or hours from two of them up, where it is a whole number of them ("Checked every 6 hours", never 21600 seconds).
 */
export const howSays = (one: Trigger): string => {
  if (one.how === "stream") return t("settingsInline.catalog.live");
  const every = one.every ?? 30;
  const whole = (unit: number) => every >= 2 * unit && every % unit === 0;
  if (whole(3600)) return t("settingsInline.catalog.checkedEveryHours", { every: String(every / 3600) });
  if (whole(60)) return t("settingsInline.catalog.checkedEveryMinutes", { every: String(every / 60) });
  return t("settingsInline.catalog.checkedEverySeconds", { every: String(every) });
};

/** Whether a routine names `e` by this id: its catalog id, or its manifest's. */
const namesIt = (integration: unknown, e: Pick<Entry, "id" | "manifestId">): boolean => {
  if (typeof integration !== "string" || !integration) return false;
  const id = catalogId({ id: integration });
  return id === e.id || id === catalogId({ id: e.manifestId });
};

/**
 * The trigger of `e` that sets a routine off, by its id: the routine's `when`, as the record keeps it (`{ kind:
 * "integration_trigger", integration_id, profile_id, trigger_id }`). Undefined for any other routine.
 */
export function triggerIn(routine: { when?: unknown }, e: Pick<Entry, "id" | "manifestId">): string | undefined {
  const w = (routine.when ?? {}) as { kind?: unknown; integration_id?: unknown; trigger_id?: unknown };
  return w.kind === "integration_trigger" && typeof w.trigger_id === "string" && namesIt(w.integration_id, e) ? w.trigger_id : undefined;
}

/**
 * The profiles of `e` a routine cannot run without, as it names each (an id or a slug): the one its trigger watches, and
 * the one its check calls first (`gate.integration_poll`). Empty for a routine that needs nothing of `e`.
 */
export function profilesNeeded(routine: { when?: unknown; gate?: unknown }, e: Pick<Entry, "id" | "manifestId">): string[] {
  const poll = ((routine.gate ?? {}) as { integration_poll?: unknown }).integration_poll as { integration_id?: unknown } | null | undefined;
  const by = [triggerIn(routine, e) === undefined ? undefined : routine.when, namesIt(poll?.integration_id, e) ? poll : undefined];
  return by.flatMap((x) => (x ? [String((x as { profile_id?: unknown }).profile_id ?? "")] : []));
}

/** Whether a routine cannot run without one profile of `e`: it names it by its id or its slug. */
export const needsProfile = (routine: { when?: unknown; gate?: unknown }, e: Pick<Entry, "id" | "manifestId">, p: Pick<ProfileRow, "id" | "slug">): boolean =>
  profilesNeeded(routine, e).some((named) => !!named && (named === p.id || named === p.slug));

/** A routine's place, by its key (`placeKey`): its project, or home. */
export function routinePlace(routine: { scope?: unknown }): string {
  const s = (routine.scope ?? {}) as { kind?: unknown; project?: unknown };
  return s.kind === "project" ? String(s.project ?? "") : "home";
}

/**
 * Whether a routine runs, so that a disconnect stops it: it is on (never Off, in test or only proposed), in one of the
 * member's `places` (`usePlaces`: no archived project, nor one that is gone). A paused or stopped project's still counts:
 * it goes on when the project does, and a pause may keep it running.
 */
export const liveRoutine = (routine: { state?: unknown; scope?: unknown }, places: ReadonlyArray<{ key: string }>): boolean => {
  const at = routinePlace(routine);
  return routine.state === "on" && places.some((pl) => pl.key === at);
};

/** The triggers in use, as a table's cell says them: the one's name, or how many. */
export function triggersSay(e: Entry, used: readonly string[]): string {
  const on = used.map((id) => e.triggers.find((t) => t.id === id)?.name).filter((n): n is string => !!n);
  return on.length > 1 ? t("settingsInline.catalog.triggers", { n: on.length }) : (on[0] ?? "");
}

// ------------------------------------------------------------------ levels (#11966)

/** The levels a profile may be given: the manifest's `runtime.tiers` alone, never one it does not offer. */
export function offeredLevels(e: Pick<Entry, "levels">): Level[] {
  return e.levels.length ? [...e.levels] : [];
}

/** A level held to what the entry offers: the nearest it offers at or under it, else its lowest. */
export function clampLevel(e: Pick<Entry, "levels">, l: Level | undefined): Level | undefined {
  const offered = offeredLevels(e);
  if (!offered.length) return undefined;
  const want = rankOf(l ?? "standard");
  const under = offered.filter((x) => rankOf(x) <= want);
  return under.length ? under[under.length - 1] : offered[0];
}

/** A profile's own level: one kept without any reads as the hub's serde default (`standard`), never the highest offered. */
export const profileLevel = (e: Pick<Entry, "levels">, p: Pick<ProfileRow, "capability_tier">): Level => p.capability_tier ?? clampLevel(e, "standard") ?? "standard";

/**
 * The level a profile works at: one kept above what is offered now (an old Admin) is held to the highest offered; one kept
 * under them all stays its own, and does nothing until it is raised (`raiseNeeded`).
 */
export function workingLevel(e: Pick<Entry, "levels">, p: Pick<ProfileRow, "capability_tier">): Level {
  const own = profileLevel(e, p);
  return raiseNeeded(e, own) ? own : (clampLevel(e, own) ?? own);
}

/** "Access level" in Health: each level its profiles work at, lowest first; "" where it offers none or has no profile. */
export function accessLevelSays(e: Pick<Entry, "levels">, profiles: readonly Pick<ProfileRow, "capability_tier">[]): string {
  if (!offeredLevels(e).length || !profiles.length) return "";
  const held = new Set(profiles.map((p) => workingLevel(e, p)));
  return [...held].sort((a, b) => rankOf(a) - rankOf(b)).map(levelWord).join(nameComma());
}

/** The level a new profile starts at: the highest the entry offers (Admin of three, Standard of two), none offered: undefined. */
export const defaultLevel = (e: Pick<Entry, "levels">): Level | undefined => clampLevel(e, "admin");

/**
 * The level a kept profile must be raised to before it can be used again: the lowest offered, where the one it is kept
 * at (`standard` when it names none, the hub's own default) is under every level offered now; else undefined. Clamping
 * it would raise it unasked (#64359): a sheet that signs it in again asks first.
 */
export function raiseNeeded(e: Pick<Entry, "levels">, kept: Level | undefined): Level | undefined {
  const lowest = offeredLevels(e)[0];
  return lowest && rankOf(kept ?? "standard") < rankOf(lowest) ? lowest : undefined;
}

/** The level a connect sheet starts at: one asked for (a raise, or a second sign-in's own) held to what is offered, else the default. */
export const startLevel = (e: Pick<Entry, "levels">, asked: Level | undefined): Level | undefined => (asked ? clampLevel(e, asked) : defaultLevel(e));

/**
 * A kept profile's values, as a sheet that signs it in again starts from them. A vendor's own server is given only what
 * its manifest still asks for: a profile from before its manifest moved on (Sentry's CLI kept an organization slug) never
 * sends back a value no field on the sheet shows, which the hub would refuse, nor a choice its select no longer offers (the
 * field starts at its default instead). A machine's program keeps all of them, what the profile is bound to among them.
 * `way`: what that one way in asks for alone, once one is chosen.
 */
export function keptValues(e: Pick<Entry, "tier" | "setup"> & Partial<Pick<Entry, "raw">>, fields: Readonly<Record<string, string>> | undefined, way?: RawWay): Record<string, string> {
  if (!hostedByHub(e)) return { ...(fields ?? {}) };
  const asked = (way ? [way] : [e.setup, ...(e.setup.providers ?? [])]).flatMap((w) => w.fields ?? []);
  const offered = (f: RawInput, value: string) => f.type !== "select" || !f.options?.length || value === "" || f.options.some((o) => o.value === value);
  return Object.fromEntries(Object.entries(fields ?? {}).filter(([name, value]) => asked.some((f) => f.port?.name === name || (f.name === name && offered(f, value)))));
}

/** Raising a level asks for a new sign-in; lowering it is at once (7.2). */
export const raisingNeedsSignIn = (from: Level | undefined, to: Level): boolean => rankOf(to) > rankOf(from ?? "read_only");

// ------------------------------------------------------------------ access (3, 7.4)

/** A place's key, as the record keys a policy (`home`, or the project's id). */
export const placeKey = (p: Place): string => (p.kind === "home" ? "home" : p.project);
export const placeOf = (key: string): Place => (key === "home" ? { kind: "home" } : { kind: "project", project: key });

export const policyFor = (policies: readonly AccessPolicyRow[], place: Place, integration: string): AccessPolicyRow | undefined =>
  policies.find((p) => p.integration_id === integration && placeKey(p.place) === placeKey(place));

/** The profiles a place may use and the most each may do there. */
export function accessOf(policy: AccessPolicyRow | undefined, profiles: readonly ProfileRow[]): Array<{ p: ProfileRow; level: Level }> {
  if (!policy) return [];
  const top = (policy.max_capability_tier ?? "standard") as Level;
  if (policy.all_profiles) return profiles.map((p) => ({ p, level: least((p.capability_tier ?? "standard") as Level, top) }));
  return (policy.profiles ?? [])
    .map((g) => {
      const p = profiles.find((x) => x.id === g.profile);
      return p ? { p, level: least((p.capability_tier ?? "standard") as Level, (g.max_capability_tier ?? "standard") as Level) } : null;
    })
    .filter((x): x is { p: ProfileRow; level: Level } => !!x);
}

/**
 * Whether a place's access cannot be said yet: it was given something, and the profiles that say what have not come
 * (`loaded`). Nothing is said then, never "No access".
 */
export const accessWaits = (policy: AccessPolicyRow | undefined, loaded: boolean): boolean => !loaded && !!policy && (!!policy.all_profiles || (policy.profiles?.length ?? 0) > 0);

/**
 * How a place may use it, in words: "Every profile, read-only", "Work and Personal, standard", "No access". `on`: a
 * profile's machine, by name, where two may share a name (`accessNames`); profiles at different levels then each say
 * their own (`byLevel`), as Your Browser's page does, where any other integration's are counted.
 */
export function accessSays(policy: AccessPolicyRow | undefined, profiles: readonly ProfileRow[], on?: (p: ProfileRow) => string): string {
  if (!policy || (!policy.all_profiles && !(policy.profiles ?? []).length)) return t("settingsInline.catalog.noAccess");
  if (!profiles.length) return policy.all_profiles ? t("settingsInline.catalog.allowed", { lowLevel: lowLevel(policy.max_capability_tier ?? "standard") }) : t("settingsInline.catalog.noAccess");
  if (policy.all_profiles) return t("settingsInline.catalog.everyProfile", { lowLevel: lowLevel(policy.max_capability_tier ?? "standard") });
  const a = accessOf(policy, profiles);
  if (!a.length) return t("settingsInline.catalog.noAccess");
  if (!on) return a.every((x) => x.level === a[0]!.level) ? `${said(a.map((x) => x.p.name), "profiles")}${factComma()}${lowLevel(a[0]!.level)}` : t(a.length === 1 ? "settingsInline.catalog.profiles.one" : "settingsInline.catalog.profiles.many", { n: a.length });
  const names = accessNames(a, profiles, on);
  return byLevel(a.map((x, i) => ({ name: names[i]!, level: x.level })));
}

/**
 * What a place may do with it, as one value: two places have the same only where every profile's level is the same and
 * it was given the same way (the whole of it takes in profiles added later; by name does not). Never its words, which
 * say "2 profiles" of any two. `leveled`: it offers levels, or has profiles that do. `loaded`: the profiles have come;
 * until then places are alike by what they were given, so one given a profile never folds with those given nothing.
 */
export function accessKey(policy: AccessPolicyRow | undefined, profiles: readonly ProfileRow[], leveled = true, loaded = true): string {
  if (policy?.all_profiles) return leveled ? `every:${policy.max_capability_tier ?? "standard"}` : "every";
  const named = accessWaits(policy, loaded) ? (policy?.profiles ?? []).map((g) => `${g.profile}:${g.max_capability_tier ?? "standard"}`) : accessOf(policy, profiles).map((x) => `${x.p.id}:${x.level}`);
  return named.length ? `named:${named.sort().join(",")}` : "none";
}

// ------------------------------------------------------------------ a sign-in's links (6.5, 6.6 rule 4)

/**
 * A setup page's address as a manifest gives it (a plugin's own too), or "" where it is not one to send a member to:
 * `https` with a named host (never an IP address, however it is written), no user or password in it
 * (`https://google.com@evil.example`), no spaces.
 */
export function setupHref(url: unknown): string {
  const t = typeof url === "string" ? url.trim() : "";
  if (!t || /\s/.test(t)) return "";
  try {
    const u = new URL(t);
    return u.protocol === "https:" && !u.username && !u.password && /^(?:[a-z0-9-]+\.)+[a-z][a-z0-9-]*$/i.test(u.hostname) ? u.href : "";
  } catch {
    return "";
  }
}

/**
 * A vendor's hosted server as the way's choices fill it in (`{environment.host}`: `mcp.paypal.com`, or the sandbox's
 * `mcp.sandbox.paypal.com`), each select at its default where nothing is chosen yet; "" where it cannot be filled,
 * and for a company's own subdomain (`{subdomain}.bamboohr.com`) until what is typed is one the hub would take.
 */
export function serverHost(template: string | undefined, way: Parameters<typeof selectVars>[0], values: Readonly<Record<string, string>> = {}): string {
  const h = template ?? "";
  if (!h.includes("{")) return h;
  const pinned = pinnedSubdomain(h, way);
  if (pinned) {
    const label = tidySubdomain(values[pinned.input] ?? "", pinned.domain);
    return /^(?!..--)[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label) ? `${label}${pinned.domain}` : "";
  }
  const url = fillUrl(`https://${h}/`, values, selectVars(way, values));
  return url ? new URL(url).host : "";
}

/** The `vars` of each select's chosen option of a way (`{environment.host}`), by the select's name. */
export function selectVars(way: { fields?: ReadonlyArray<{ name: string; type?: string; default?: string; options?: ReadonlyArray<{ value: string; vars?: Record<string, string> }> }> }, values: Readonly<Record<string, string>>): Record<string, Record<string, string>> {
  const out: Record<string, Record<string, string>> = {};
  for (const d of way.fields ?? []) {
    if (d.type !== "select") continue;
    const chosen = values[d.name] ?? d.default ?? d.options?.[0]?.value;
    out[d.name] = d.options?.find((o) => o.value === chosen)?.vars ?? {};
  }
  return out;
}

/**
 * A page's address with its inputs put in (`https://{site.app}/…`, `https://{host}/-/…`): offered only when it is
 * `https` and every named part is there. Nothing but the named input's own value goes into it: a `url` or `host`
 * gives its host and path, never a scheme, a user or a query.
 */
export function fillUrl(template: string | undefined, values: Readonly<Record<string, string>>, vars: Readonly<Record<string, Readonly<Record<string, string>>>> = {}): string {
  if (!template || !/^https:\/\//i.test(template)) return "";
  let missing = false;
  const filled = template.replace(/\{([a-z][a-z0-9_]*)(?:\.([a-z][a-z0-9_]*))?\}/g, (_, name: string, part?: string) => {
    const raw = part ? (vars[name]?.[part] ?? "") : (values[name] ?? "");
    const clean = String(raw)
      .trim()
      .replace(/^[a-z]+:\/\//i, "")
      .replace(/[?#].*$/, "")
      .replace(/\/+$/, "");
    if (!clean || /[@\s\\"<>`{}]/.test(clean)) missing = true;
    return clean;
  });
  if (missing) return "";
  try {
    const u = new URL(filled);
    return u.protocol === "https:" && !u.username && !u.password ? u.href : "";
  } catch {
    return "";
  }
}

/**
 * A page's address as its link says it: the host, then the path. The scheme, the query and the fragment are left out
 * (a console's `#view/…`, an app manifest in `?…`): they are for the page, not for whoever reads it, and can run to a
 * thousand characters. The link itself still goes to the whole address. In two parts, as only the path may be cut short.
 */
export function linkLabel(href: string): { host: string; path: string } {
  try {
    const u = new URL(href);
    return { host: u.host, path: u.pathname.replace(/\/+$/, "") };
  } catch {
    return { host: href, path: "" };
  }
}

/**
 * Whether the hub signs a way in itself (`AuthWay::hub_pkce`): `oauth_pkce` with an authorization address and a
 * `token_env`, and no login of the program's own. Its sheet runs the hub's own sign-in (as a hosted server's), then
 * tests the program on its machine.
 */
export const hubSignIn = (w: RawWay | undefined): boolean =>
  !!w && w.flow === "oauth_pkce" && (w.hub_signin === true || ((!!w.oauth?.authorize_url || !!w.oauth?.discovery_url) && !!w.oauth?.token_env && !w.login_args?.length));

/** Whether a way signs in with Pill's own client, kept by its broker (`auth.oauth.broker_url`): there is no address for the member to allow. */
export const brokered = (w: RawWay | undefined): boolean => w?.oauth_redirect === "broker" || !!w?.oauth?.broker_url;

/**
 * Whether a program signs itself in with a code its page shows, pasted back (`AuthWay::pastes_code`): into the program
 * waiting for it (`login_stdin_code`, gcloud), or as its second step (`login_complete_args`, Firebase).
 */
export const pastesCode = (w: RawWay | undefined): boolean => !!w && w.flow === "oauth_pkce" && (w.login_stdin_code === true || !!w.login_complete_args?.length);
/**
 * Whether a sign-in that finishes by itself once approved on its machine may be finished with a code its page shows
 * anywhere else (`AuthWay::may_paste_code`, Fly.io).
 */
export const mayPasteCode = (w: RawWay | undefined): boolean => !!w && w.flow === "device_code" && !!w.login_complete_args?.length;
/** Whether a way signs in with a sign-in of its own and keeps no secret the member gave. */
const signsInItself = (w: RawWay | undefined): boolean => !!w && !w.secrets?.length && (w.flow === "device_code" || pastesCode(w));
/**
 * Whether the hub refuses to move a profile from one way to the other (`provider_switch_ok`): one signs in by itself,
 * the other with a secret the profile keeps, which its program would go on using. A new profile is made instead.
 */
export const keptApart = (a: RawWay | undefined, b: RawWay | undefined): boolean => (signsInItself(a) && !!b?.secrets?.length) || (!!a?.secrets?.length && signsInItself(b));

/**
 * A manifest as a hub that takes no pasted codes has it (one from before them, or that does not offer them:
 * `hubTakesSignInCodes`): the ways in that need one left out, whether they came from the bundled roster or were laid
 * over the hub's own. With one way left it is the only one, named by no `provider`, as that hub's manifest says it. With
 * none left there is no way in, so `null`: it is not listed. Any other manifest is given back as it is.
 */
export function withoutCodeWays(m: RawManifest): RawManifest | null {
  const ways = m.auth?.providers;
  if (!ways) return pastesCode(m.auth) ? null : m;
  if (!ways.some(pastesCode)) return m;
  const rest = ways.filter((w) => !pastesCode(w));
  if (!rest.length) return null;
  const { providers: _p, providers_label: label, legacy_provider: legacy, ...top } = m.auth!;
  if (rest.length !== 1) return { ...m, auth: { ...top, providers_label: label, providers: rest, ...(legacy ? { legacy_provider: legacy } : {}) } };
  const { id: _i, name: _n, note: _o, ...only } = rest[0]!;
  return { ...m, auth: { ...top, ...only } };
}

/** The loopback address a program's own sign-in is pasted back from (`oauth_pkce::paste_redirect`). */
export const CLI_PASTE_REDIRECT = "http://127.0.0.1:51180/";
/** Top-level names no vendor takes a web redirect to (`oauth_pkce::PRIVATE_TLDS`). */
const PRIVATE_TLDS = ["tail", "local", "internal", "lan", "home", "corp", "intranet", "private", "localdomain", "localhost", "test", "invalid", "example", "arpa"];

/** The address a program's own sign-in, or a client the member made, comes back to, and how (`connected_redirect`). */
export interface ConnectedRoute {
  mode: "hub" | "bounce" | "paste";
  uri: string;
}

/** Where this screen is connected: `hub`, the hub's own address on a line straight to it; `bounce`, the origin of the app's own page where this screen can have its return. */
export interface ConnectedBy {
  hub?: string;
  bounce?: string;
  /** The hub is from before it went by any of this (`hubConnectsRedirects`): it sends a way's `fallback` alone, pinned. */
  older?: boolean;
}

/**
 * The one address a client the member made is to allow, as the hub works it out (`remote_mcp_oauth::connected_redirect`):
 * the hub's own callback where a vendor takes its name, else the app's own page, else the loopback address pasted back
 * (`fallback`, where the manifest names one). `fallback`'s host is what the vendor calls this machine, so the hub's
 * callback on this machine is written with it too.
 */
export function connectedRoute(by: ConnectedBy, fallback: string | undefined, callbackPath: string): ConnectedRoute {
  if (by.older && fallback) return { mode: "paste", uri: fallback };
  const hub = hubCallback(by.hub, fallback, callbackPath);
  if (hub) return { mode: "hub", uri: hub };
  if (by.bounce) return { mode: "bounce", uri: `${by.bounce}/oauth/callback` };
  return { mode: "paste", uri: fallback ?? CLI_PASTE_REDIRECT };
}

/** A program's own sign-in's (`oauth_pkce::redirect_for`): as above, but for a way that pins the loopback address (Google's Desktop clients). */
export function cliRoute(w: RawWay | undefined, by: ConnectedBy, callbackPath: string): ConnectedRoute {
  if ((w?.oauth_redirect ?? w?.oauth?.redirect) === "loopback") return { mode: "paste", uri: CLI_PASTE_REDIRECT };
  return connectedRoute(by, w?.oauth_fallback ?? w?.oauth?.fallback_redirect_uri, callbackPath);
}

/** Whether `:port` is one an address may have (1 to 65535), as the hub takes it; so is none. */
const isPort = (port: string | undefined): boolean => !port || (Number(port.slice(1)) >= 1 && Number(port.slice(1)) <= 65_535);

/** The hub's own callback on `hubOrigin`, where a vendor takes it. */
function hubCallback(hubOrigin: string | undefined, fallback: string | undefined, callbackPath: string): string | undefined {
  if (!hubOrigin) return undefined;
  if (hubOrigin.startsWith("http://")) {
    const m = /^http:\/\/(127\.0\.0\.1|localhost|\[::1\])(:\d{1,5})?$/.exec(hubOrigin);
    const named = fallback && /^http:\/\/([^:/]+)/.exec(fallback)?.[1];
    if (!m || !isPort(m[2]) || (named && m[1] === "[::1]")) return undefined;
    return `http://${named || m[1]}${m[2] ?? ""}${callbackPath}`;
  }
  // As the hub's `callback_redirect` takes an https origin: a DNS name alone (no user, path or trailing dot), each label
  // letters, digits and inner hyphens, its top-level label not all digits (never an IPv4 address).
  const m = /^https:\/\/([^/?#@:\s]+)(:\d{1,5})?$/.exec(hubOrigin);
  if (!m || !isPort(m[2])) return undefined;
  const labels = (m[1] ?? "").toLowerCase().split(".");
  const dns = labels.length >= 2 && labels.every((l) => l.length > 0 && l.length <= 63 && /^[a-z0-9-]+$/.test(l) && !l.startsWith("-") && !l.endsWith("-"));
  const tld = labels.at(-1) ?? "";
  return !dns || /^\d+$/.test(tld) || PRIVATE_TLDS.includes(tld) ? undefined : `${hubOrigin}${callbackPath}`;
}

// ------------------------------------------------------------------ one entry, two backends (Your Browser and Dia)

/**
 * Integrations the member reaches through another's entry, by child id: Dia is a browser chosen from Your Browser.
 * Each keeps its own manifest, connection, profiles, access and tools underneath (`dev.pill.dia`, `pill-dia-mcp`); only
 * the browse shelves, search, the Added list and the parent's page fold them into one. Never in
 * `HIDDEN_CATALOG_IDS`: `entryOf(catalog, "dia")` keeps resolving for its profile pages, asks and setup.
 */
export const UNIFIED_UNDER: Readonly<Record<string, string>> = { dia: "your-browser" };
/** The entry `id` is shown under, where it is one's child. */
export const unifiedParentOf = (id: string | undefined): string | undefined => (id && Object.hasOwn(UNIFIED_UNDER, id) ? UNIFIED_UNDER[id] : undefined);
/** The children shown under `id`: `["dia"]` for Your Browser. */
export const unifiedChildrenOf = (id: string | undefined): string[] => (id ? Object.keys(UNIFIED_UNDER).filter((c) => UNIFIED_UNDER[c] === id) : []);
/** Whether `id` is shown under another entry, and so never on a shelf or in search on its own. */
export const isUnifiedChild = (id: string | undefined): boolean => !!unifiedParentOf(id);
/** The entry `id` is shown as: its parent's, else its own. */
export const shownAs = (id: string): string => unifiedParentOf(id) ?? id;
/** The integrations one entry's page reads: its own and its children's. */
export const unifiedIds = (id: string): string[] => [id, ...unifiedChildrenOf(id)];

/**
 * Dia's profile named after its machine, as Dia's own sheet named it before Dia was a browser of Your Browser ("Studio
 * server", its account "Dia Browser on Studio server"): told by its own account label, so a name the member gave stays.
 */
const namedByMachine = (p: Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label">>): boolean => /^Dia(?: Browser)? on (.+)$/.exec(p.account_label ?? "")?.[1] === p.name;

/**
 * A profile's name as the unified page says it: a Dia profile made as "Default", or named after its machine, before Dia
 * was a browser of Your Browser reads "Dia" (its browser), every other its own name.
 */
export const shownProfileName = (integration: string, p: Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label">>): string =>
  integration === "dia" && (!p.name || /^default$/i.test(p.name) || namedByMachine(p)) ? "Dia" : p.name;

/** A backend's profiles, each by the name the unified page says it by: read once, so no sentence says "Default". */
export const shownProfiles = <P extends Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label">>>(integration: string, ps: readonly P[]): P[] => ps.map((p) => ({ ...p, name: shownProfileName(integration, p) }));

/**
 * The label Pill saves on a profile that has no account: what it is, and its machine. English in every language: it is
 * kept on the hub, and read back by its words (`machineWritten`, and Profile.tsx's `accountSays`) in whichever is chosen.
 */
export const savedLabel = (title: string, machine: string): string => [title, machine].join(" on ");

/**
 * The machine's name Pill wrote into a profile's account label as it was made, or "": "iMessage on Mac Studio" for what
 * is a machine's own (it has no account), "Chrome on Mac Studio" for a paired browser; "Dia Browser on …" too, as Dia's
 * older sheet wrote it, whichever name Dia goes by here. Any other label is an account, or the member's own words
 * ("GitHub on Northfield", "Client work"), and names no machine.
 */
const machineWritten = (e: Pick<Entry, "id" | "name" | "en" | "local" | "auth">, p: Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label" | "fields">>): string => ownLabel(e, p)?.machine ?? "";

/**
 * The label Pill wrote itself, read: what is on the machine as it is called here (`title`: "iMessage", "Chrome", and "Dia"
 * whichever name its sheet gave it), the machine, and both, in the app's language ("Chrome on Mac Studio"). None for an
 * account's or the member's own words. `says` is to be shown, never saved: what is kept is `savedLabel`'s.
 */
export function ownLabel(e: Pick<Entry, "id" | "name" | "en" | "local" | "auth">, p: Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label" | "fields">>): { title: string; machine: string; says: string } | undefined {
  const label = p.account_label ?? "";
  // Your Browser runs on the member's machine too, but its labels are each browser's.
  const titles = e.auth === "extension_pair" ? [p.fields?.browser_name, p.name] : e.local ? [inEnglishName(e), e.name, backendName(e), ...(isUnifiedChild(e.id) ? [`${backendName(e)} Browser`] : [])] : [];
  const written = titles.find((t) => t && label.startsWith(`${t} on `));
  const machine = written ? label.slice(written.length + 4) : "";
  if (!written || !machine) return undefined;
  const title = e.auth === "extension_pair" ? written : backendName(e);
  return { title, machine, says: t("settingsInline.catalog.on", { name: title, on: machine }) };
}

/**
 * A connection in one line that names its integration (`name`) too: whose account it is, "GitHub as okafor", or, where
 * Pill wrote the label by the machine's name, that alone: "iMessage on Editing Mac", never "iMessage as iMessage on …".
 * "" for a profile with no label.
 */
export const connectedAs = (name: string, e: Pick<Entry, "id" | "name" | "en" | "local" | "auth">, p: (Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label" | "fields">>) | undefined): string =>
  p?.account_label ? (ownLabel(e, p)?.says ?? t("settingsInline.accessRequestCard.as", { name, accountLabel: p.account_label })) : "";

/**
 * Profiles as their machines are called now. A rename (`node.rename`) changes the machine's row alone, so the label Pill
 * wrote, and the name of a profile made under its machine's (iMessage's), keep the old one: each says the new one here.
 * A name or a label the member gave stays, as does one whose machine is not listed. The same list where none changes.
 */
export function profilesNow<P extends Pick<ProfileRow, "name" | "node_id"> & Partial<Pick<ProfileRow, "account_label" | "fields">>>(
  e: Pick<Entry, "id" | "name" | "en" | "local" | "auth">,
  k: Pick<ConnectionRow, "default_node_id"> | undefined,
  ps: readonly P[],
  machines: readonly Pick<Machine, "id" | "name">[],
): readonly P[] {
  let changed = false;
  const now = ps.map((p) => {
    const was = machineWritten(e, p);
    const name = was && machines.find((m) => m.id === (p.node_id || k?.default_node_id))?.name;
    if (!name || name === was) return p;
    changed = true;
    return { ...p, account_label: `${p.account_label!.slice(0, -was.length)}${name}`, ...(p.name === was ? { name } : {}) };
  });
  return changed ? now : ps;
}

/**
 * One profile as Settings names it now, for a card or a row that names it elsewhere (an ask, an Inbox row): its machine
 * by the name it has now (`profilesNow`), and a Dia made as "Default" as "Dia" (`shownProfileName`). As it is kept
 * until the catalog has its integration.
 */
export function profileShown(e: Entry | undefined, k: Pick<ConnectionRow, "default_node_id"> | undefined, p: ProfileRow | undefined, machines: readonly Pick<Machine, "id" | "name">[]): ProfileRow | undefined {
  const now = e && p ? profilesNow(e, k, [p], machines)[0]! : p;
  const name = e && now ? shownProfileName(e.id, now) : "";
  return now && name && name !== now.name ? { ...now, name } : now;
}

/**
 * Whether a profile's label already says what `label` would: the same words, or the same machine in Pill's own ("Dia
 * Browser on Mac Studio", from Dia's older sheet, for "Dia on Mac Studio"). Left as it is then: a profile named after that
 * machine is known by its label, and one written without the other would be titled by the machine's old name.
 */
export function labelStands(e: Pick<Entry, "id" | "name" | "en" | "local" | "auth">, p: Pick<ProfileRow, "name"> & Partial<Pick<ProfileRow, "account_label" | "fields">>, label: string): boolean {
  const at = machineWritten(e, p);
  return label === p.account_label || (!!at && at === machineWritten(e, { ...p, account_label: label }));
}

/** A backend's name as one browser among Your Browser's: "Dia", never "Dia Browser"; Your Browser is itself, never "Your". */
export const backendName = (e: Pick<Entry, "id" | "name">): string => (isUnifiedChild(e.id) ? e.name.replace(/ Browser$/, "") : e.name);

/**
 * Profiles as a sentence names them: two of one name (Dia on two Macs) by their machines too, "Dia on Mac Studio", so
 * none reads "Dia and Dia"; any other by its own name. `on`: a profile's machine, by name.
 */
export function namedApart<P extends Pick<ProfileRow, "name">>(ps: readonly P[], on: (p: P) => string): P[] {
  const alike = (p: P) => ps.filter((x) => x.name === p.name).length > 1;
  return ps.map((p) => (alike(p) && on(p) ? { ...p, name: t("settingsInline.catalog.on", { name: p.name, on: on(p) }) } : p));
}

/** Your Browser with no browser paired yet, beside Dia: the browsers paired later, as its setup sheet calls them. */
export const OTHER_BROWSERS = () => t("settingsInline.catalog.otherBrowsers");
/** A row's browsers inside a sentence: "other browsers"; any browser keeps its name. */
export const browsersIn = (name: string): string => (name === OTHER_BROWSERS() ? t("settingsInline.catalog.otherBrowsers2") : name);

/**
 * The profiles a place may use, as a sentence names them: two of one name (Dia on two Macs) are that name where the
 * place has both at one level, else the one it has by its machine ("Dia on MacBook").
 */
function accessNames(may: ReadonlyArray<{ p: ProfileRow; level: Level }>, profiles: readonly ProfileRow[], on: (p: ProfileRow) => string): string[] {
  const apart = new Map(namedApart(profiles, on).map((p) => [p.id, p.name]));
  const both = (a: { p: ProfileRow; level: Level }) => profiles.every((q) => q.name !== a.p.name || may.some((b) => b.p.id === q.id && b.level === a.level));
  return may.map((a) => (both(a) ? a.p.name : (apart.get(a.p.id) ?? a.p.name)));
}

/**
 * Profiles by name, each level once: "Dia, standard"; at two levels which has which ("Brave and Chrome, standard; Dia,
 * read-only"). More than two levels, or one name at two of them, would not say which is which: how many (Review 1 M3).
 */
function byLevel(may: ReadonlyArray<{ name: string; level: Level }>): string {
  const levels = [...new Set(may.map((a) => a.level))];
  const at = levels.map((lv) => [...new Set(may.filter((a) => a.level === lv).map((a) => a.name))]);
  if (levels.length > 2 || new Set(at.flat()).size < at.flat().length) return t(may.length === 1 ? "settingsInline.catalog.profiles.one" : "settingsInline.catalog.profiles.many", { n: may.length });
  return levels.map((lv, i) => `${said(at[i]!, "profiles")}${factComma()}${lowLevel(lv)}`).join(semicolon());
}

/**
 * A place's access across several backends, in `accessSays`'s own words: "Every profile, standard" only where every one
 * of them gives the whole of itself at that level; else the profiles it may use ("Chrome and Brave, standard"), or how
 * many where they differ. One with no profile row counts by its own name (a Dia from before profiles: "Dia"; Your
 * Browser with none paired yet: "Other browsers"), and one name at one level is said once (Dia on two Macs). `on`: a
 * profile's machine, by name, which tells a Dia on one of two Macs apart (`accessNames`). `loaded`: the profiles have
 * come; before then "" for a place given anything that is not the whole of it (`accessWaits`).
 */
export function accessAcross(parts: ReadonlyArray<{ e: Pick<Entry, "id" | "name">; policy: AccessPolicyRow | undefined; profiles: readonly ProfileRow[]; on?: (p: ProfileRow) => string }>, loaded = true): string {
  const tier = (q: AccessPolicyRow | undefined) => (q?.max_capability_tier ?? "standard") as Level;
  if (parts.length && parts.every((x) => x.policy?.all_profiles && tier(x.policy) === tier(parts[0]!.policy))) return t("settingsInline.catalog.everyProfile", { lowLevel: lowLevel(tier(parts[0]!.policy)) });
  if (parts.some((x) => accessWaits(x.policy, loaded))) return "";
  const may = parts.flatMap((x) => {
    if (!x.profiles.length) return x.policy?.all_profiles ? [{ name: isUnifiedChild(x.e.id) ? backendName(x.e) : browsersIn(OTHER_BROWSERS()), level: tier(x.policy) }] : [];
    const has = accessOf(x.policy, x.profiles);
    const names = accessNames(has, x.profiles, x.on ?? (() => ""));
    return has.map((a, i) => ({ name: names[i]!, level: a.level }));
  });
  if (!may.length) return t("settingsInline.catalog.noAccess");
  const says = byLevel(may);
  // "other browsers" keeps its small letter but where it starts the words.
  return says.startsWith(browsersIn(OTHER_BROWSERS())) ? cap(says) : says;
}

/**
 * Access as a row says it: at the row's end, or under its name where it says two levels ("Dia on Mac Studio, standard;
 * Dia on MacBook, read-only"). A row's end is one line, cut short on a phone and a tablet, which would hide the second.
 */
export const accessInRow = (says: string): { line?: string; value?: string } => (says.includes(semicolon()) ? { line: says } : { value: says });

/**
 * What a place may do across several backends, as one value (`accessKey`): two places are alike only where they are on
 * every one of them, so a place that has Chrome alone never folds with one that has Dia too.
 */
export const accessKeyAcross = (parts: ReadonlyArray<{ policy: AccessPolicyRow | undefined; profiles: readonly ProfileRow[] }>, loaded = true): string => parts.map((x) => accessKey(x.policy, x.profiles, true, loaded)).join("|");

/** Every name, as a sentence lists them: "Dia", "Chrome and Dia", "Brave, Chrome and Dia"; past four, how many. */
export function nameAll(names: readonly string[], many: string): string {
  if (names.length > 4) return manyOf(names.length, many);
  return andNames(names);
}

/**
 * One state for several backends' (Your Browser's and Dia's), the worst first: a fault, then one not usable yet, then one
 * Disconnected otherwise (Unreachable), then Connected. A backend not connected (no word) is left out; none connected,
 * none said.
 */
export function combinedHealth(states: readonly Health[]): Health {
  const said = states.filter((s) => s.word);
  return said.find((s) => s.fault) ?? said.find((s) => s.notYet) ?? said.find((s) => s.word === STATUS_WORD.disconnected) ?? said[0] ?? { word: "", fault: false, why: "" };
}

/** The states whose words are the names of the profiles in them: each backend's names are said together. */
const NAMED_STATES: ReadonlyArray<[() => string, (p: ProfileRow) => boolean]> = [
  [() => AUTH_STATE_WORD.unchecked, (p) => authStateOf(p) === "unchecked"],
  [() => AUTH_STATE_WORD.unreachable, (p) => authStateOf(p) === "unreachable"],
  [() => AUTH_STATE_WORD.missing_binary, (p) => authStateOf(p) === "missing_binary"],
];

/** The row that says which browsers a state is about; none where it is about no browser yet. */
const affects = (names: string): Fact[] => (names ? [{ name: t("settingsInline.catalog.affects"), value: names }] : []);

/** One backend as `healthAcross` reads it: its state, and its profiles as a sentence names them (`namedApart`). */
export interface HealthSide {
  e: Entry;
  ps: readonly ProfileRow[];
  named?: readonly ProfileRow[];
  h: Health;
}

/**
 * A backend's browsers among `ps`, by name. With no profile of its own, a Dia from before profiles is still "Dia"; a
 * paired browser is its profile, so there is none to name yet (as `sideRows` lists them).
 */
const browsersOf = (s: Pick<HealthSide, "e">, ps: readonly ProfileRow[]): string[] =>
  ps.length ? ps.map((p) => shownProfileName(s.e.id, p)) : s.e.auth === "extension_pair" ? [] : [backendName(s.e)];

/** Whether a state is its machine's, which is away: it names that machine, and nothing of a browser. */
const machineAway = (h: Health): boolean => !h.line && !!h.facts?.some((f) => f.name === t("settingsInline.projectPage.machine"));

/**
 * A backend's rows (`Health.facts`) as the page says them. Its one browser is named where the page lists others: the
 * backend alone leaves that out, its own page being about it already. With no browser paired yet beside a Dia, it is
 * the "Other browsers" that Runs on and Access call it. A machine that is away names itself instead.
 */
function factsOf(s: HealthSide, many: boolean): readonly Fact[] {
  const facts = s.h.facts ?? [];
  if (!many || machineAway(s.h) || !s.h.word || s.h.word === STATUS_WORD.connected || facts.some((f) => f.name === t("settingsInline.catalog.affects"))) return facts;
  return [...affects(nameAll(browsersOf(s, s.named ?? s.ps), "browsers") || OTHER_BROWSERS()), ...facts];
}

/** A state with its rows, or as it was with none. */
const withFacts = (h: Health, facts: readonly Fact[]): Health => (facts.length ? { ...h, facts } : h);

/**
 * Several backends' one state, its line and its rows: the worst (`combinedHealth`), "Affects" naming every browser in
 * that state across them ("Brave, Chrome and Dia", never Your Browser's alone while Dia is Unchecked too); a state each
 * backend says its own way keeps each one's rows, said once where they are the same.
 */
export function healthAcross(sides: readonly HealthSide[]): Health {
  const worst = combinedHealth(sides.map((s) => s.h));
  const same = sides.filter((s) => s.h.word && s.h.word === worst.word && s.h.fault === worst.fault && s.h.status === worst.status);
  const many = sides.reduce((n, s) => n + Math.max(1, s.ps.length), 0) > 1;
  if (!same.length) return worst;
  if (same.length < 2) return withFacts(worst, factsOf(same[0]!, many));
  const named = NAMED_STATES.find(([w]) => w() === worst.status)?.[1];
  if (named) {
    const names = same.flatMap((s) => browsersOf(s, (s.named ?? s.ps).filter(named)));
    const why = nameAll([...new Set(names)], "browsers");
    return withFacts({ ...worst, why }, affects(why));
  }
  const whys = [...new Set(same.map((s) => s.h.why).filter(Boolean))];
  const each = same.map((s) => factsOf(s, many));
  let facts = each.filter((f, i) => each.findIndex((g) => JSON.stringify(g) === JSON.stringify(f)) === i).flat();
  // One browser closed, another on a machine that is away: that machine's rows name no browser, so beside the closed
  // one's the state would read as its alone. Every browser is named once, then every machine.
  const away = same.map((s) => machineAway(s.h));
  if (away.includes(true) && away.includes(false)) {
    const names = same.flatMap((s) => s.h.about ?? browsersOf(s, s.named ?? s.ps));
    const hosts = [...new Set(same.flatMap((s) => s.h.hosts ?? []))];
    // When the one away was last seen says which it is: the other is there.
    const seen = same.flatMap((s) => (machineAway(s.h) ? (s.h.facts ?? []).filter((f) => f.name === t("settingsInline.devices.lastSeen")).map((f) => ({ ...f, line: s.h.facts?.find((m) => m.name === t("settingsInline.projectPage.machine"))?.value })) : []));
    facts = [...affects(nameAll([...new Set(names)], "browsers")), machinesRow(hosts), ...seen];
  }
  // The line is one backend's own ("Closed, or its extension is off."): never said of another that did not say it.
  const { line, about: _, hosts: _on, ...rest } = worst;
  return withFacts({ ...rest, ...(line && same.every((s) => s.h.line === line) ? { line } : {}), why: whys.join(" ") }, facts);
}

/** One backend's connection under a unified entry: its entry, connection, profiles and state. */
export interface Backend {
  e: Entry;
  k: ConnectionRow;
  ps: ProfileRow[];
  /** `ps` as a sentence names them (`namedApart`), which its `state` was read with. */
  named?: ProfileRow[];
  state: Health;
}

/**
 * The profiles of several backends, as a cell says them, each name once: "Chrome and Dia", "Dia" (on two Macs too), "3 profiles". A connected Dia with no
 * profile row yet (made before profiles) still reads as "Dia".
 */
export function backendsProfilesSay(members: readonly Backend[]): string {
  const names = members.flatMap((b) => (b.ps.length ? b.ps.map((p) => shownProfileName(b.e.id, p)) : unifiedParentOf(b.e.id) ? [backendName(b.e)] : []));
  return said([...new Set(names)], "profiles");
}

/** Where several backends run, in words: every machine any of them is on, once ("Mac Studio", "2 machines"). `loaded` as `runsOn` reads it. */
export function backendsRunOn(members: readonly Backend[], machines: readonly Machine[], loaded = true): string {
  const ids = members.flatMap((b) => (b.ps.length ? b.ps.map((p) => profileMachine(b.k, p)) : b.k.default_node_id ? [b.k.default_node_id] : []));
  return said([...new Set(ids.filter(Boolean))].map((id) => listedMachine(machines, id, loaded)).filter(Boolean), "machines");
}

/**
 * Backends folded into the entries they are shown as, in the order the first of each came: one row for Your Browser
 * whether Chrome, Dia or both are connected. Each keeps its members; the row's state is their worst, naming every
 * browser in it (`healthAcross`).
 */
export function foldBackends(catalog: readonly Entry[], items: readonly Backend[]): Array<Backend & { members: Backend[] }> {
  const out: Array<Backend & { members: Backend[] }> = [];
  const at = new Map<string, Backend & { members: Backend[] }>();
  for (const b of items) {
    const id = shownAs(b.e.id);
    const was = at.get(id);
    if (!was) {
      const e = id === b.e.id ? b.e : (entryOf(catalog, id) ?? b.e);
      const row = { ...b, e, members: [b] };
      at.set(id, row);
      out.push(row);
      continue;
    }
    was.members.push(b);
    was.ps = was.members.flatMap((m) => m.ps);
    was.state = healthAcross(was.members.map((m) => ({ e: m.e, ps: m.ps, named: m.named, h: m.state })));
    // The parent's own connection, where it has one, is the row's.
    if (was.members.some((m) => m.e.id === id)) was.k = was.members.find((m) => m.e.id === id)!.k;
  }
  return out;
}
