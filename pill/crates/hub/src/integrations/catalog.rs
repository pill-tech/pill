//! The catalog ([`Catalog`], read once: [`catalog()`]): each integration's
//! manifest and the words it is found by ([`Entry`], [`Words`]), the
//! built-ins this hub was built with, and which of them it offers no one
//! ([`is_withheld_built_in`], [`AgentsCatalog`]).

use super::*;

/// A manifest as written, kept as its text alone and read when asked: the
/// few fields read from here are read seldom, and every built-in's kept
/// read was most of what the catalog held. A built-in's is the program's own
/// deflated bytes, never copied.
#[derive(Clone, Debug)]
pub struct RawManifest(pub(super) Kept);

/// How a [`RawManifest`] is kept.
#[derive(Clone, Debug)]
pub(super) enum Kept {
    Text(String),
    Embedded(&'static embedded::Embedded),
}

impl RawManifest {
    pub fn new(text: impl Into<String>) -> RawManifest {
        RawManifest(Kept::Text(text.into()))
    }

    /// Its text, exactly.
    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        match &self.0 {
            Kept::Text(text) => text.as_str().into(),
            Kept::Embedded(built_in) => built_in.text().into(),
        }
    }

    /// All of it; `null` where it does not read.
    pub fn read(&self) -> Value {
        serde_json::from_str(&self.text()).unwrap_or(Value::Null)
    }

    /// One of its own fields, as [`RawManifest::read`] has it (the last of
    /// two of one name), the rest passed over and never kept.
    pub fn get(&self, key: &str) -> Option<Value> {
        struct Field<'a>(&'a str);
        impl<'de> serde::de::Visitor<'de> for Field<'_> {
            type Value = Option<Value>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a manifest")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Option<Value>, A::Error> {
                let mut found = None;
                while let Some(name) = map.next_key::<String>()? {
                    if name == self.0 {
                        found = Some(map.next_value()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                Ok(found)
            }
        }
        serde::Deserializer::deserialize_map(&mut serde_json::Deserializer::from_str(&self.text()), Field(key)).ok().flatten()
    }

    /// Writes it anew with `change` made.
    pub fn edit(&mut self, change: impl FnOnce(&mut Value)) {
        let mut raw = self.read();
        change(&mut raw);
        *self = raw.into();
    }
}

impl From<Value> for RawManifest {
    fn from(raw: Value) -> RawManifest {
        RawManifest::new(raw.to_string())
    }
}

/// One integration of the catalog.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The catalog's id, as the record names it: `github`, `docker`.
    pub id: String,
    pub manifest: IntegrationManifest,
    /// The manifest as written: what a newer schema adds (an
    /// `extension_pair` sign-in's steps) is read from here.
    pub raw: RawManifest,
    /// A custom plugin's package folder on the machine that keeps it (its
    /// `pill-plugin.json`'s folder, [`crate::custom_plugins::StoredCustomPlugin::entry`]):
    /// where an interpreter's pinned `./script` is, sent with every run of
    /// it ([`IntegrationRunSpec::package_dir`]). None for a built-in.
    pub package_dir: Option<String>,
}

impl Entry {
    /// What a person calls it.
    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    /// The way in a kept profile signs in with: the one it names, else,
    /// for a profile kept from before the manifest's ways in were given,
    /// the manifest's `auth.legacy_provider` (AWS's access keys). None for
    /// no profile, or for an integration with one way in.
    pub fn provider_of<'a>(&'a self, row: Option<&'a IntegrationProfileRow>) -> Option<&'a str> {
        let row = row?;
        row.provider.as_deref().or(self.manifest.auth.legacy_provider.as_deref())
    }

    /// One line of what it does.
    pub fn summary(&self) -> &str {
        self.manifest.summary.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&self.manifest.agent_hints.summary_line)
    }

    /// Whether threads on other machines, in sandboxes and in Isolated VMs
    /// may use it through the hub, before its connection's owner says
    /// otherwise: always (`#26009`), whatever its manifest's
    /// `proxy_allowed` or its locality; a manifest cannot block it. The
    /// plugin's own default
    /// ([`pill_plugin::integration::IntegrationRuntime::proxy_allowed`]) is
    /// the same. A call from elsewhere still runs on the machine that keeps
    /// it, held as its runtime says.
    pub fn proxy_allowed(&self) -> bool {
        true
    }

    /// Whether it may be reached through the hub, as its connection's owner
    /// set it (Rulings 36 and 42: `proxy_allowed` on the connection, the
    /// owner's alone), else yes (`#26009`: on by default; only the owner's
    /// `Some(false)` turns it off). A call from elsewhere is still held in
    /// its own folder on the host, with the blocked subcommands and flags
    /// and the path-escape check.
    pub fn proxy_allowed_for(&self, connection: Option<&IntegrationConnectionRow>) -> bool {
        connection.and_then(|c| c.proxy_allowed).unwrap_or(true)
    }

    /// Whether it is a machine's own (Docker, Tailscale, Your Browser).
    pub fn machine_local(&self) -> bool {
        self.manifest.runtime.execution_locality == ExecutionLocality::LocalHostOnly
    }

    /// What each level may run: the manifest's `runtime.tier_subcommands`
    /// (B0.7), each level's allowlist read strictly
    /// ([`pill_proto::integrations_exec::tier_allows`]). A level it leaves
    /// out runs everything not blocked (`read_only`: only a read-only
    /// sign-in).
    pub fn tier_rules(&self) -> IntegrationTierRules {
        let levels = self.manifest.runtime.tier_subcommands.clone().unwrap_or_default();
        IntegrationTierRules { read_only: levels.read_only, standard: levels.standard, admin: levels.admin }
    }

    /// An MCP server's tool lists at `tier`, as its manifest's
    /// `runtime.tier_tools` says: the Read-only allowlist (only for a
    /// Read-only grant, and only where `read_only` lists its tools), and
    /// the most a grant at `tier` may list and call
    /// ([`pill_plugin::integration::TierTools::ceiling`]). Both `None`
    /// where it lists none ([`crate::remote_mcp::ToolPolicy::with_tier_tools`]).
    pub fn mcp_tier_tools(&self, tier: CapabilityTier) -> (Option<&[String]>, Option<&[String]>) {
        let Some(levels) = self.manifest.runtime.tier_tools.as_ref() else { return (None, None) };
        let read_only = if tier == CapabilityTier::ReadOnly { levels.read_only.as_deref() } else { None };
        (read_only, levels.ceiling(plugin_tier(tier)))
    }

    /// The levels its manifest offers (`runtime.capability_tiers`), in
    /// order, each once; empty: any. Read live, so a connection the record
    /// kept before it kept them is held to them all the same.
    pub fn offered_tiers(&self) -> Vec<CapabilityTier> {
        let tiers: Vec<CapabilityTier> = self
            .manifest
            .runtime
            .capability_tiers
            .iter()
            .map(|tier| match tier {
                pill_plugin::integration::CapabilityTier::ReadOnly => CapabilityTier::ReadOnly,
                pill_plugin::integration::CapabilityTier::Standard => CapabilityTier::Standard,
                pill_plugin::integration::CapabilityTier::Admin => CapabilityTier::Admin,
            })
            .collect();
        offered_tiers_normalize(&tiers)
    }

    /// The flags a caller may never pass (`runtime.blocked_flags`), every
    /// one, a level's own (`tier`) too: the strictest reading, for a run
    /// whose caller's level is not known ([`Entry::blocked_flags_for`]).
    pub fn blocked_flags(&self) -> Vec<BlockedFlagRule> {
        self.blocked_flags_for(None)
    }

    /// The flags a caller at `tier` may never pass: those of every level,
    /// and those of `tier` and the levels above it (`{"flag": "--include",
    /// "tier": "read_only"}` holds for a read-only caller alone). With no
    /// level known, every one. What the hub checks a call against and what
    /// the hosting node checks it again against, so both hold the level's
    /// own rules and nothing goes on the wire a node from before reads
    /// otherwise.
    ///
    /// Beside the manifest's own, the flags pill passes itself
    /// ([`pill_plugin::integration::IntegrationManifest::implicit_blocked_flags`]):
    /// the profile's (`--store`, `--profile`) and every level's pinned
    /// ones, so no caller re-points a run at another profile or turns a
    /// level's switch back off.
    pub fn blocked_flags_for(&self, tier: Option<CapabilityTier>) -> Vec<BlockedFlagRule> {
        self.manifest
            .caller_blocked_flags()
            .iter()
            .filter(|rule| match (tier, rule.tier) {
                (Some(tier), Some(most)) => tier <= proto_tier(most),
                _ => true,
            })
            .map(|rule| BlockedFlagRule { subcommand: rule.subcommand.clone(), flag: rule.flag.clone() })
            .collect()
    }

    /// The manifest's own output redaction, as the node is sent it:
    /// refused, never dropped, when it says nothing or too much.
    pub fn output_redaction(&self) -> Result<Option<pill_proto::integrations_exec::OutputRedactionRule>, String> {
        let Some(redaction) = &self.manifest.runtime.output_redaction else { return Ok(None) };
        let rule = redaction.rule();
        output_redaction_check(&rule).map_err(|why| format!("{}'s manifest: {why}", self.name()))?;
        for pattern in &rule.patterns {
            pill_plugin::integration::redaction_pattern(pattern).map_err(|why| format!("{}'s manifest: {why}", self.name()))?;
        }
        Ok(Some(rule))
    }

    /// The manifest's pairing-link pattern, where it pairs an extension.
    /// One longer than [`LINK_PATTERN_MOST`] is refused, never dropped: a
    /// run whose link could not be scrubbed does not run at all.
    pub fn pair_link_regex(&self) -> Result<Option<String>, String> {
        let auth = self.raw.get("auth");
        let Some(pattern) = auth.as_ref().and_then(pair_section).and_then(|said| said.get("pair_link_regex")).and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()) else {
            return Ok(None);
        };
        if pattern.len() > LINK_PATTERN_MOST {
            return Err(format!("{}'s pairing-link pattern is longer than {LINK_PATTERN_MOST} bytes: it is not run until its manifest is fixed", self.name()));
        }
        Ok(Some(pattern.to_owned()))
    }

    /// The store page of its extension for `browser` (`chrome`, `edge`),
    /// as its manifest pins it (`auth.extension_pair.stores[]`): never an
    /// address a client sends (Ruling 39).
    pub fn store_url(&self, browser: &str) -> Option<String> {
        let auth = self.raw.get("auth")?;
        let stores = pair_section(&auth)?.get("stores")?.as_array()?;
        let url = stores.iter().find(|store| store.get("browser").and_then(Value::as_str) == Some(browser))?.get("url")?.as_str()?;
        url.starts_with("https://").then(|| url.to_owned())
    }

    /// When an agent should reach for it or suggest it, as its manifest
    /// says (`agent_hints.recommend_when`).
    pub fn recommend_when(&self) -> Option<&str> {
        self.manifest.agent_hints.recommend_when.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    /// Its words, by how much a task word found among them weighs
    /// ([`fit`]): what it is called (a one-word id or name of four letters
    /// or more), what it is tagged (one-word tags, capability tags, aliases
    /// and display name), what it says of itself (summary, about, summary
    /// line, when to recommend it, and each word of a many-word id, name or
    /// tag), and its category and shelf. A parenthetical of how it runs
    /// ("(read-only MCP)", [`without_kind_notes`]) weighs nothing: its words
    /// are only for a catalog query ([`Words::noted`]). A many-word id,
    /// name, tag, alias or display name ("Run Cloud", "fact-check", "Docker
    /// Compose", "10-K") weighs as a tag only where the task says it whole,
    /// so none of its common words ("cloud", "check", "compose") is a name
    /// or a tag alone; "many" is counted on its words as written, stop words
    /// and all. Its program and any name of three letters or fewer (`tofu`,
    /// `pup`, `az`) name it only beside [`FIT_LEAST`] of other words: said
    /// alone, one weighs what its own tags or text give it (`aws` 3, its tag)
    /// and no [`IDENTITY_BOOST`] ([`Words::identity`]). Only its
    /// `agent_hints.exclude_terms` veto it ([`Words::veto`]): what its note says
    /// it is not for is told to agents, never matched. Each word is a [`stem`].
    /// Read once per catalog, when first asked for ([`Catalog::words`]), where
    /// its identity is held to what no other integration also claims.
    pub fn words(&self) -> Words {
        let m = &self.manifest;
        let hints = &m.agent_hints;
        let category = serde_json::to_value(m.category).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default().replace('_', " ");
        let shelf = m.subcategory.as_deref().unwrap_or_default().replace('_', " ");
        let mut words = Words::default();
        let mut fragments: Vec<String> = Vec::new();
        // Its id and name, but for the kind of program it is (`mcp`,
        // `server`): one word of four letters or more is a name, and says it
        // outright; a shorter one (`aws`, `opa`) names it only beside other
        // words that fit ([`fit_words`]); a many-word one (`run-cloud`,
        // "Better Stack") is a phrase, its words said.
        for name in [self.id.as_str(), m.name.as_str()] {
            let whole: Vec<String> = raw_words(name).filter(|w| !PROGRAM_WORDS.contains(&w.as_str())).collect();
            match whole.as_slice() {
                [] => continue,
                [one] if one.chars().count() > SHORT_NAME_MOST => {
                    words.named.insert(stem(one));
                    words.names.insert(one.clone());
                    words.written.insert(one.clone());
                }
                [_] => {}
                many => {
                    let phrase: Vec<String> = many.iter().map(|w| stem(w)).collect();
                    if !words.phrases.contains(&phrase) {
                        words.phrases.push(phrase);
                    }
                    fragments.extend(many.iter().cloned());
                }
            }
            words.called.extend(whole.iter().flat_map(|w| [w.clone(), stem(w)]));
            let strong = !matches!(whole.as_slice(), [one] if one.chars().count() <= SHORT_NAME_MOST);
            if !words.identity.iter().any(|known| known.words == whole) {
                words.identity.push(Identity { words: whole, strong });
            }
        }
        // Its program is one word, whole (`gh`, `pscale`: never
        // `slack-mcp-server`'s pieces): a catalog query finds it by it, and a
        // task saying it names it only beside other words that fit.
        if let Some(program) = m.binary_name.as_deref().map(str::to_lowercase).filter(|p| !p.trim().is_empty()) {
            words.called.insert(stem(&program));
            words.called.insert(program.clone());
            let whole: Vec<String> = raw_words(&program).collect();
            if !whole.is_empty() && !words.identity.iter().any(|known| known.words == whole) {
                words.identity.push(Identity { words: whole, strong: false });
            }
        }
        // Tags, aliases and the display name: one word is a tag; many are a
        // phrase, counted only whole, and a tag's words are said.
        let tags = m.tags.iter().chain(hints.capability_tags.iter()).map(|t| (t.as_str(), true));
        let aliases = m.aliases.iter().map(String::as_str).chain(m.display_name.as_deref()).map(|a| (a, false));
        for (text, tag) in tags.chain(aliases) {
            let whole: Vec<String> = raw_words(text).collect();
            match whole.as_slice() {
                [] => {}
                [one] => {
                    if !stop_word(one) {
                        words.tagged.insert(stem(one));
                        words.written.insert(one.clone());
                    }
                }
                many => {
                    let phrase: Vec<String> = many.iter().map(|w| stem(w)).collect();
                    if !words.phrases.contains(&phrase) {
                        words.phrases.push(phrase);
                    }
                    if tag {
                        fragments.extend(many.iter().cloned());
                    }
                }
            }
        }
        words.recommended = stems(hints.recommend_when.as_deref().into_iter().flat_map(fits_when));
        // How it runs ("(read-only MCP)") is no word of what it does, only
        // one a catalog query finds it by.
        let ((summary, summary_notes), (line, line_notes)) = (without_kind_notes(self.summary()), without_kind_notes(&hints.summary_line));
        words.said = stems([summary.as_str(), line.as_str()].into_iter().chain(m.about.as_deref()));
        words.noted = stems([summary_notes.as_str(), line_notes.as_str()].into_iter());
        words.said.extend(words.recommended.iter().cloned());
        words.said.extend(fragments.iter().filter(|w| is_task_word(w)).map(|w| stem(w)));
        words.category = stems([category.as_str(), shelf.as_str()].into_iter());
        words.places = law_places(self, &words.tagged);
        // What it must never be offered for, as its manifest sets it: a
        // word of four letters or more by its stem (`videos`, `animated`),
        // a shorter one (`mov`, `gif`) or one ending in `er` (`trailer`)
        // only as written or with an `s`, a unit (`fps`) only after a
        // number ([`NUMBERED_UNITS`]), and a phrase word by word as written,
        // its last word also in its plural or singular ([`Words::vetoed`]).
        for term in &hints.exclude_terms {
            let whole: Vec<String> = raw_words(term).collect();
            if let [one] = whole.as_slice() {
                if stemmed_veto(one) {
                    words.veto.insert(stem(one));
                }
            }
            if !whole.is_empty() && !words.veto_whole.contains(&whole) {
                words.veto_whole.push(whole);
            }
        }
        words
    }

    /// A hosted MCP server's address for one profile, its region picked
    /// from the manifest's own options
    /// ([`IntegrationManifest::remote_mcp_url`]).
    pub fn remote_mcp_url(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<String, String> {
        self.manifest.remote_mcp_url(provider, fields)
    }

    /// Every hosted MCP server one profile reaches behind its one sign-in
    /// ([`IntegrationManifest::remote_mcp_endpoints`]).
    pub fn remote_mcp_endpoints(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<Vec<pill_plugin::integration::RemoteMcpEndpoint>, String> {
        self.manifest.remote_mcp_endpoints(provider, fields)
    }

    /// What the record keeps of `row`'s values that this manifest still
    /// declares ([`IntegrationManifest::declared_profile_fields`]): what a
    /// hosted server is called with, never what a member gives now.
    pub fn kept_fields(&self, row: Option<&IntegrationProfileRow>) -> BTreeMap<String, String> {
        row.map(|row| self.manifest.declared_profile_fields(row.provider.as_deref(), &row.fields)).unwrap_or_default()
    }

    /// The OAuth scopes a hosted MCP server's sign-in asks for at `tier`
    /// ([`IntegrationManifest::remote_mcp_oauth_scopes`]).
    pub fn remote_mcp_scopes(&self, provider: Option<&str>, tier: CapabilityTier) -> Result<Vec<String>, String> {
        let tier = match tier {
            CapabilityTier::ReadOnly => pill_plugin::integration::CapabilityTier::ReadOnly,
            CapabilityTier::Standard => pill_plugin::integration::CapabilityTier::Standard,
            CapabilityTier::Admin => pill_plugin::integration::CapabilityTier::Admin,
        };
        self.manifest.remote_mcp_oauth_scopes(provider, tier)
    }
}

/// The words a summary line's parenthetical says of how an integration
/// runs or is held, never what it is for: "(hosted)", "(MCP)", "(read-only
/// MCP)", "(stdio MCP)", "(self-hosted)", "(hosted, public)".
const KIND_NOTE_WORDS: &[&str] = &["hosted", "read", "only", "mcp", "stdio", "self", "public"];

/// A text without its parentheticals of [`KIND_NOTE_WORDS`] alone, and
/// those parentheticals' words: "read" in "(read-only MCP)" is no word of
/// what it does, so a task to "read the bill" never finds a read-only tool
/// by it, while a catalog query for "read-only" still does
/// ([`Words::noted`]). Any other parenthetical stays ("(stdio MCP, WebDAV
/// tools only)", "(remindctl, macOS EventKit)").
pub(super) fn without_kind_notes(text: &str) -> (String, String) {
    let (mut kept, mut notes) = (String::new(), String::new());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')').map(|at| at + open) else { break };
        let inner: Vec<String> = raw_words(&rest[open + 1..close]).collect();
        kept.push_str(&rest[..open]);
        if inner.is_empty() || !inner.iter().all(|w| KIND_NOTE_WORDS.contains(&w.as_str())) {
            kept.push_str(&rest[open..=close]);
        } else {
            notes.push_str(&rest[open + 1..close]);
            notes.push(' ');
        }
        rest = &rest[close + 1..];
    }
    kept.push_str(rest);
    (kept, notes)
}

/// The clauses of a recommend-when note that say what it fits: a clause
/// (split at `. ` and `; `) that starts "Not" or "Never" says what it is
/// *not* for, and names the neighbour to take instead. It is told to agents,
/// never matched, so "Not for video (FFmpeg)" never makes a 3D tool fit a
/// video task; nor does it veto: only `agent_hints.exclude_terms` does
/// ([`Words::veto`]).
pub fn fits_when(note: &str) -> impl Iterator<Item = &str> {
    clauses(note).filter(|clause| !negative(clause))
}

/// The clauses of a recommend-when note that say what it is not for
/// ([`fits_when`]): read by agents only.
pub fn not_for(note: &str) -> impl Iterator<Item = &str> {
    clauses(note).filter(|clause| negative(clause))
}

fn clauses(note: &str) -> impl Iterator<Item = &str> {
    note.split(". ").flat_map(|sentence| sentence.split("; "))
}

fn negative(clause: &str) -> bool {
    let lower = clause.trim_start().to_lowercase();
    lower.starts_with("not ") || lower.starts_with("never ")
}

/// The [`stem`]s of the [`task_words`] of these texts.
fn stems<'a>(texts: impl Iterator<Item = &'a str>) -> std::collections::BTreeSet<String> {
    texts.flat_map(task_words).map(|w| stem(&w)).collect()
}

/// An integration's words, as [`Entry::words`] sorts them: each a [`stem`].
#[derive(Clone, Debug, Default)]
pub struct Words {
    /// A one-word id or name of more than [`SHORT_NAME_MOST`] letters.
    pub named: std::collections::BTreeSet<String>,
    /// [`Self::named`] as written, not stemmed: [`rank`] breaks a tie by them
    /// ("email" is Emails, "hosted" is no Hostinger).
    pub names: std::collections::BTreeSet<String>,
    /// Its one-word tags, capability tags, aliases and display name.
    pub tagged: std::collections::BTreeSet<String>,
    /// Its summary, about, summary line and recommend-when note (never a
    /// parenthetical of how it runs, [`without_kind_notes`]), and each word
    /// of a many-word id, name or tag.
    pub said: std::collections::BTreeSet<String>,
    /// The words of its summary line's parentheticals of how it runs
    /// ("(hosted)", "(read-only MCP)"): a catalog query finds it by them
    /// ([`matches_query`]), a task never ([`Words::weight`]).
    pub noted: std::collections::BTreeSet<String>,
    /// What its recommend-when note says it fits (of [`Self::said`]).
    pub recommended: std::collections::BTreeSet<String>,
    /// Its category and shelf: [`CATEGORY_WEIGHT`], never past a veto.
    pub category: std::collections::BTreeSet<String>,
    /// Its many-word ids, names, tags, aliases and display name, each as the
    /// stems of its words as written ([`raw_words`]), counted only whole.
    pub phrases: Vec<Vec<String>>,
    /// Its one-word names, tags, aliases and display name as written, not
    /// stemmed: [`rank`] breaks a tie by them ("todo" as written beats
    /// "printer" as a form of `printing`).
    pub written: std::collections::BTreeSet<String>,
    /// Every word of its id, name and program, as written and as a stem: a
    /// catalog query finds it by any ([`matches_query`]).
    pub called: std::collections::BTreeSet<String>,
    /// The stems of its one-word `exclude_terms` matched by stem
    /// ([`stemmed_veto`]): a task with a word of that stem never offers it,
    /// unless the task names it by its id or name ([`Identity::strong`]).
    pub veto: std::collections::BTreeSet<String>,
    /// Each of its `exclude_terms` as its words as written: a task saying
    /// one whole, its last word also in its plural or singular ("frame
    /// rates", "YouTube Shorts", "motion graphic"), never offers it; a
    /// one-word term not matched by stem with an `s` (`gifs`, `trailers`),
    /// a unit ([`NUMBERED_UNITS`]) only after a number ("24fps", "60 fps").
    pub veto_whole: Vec<Vec<String>>,
    /// Its id, name and program, each as its lower-case words in order
    /// ([`raw_words`]): a task that says one names it.
    pub identity: Vec<Identity>,
    /// The places it reads the law of, where it is tagged `law` or
    /// `legal` ([`law_places`]). Such a law is never offered ([`fit_words`])
    /// for a task that names places, none of them its; nor where the only
    /// words of it the task has are places; nor, where the task names none
    /// of its places, where its other words the task has are only those any
    /// law says (`GENERIC_LAW`: "employment law article 5"); nor for a
    /// household bill (`household_bill`: "my gas bill"), unless the task
    /// asks of law or names one of its places.
    pub places: std::collections::BTreeSet<&'static str>,
}

/// How a task can name an integration ([`Words::identity`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    /// Its lower-case words in order ([`raw_words`]).
    pub words: Vec<String>,
    /// Its id or name of more than one word or more than
    /// [`SHORT_NAME_MOST`] letters ("blender", "baku", "better stack"):
    /// said, it names the integration outright, adding [`IDENTITY_BOOST`]
    /// and past any veto. Else (its program, `ba`, `tofu`, or a short name,
    /// `aws`, `opa`) it adds the boost only where the integration already
    /// weighs [`FIT_LEAST`] without the stems of its weak identities the
    /// task says, and never past a veto.
    pub strong: bool,
}

impl Words {
    /// What a task word weighs here: [`NAME_WEIGHT`] where the entry is
    /// called it, [`TAG_WEIGHT`] where it is tagged it, [`TEXT_WEIGHT`]
    /// where it only says it, [`CATEGORY_WEIGHT`] where its category or
    /// shelf does; 0 where it is not found. A many-word alias weighs only
    /// whole ([`fit_words`]).
    pub fn weight(&self, stemmed: &str) -> usize {
        if self.named.contains(stemmed) {
            NAME_WEIGHT
        } else if self.tagged.contains(stemmed) {
            TAG_WEIGHT
        } else if self.said.contains(stemmed) {
            TEXT_WEIGHT
        } else if self.category.contains(stemmed) {
            CATEGORY_WEIGHT
        } else {
            0
        }
    }

    /// Whether a catalog query's word is any of its words, a phrase's, its
    /// program's and how it runs ([`Self::noted`]) included.
    pub(super) fn has(&self, stemmed: &str) -> bool {
        self.weight(stemmed) > 0 || self.called.contains(stemmed) || self.noted.contains(stemmed) || self.phrases.iter().flatten().any(|w| w == stemmed)
    }

    /// Whether a task says what it must never be offered for. A phrase
    /// is matched word by word as written, its last word (where English
    /// inflects a phrase) also in its plural or singular ([`same_number`]),
    /// never by its stems: "frame rates" and "YouTube Shorts" veto,
    /// "walking through" a door is no "walk-through", nor a character who
    /// "walks through" one. A one-word term matched by stem is matched here
    /// only as written: its other forms are its stem's ([`Words::veto`]).
    pub(super) fn vetoed(&self, asked: &Asked) -> bool {
        let whole = self.veto_whole.iter().any(|term| match term.as_slice() {
            [unit] if NUMBERED_UNITS.contains(&unit.as_str()) => numbered(&asked.raw, unit),
            [one] if !stemmed_veto(one) => asked.raw.iter().any(|w| w == one || w.strip_suffix('s') == Some(one.as_str())),
            [first @ .., last] if !first.is_empty() => {
                asked.raw.windows(term.len()).any(|run| run.split_last().is_some_and(|(said_last, said)| said == first && same_number(said_last, last)))
            }
            _ => says(&asked.raw, term),
        });
        whole || asked.raw.iter().zip(&asked.raw_stems).any(|(w, stemmed)| w.chars().count() >= STEMMED_VETO_LEAST && self.veto.contains(stemmed))
    }
}

/// The catalog's id of a manifest: its id after `dev.pill.`, else the
/// folder it came from.
pub fn catalog_id(manifest_id: &str, folder: &str) -> String {
    manifest_id.strip_prefix("dev.pill.").filter(|id| pill_proto::integration_id_check(id).is_ok()).map(str::to_owned).unwrap_or_else(|| folder.to_owned())
}

/// Whether `id` names one of [`HIDDEN_BUILT_IN_INTEGRATIONS`], by its
/// catalog id or its manifest's (`dev.pill.<id>`), in any case, and this hub
/// was not told to offer it ([`REVIEW_INTEGRATIONS_ENV`], read once).
pub fn is_hidden_built_in(id: &str) -> bool {
    static REVIEWED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    held_back(id, REVIEWED.get_or_init(|| std::env::var(REVIEW_INTEGRATIONS_ENV).unwrap_or_default()))
}

/// [`is_hidden_built_in`], with the ones `reviewed` names offered.
pub(super) fn held_back(id: &str, reviewed: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    let id = id.strip_prefix("dev.pill.").unwrap_or(&id);
    HIDDEN_BUILT_IN_INTEGRATIONS.contains(&id) && !reviewed.split(',').any(|said| said.trim().eq_ignore_ascii_case(id))
}

/// The catalog's id of the integration an agent named as `id`: by either of a
/// built-in's ids, in any case.
pub(super) fn id_as_kept(id: &str) -> String {
    let said = id.trim().to_ascii_lowercase();
    said.strip_prefix("dev.pill.").map(str::to_owned).unwrap_or(said)
}

/// Whether `id` names a built-in this hub offers no one: a hidden one
/// ([`is_hidden_built_in`]), or a staged one
/// ([`STAGED_BUILT_IN_INTEGRATIONS`]) whose own feature the hub does not
/// offer (`offers`: [`WayIn::offers_feature`]). By either of its ids, in any
/// case.
pub fn is_withheld_built_in(id: &str, offers: impl Fn(&str) -> bool) -> bool {
    let said = id_as_kept(id);
    let staged = STAGED_BUILT_IN_INTEGRATIONS.iter().find(|(id, _)| *id == said);
    staged.is_some_and(|(_, feature)| !offers(feature)) || is_hidden_built_in(id)
}

/// A catalog as a hub's agents are told of it: what is in it, and which of
/// that the hub offers no one. A catalog alone says nothing of its hub, so
/// the staged built-ins ([`STAGED_BUILT_IN_INTEGRATIONS`]) are withheld: only
/// [`AgentsCatalog`] offers them, each on a hub that says its own feature.
pub trait ToldOf {
    fn catalog(&self) -> &Catalog;
    /// [`is_withheld_built_in`], on this hub.
    fn withholds(&self, id: &str) -> bool {
        is_withheld_built_in(id, |_| false)
    }
    /// Whether the hub runs the triggers that poll an MCP server's tool
    /// (`INTEGRATION_MCP_TRIGGERS_FEATURE`).
    fn polls_tools(&self) -> bool {
        false
    }
}

impl ToldOf for Catalog {
    fn catalog(&self) -> &Catalog {
        self
    }
}

/// The catalog one hub's agents see (`custom_plugins::CustomPlugins::for_agents`),
/// with the features of [`STAGED_BUILT_IN_INTEGRATIONS`] that hub offers.
#[derive(Clone)]
pub struct AgentsCatalog {
    known: crate::custom_plugins::Known,
    offered: Vec<&'static str>,
    polls_tools: bool,
}

impl AgentsCatalog {
    /// `offers`: whether the hub offers a feature ([`WayIn::offers_feature`]).
    pub fn new(known: crate::custom_plugins::Known, offers: impl Fn(&str) -> bool) -> AgentsCatalog {
        let mut offered: Vec<&'static str> = STAGED_BUILT_IN_INTEGRATIONS.iter().map(|(_, feature)| *feature).filter(|feature| offers(feature)).collect();
        offered.dedup();
        AgentsCatalog { known, offered, polls_tools: offers(pill_proto::wire::INTEGRATION_MCP_TRIGGERS_FEATURE) }
    }
}

impl ToldOf for AgentsCatalog {
    fn catalog(&self) -> &Catalog {
        &self.known
    }
    fn withholds(&self, id: &str) -> bool {
        is_withheld_built_in(id, |feature| self.offered.contains(&feature))
    }
    fn polls_tools(&self) -> bool {
        self.polls_tools
    }
}

/// What an agent is told of an integration with no connection: to suggest
/// it to the owner, but for one held back on this hub (`withheld`:
/// [`is_withheld_built_in`]), which `integration_suggest` never offers and
/// nobody can connect now.
pub(super) fn not_connected(id: &str, withheld: bool) -> String {
    if withheld {
        format!("{id} is not connected, and cannot be now: it is not offered yet. Do the task another way")
    } else {
        format!("{id} is not connected: suggest it to the owner (`integration_suggest`)")
    }
}

/// The integrations a hub knows, by their catalog id.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub(super) entries: BTreeMap<String, Entry>,
    /// Each entry's words, read once, when first asked for
    /// ([`Catalog::all_words`]): only a search or a suggestion does.
    pub(super) words: OnceLock<BTreeMap<String, Words>>,
    /// The folders left out, with why.
    skipped: Vec<(String, String)>,
}

impl Catalog {
    /// The built-in integrations in `<plugins>/integrations/*/pill-plugin.json`:
    /// one that does not read or pass its checks is left out, and said.
    pub fn load(plugins: &Path) -> Catalog {
        let Ok(folders) = std::fs::read_dir(plugins.join(FOLDER)) else { return Catalog::read(BTreeMap::new(), Vec::new()) };
        let mut found: Vec<(String, String)> = folders
            .flatten()
            .filter_map(|folder| {
                let path = folder.path();
                let name = path.file_name()?.to_string_lossy().into_owned();
                let text = std::fs::read_to_string(path.join(pill_plugin::manifest::FILE)).ok()?;
                Some((name, text))
            })
            .collect();
        found.sort();
        Catalog::parse(found.into_iter().map(|(name, text)| (name, text.clone(), RawManifest::new(text))))
    }

    /// The built-in integrations this hub was built with
    /// (`plugins/integrations` at its commit, carried in the program by
    /// `build.rs`), read as [`Catalog::load`] reads them from a folder.
    pub fn load_embedded() -> Catalog {
        Catalog::parse(embedded::EMBEDDED_INTEGRATIONS.iter().map(|built_in| (built_in.folder.to_owned(), built_in.text(), RawManifest(Kept::Embedded(built_in)))))
    }

    /// A catalog of these `(folder, pill-plugin.json)` manifests, in folder
    /// order, each with what is kept of its text: one that does not read or
    /// pass its checks is left out, and said.
    fn parse(found: impl IntoIterator<Item = (String, String, RawManifest)>) -> Catalog {
        let (mut entries, mut skipped) = (BTreeMap::new(), Vec::new());
        for (name, text, raw) in found {
            let manifest = match IntegrationManifest::from_json(&text) {
                Ok(manifest) => manifest,
                Err(why) => {
                    eprintln!("pill-hub: built-in integration {name}'s manifest does not read, left out: {why}");
                    skipped.push((name, why));
                    continue;
                }
            };
            // The manifest's own checks; its package (an icon not drawn yet)
            // is the catalog's, not a run's.
            if let Err(why) = manifest.check(None, true) {
                eprintln!("pill-hub: built-in integration {name}'s manifest does not pass its checks, left out: {}", why.join("; "));
                skipped.push((name, why.join("; ")));
                continue;
            }
            let id = catalog_id(&manifest.id, &name);
            entries.insert(id.clone(), Entry { id, manifest, raw, package_dir: None });
        }
        Catalog::read(entries, skipped)
    }

    /// This catalog with `more` beside its own entries (the owner's
    /// plugins, `crate::custom_plugins`): one whose id is here already is
    /// left out, so a built-in is never shadowed.
    pub fn joined(&self, more: impl IntoIterator<Item = Entry>) -> Catalog {
        let mut entries = self.entries.clone();
        for entry in more {
            entries.entry(entry.id.clone()).or_insert(entry);
        }
        Catalog::read(entries, self.skipped.clone())
    }

    /// A catalog of these entries (tests).
    pub fn of(entries: impl IntoIterator<Item = Entry>) -> Catalog {
        Catalog::read(entries.into_iter().map(|e| (e.id.clone(), e)).collect(), Vec::new())
    }

    /// A catalog of these entries, their words not read yet.
    fn read(entries: BTreeMap<String, Entry>, skipped: Vec<(String, String)>) -> Catalog {
        Catalog { entries, words: OnceLock::new(), skipped }
    }

    /// Every entry's words, by its id, each read once: a one-word
    /// identity (its id, name or program) another entry also names or tags
    /// ("emails" beside Resend's `email`, "datasets" beside Hugging Face's)
    /// names nothing.
    pub(super) fn all_words(&self) -> &BTreeMap<String, Words> {
        self.words.get_or_init(|| Catalog::words_of(&self.entries))
    }

    fn words_of(entries: &BTreeMap<String, Entry>) -> BTreeMap<String, Words> {
        let mut words: BTreeMap<String, Words> = entries.iter().map(|(id, e)| (id.clone(), e.words())).collect();
        let shared: BTreeMap<String, Vec<Vec<String>>> = words
            .iter()
            .map(|(id, own)| {
                let elsewhere = |w: &str| words.iter().any(|(other, theirs)| other != id && (theirs.named.contains(w) || theirs.tagged.contains(w)));
                (id.clone(), own.identity.iter().filter(|known| matches!(known.words.as_slice(), [one] if elsewhere(&stem(one)))).map(|known| known.words.clone()).collect())
            })
            .collect();
        for (id, gone) in shared {
            if let Some(own) = words.get_mut(&id) {
                own.identity.retain(|known| !gone.contains(&known.words));
            }
        }
        words
    }

    /// An entry's words ([`Entry::words`]), read once with every other's.
    pub fn words(&self, id: &str) -> Option<&Words> {
        self.all_words().get(id.trim())
    }

    /// The folders left out, with why.
    pub fn skipped(&self) -> &[(String, String)] {
        &self.skipped
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id.trim())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    /// The entries whose manifest bounds how long what is derived of their
    /// data is kept, with its days, and every entry's id.
    pub(crate) fn bounded(&self) -> (Vec<(Entry, u32)>, Vec<String>) {
        let days = |entry: &Entry| entry.manifest.retention.as_ref().and_then(|policy| policy.derived_max_days);
        (self.iter().filter_map(|entry| days(entry).map(|days| (entry.clone(), days))).collect(), self.entries.keys().cloned().collect())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The built-in integrations the hub's program carries (`build.rs`).
pub(super) mod embedded {
    /// A built-in integration, its manifest deflated.
    #[derive(Debug)]
    pub struct Embedded {
        pub folder: &'static str,
        /// The catalog's id of it ([`super::catalog_id`]).
        pub id: &'static str,
        /// Its manifest's `retention.derived_max_days`.
        pub derived_max_days: Option<u32>,
        pub deflated: &'static [u8],
    }

    impl Embedded {
        /// Its `pill-plugin.json`, as written.
        pub fn text(&self) -> String {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut flate2::bufread::DeflateDecoder::new(self.deflated), &mut text).expect("a manifest the build deflated");
            text
        }

        /// Its entry, read anew and kept by no one. Every embedded manifest
        /// reads and passes its checks (held by a test), so they are not run.
        pub fn entry(&'static self) -> Option<super::Entry> {
            let manifest = super::IntegrationManifest::from_json(&self.text()).ok()?;
            Some(super::Entry { id: self.id.to_owned(), manifest, raw: super::RawManifest(super::Kept::Embedded(self)), package_dir: None })
        }
    }

    include!(concat!(env!("OUT_DIR"), "/embedded_integrations.rs"));
}

/// The folder of each built-in integration this hub was built with, sorted:
/// each holds a mark (`icon.svg`) the app draws by that name.
pub fn built_in_folders() -> impl Iterator<Item = &'static str> {
    embedded::EMBEDDED_INTEGRATIONS.iter().map(|built_in| built_in.folder)
}

/// Where the built-in integrations are read from: the folder `given`
/// (`PILL_HUB_PLUGINS`, trimmed, not empty) when it holds `integrations/`
/// (tests and custom deployments, an empty one too); else none, and the hub
/// reads the ones it was built with ([`Catalog::load_embedded`]). Never the
/// plugins beside the program: a hub updated in place keeps no `plugins/`, a
/// desktop hub's holds only the channels, and one left from an older release
/// would hold that release's manifests, with its older policies.
pub(super) fn plugins_dir(given: Option<std::ffi::OsString>) -> Option<PathBuf> {
    given.and_then(|f| f.into_string().ok()).map(|f| f.trim().to_owned()).filter(|f| !f.is_empty()).map(PathBuf::from).filter(|dir| dir.join(FOLDER).is_dir())
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

/// The hub's catalog, read once and kept: some 10 MB. What a quiet hub does
/// by itself, or as a screen opens, asks [`built_ins_passing`] or
/// [`bounded_built_ins`] instead.
pub fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(|| match plugins_dir(std::env::var_os("PILL_HUB_PLUGINS")) {
        Some(dir) => Catalog::load(&dir),
        None => Catalog::load_embedded(),
    })
}

/// Whether the catalog was read and is kept ([`catalog`]): not on a hub no
/// one has used since it started, whatever a screen opening asks or a sweep
/// looks for.
pub fn catalog_kept() -> bool {
    CATALOG.get().is_some()
}

/// The embedded built-ins, where the hub's catalog is theirs and is not kept
/// already ([`catalog`]).
fn unread_built_ins() -> Option<&'static [embedded::Embedded]> {
    (CATALOG.get().is_none() && plugins_dir(std::env::var_os("PILL_HUB_PLUGINS")).is_none()).then_some(embedded::EMBEDDED_INTEGRATIONS)
}

/// What `each` makes of every built-in `wanted` by its id, in the catalog's
/// order. Where the catalog is not kept yet it is not kept for this: each
/// built-in is read, given to `each` and let go of. Reads every manifest, so
/// call it where blocking is fine.
pub(super) fn built_ins_passing<T>(wanted: impl Fn(&str) -> bool, mut each: impl FnMut(&Entry) -> T) -> Vec<T> {
    let Some(unread) = unread_built_ins() else { return catalog().iter().filter(|entry| wanted(&entry.id)).map(each).collect() };
    let mut made: Vec<(&str, T)> = unread.iter().filter(|built_in| wanted(built_in.id)).filter_map(|built_in| Some((built_in.id, each(&built_in.entry()?)))).collect();
    made.sort_by_key(|(id, _)| *id);
    made.into_iter().map(|(_, one)| one).collect()
}

/// The built-in of this id ([`Catalog::get`]), its manifest alone read where
/// the catalog is not kept.
pub(crate) fn built_in(id: &str) -> Option<Entry> {
    match unread_built_ins() {
        Some(unread) => unread.iter().find(|built_in| built_in.id == id.trim())?.entry(),
        None => catalog().get(id).cloned(),
    }
}

/// Whether `id` (trimmed, in lower case) is a built-in's, by its catalog id
/// or its manifest's (`dev.pill.<id>`): no manifest is read for it, and the
/// catalog is not kept for it.
pub(super) fn names_built_in(id: &str) -> bool {
    match unread_built_ins() {
        Some(unread) => {
            let id = id.strip_prefix("dev.pill.").unwrap_or(id);
            unread.iter().any(|built_in| built_in.id == id)
        }
        None => catalog().get(id).is_some() || catalog().iter().any(|entry| entry.manifest.id == id),
    }
}

/// The built-ins whose manifest bounds how long what is derived of their data
/// is kept, with its days, and every built-in's id: what a retention sweep
/// asks, each hour, and no other manifest read for it.
pub(crate) fn bounded_built_ins() -> (Vec<(Entry, u32)>, Vec<String>) {
    match unread_built_ins() {
        Some(unread) => {
            // Its days first: no manifest without them is read.
            let bounded = unread.iter().filter_map(|built_in| built_in.derived_max_days.and_then(|days| Some((built_in.entry()?, days))));
            (bounded.collect(), unread.iter().map(|built_in| built_in.id.to_owned()).collect())
        }
        None => catalog().bounded(),
    }
}
