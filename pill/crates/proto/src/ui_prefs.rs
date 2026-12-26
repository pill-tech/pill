//! A member's own UI preferences, kept on his member row (`ui_prefs`) so
//! every device of his reads the same: the order and folding of Search's
//! categories and of the sidebar's sections, the models he starred in
//! the model picker, which Settled sections the sidebar hides, which of the
//! sidebar's thread sections (Working, Waiting, Snoozed) it shows, whether
//! his threads are read as their answers only, and how the app looks to him
//! ([`AppearancePrefs`]: theme, accent, fonts, code and his own themes).
//!
//! Changed with `member.set_ui_prefs` ([`MemberSetUiPrefs`]), a patch: a
//! field left out is kept as it was.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A category of Search's results.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchCategory {
    Discussions,
    Threads,
    Tasks,
    Outcomes,
}

/// Search's categories as they come when the member set no order.
pub const DEFAULT_SEARCH_ORDER: [SearchCategory; 4] = [SearchCategory::Discussions, SearchCategory::Threads, SearchCategory::Tasks, SearchCategory::Outcomes];

/// A section of a project's sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSection {
    Outcomes,
    Discussions,
}

/// The sidebar's sections as they come when the member set no order:
/// Outcomes on top.
pub const DEFAULT_SIDEBAR_ORDER: [SidebarSection; 2] = [SidebarSection::Outcomes, SidebarSection::Discussions];

/// A model the member starred in the model picker: its harness and its
/// model, as the picker names a row.
///
/// `harness` and `model` apart, so a model holding `:` or `/` is never
/// misread.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct FavoriteModel {
    pub harness: String,
    pub model: String,
}

/// The most models a member may star.
pub const FAVORITE_MODELS_MAX: usize = 100;
/// The longest harness name a starred model holds, in characters.
pub const FAVORITE_HARNESS_MAX: usize = 64;
/// The longest model name a starred model holds, in characters.
pub const FAVORITE_MODEL_MAX: usize = 200;

/// The product feature the appearance preferences are part of
/// ([`crate::features`]). The hub takes and keeps them whatever it offers;
/// the app sends them, and a thread's tool names them, only where it is said.
pub const APPEARANCE_FEATURE: &str = "appearance_customization";

/// The theme that is no choice at all: Pill's own.
pub const DEFAULT_THEME: &str = "pill";
/// The accent that is no choice at all: the theme's own.
pub const DEFAULT_ACCENT: &str = "default";
/// What a `theme` naming one of the member's own themes starts with, its id
/// after it.
pub const CUSTOM_THEME_PREFIX: &str = "custom:";
/// The most themes of his own a member keeps.
pub const CUSTOM_THEMES_MAX: usize = 16;
/// The longest name of a member's own theme, in characters.
pub const CUSTOM_THEME_NAME_MAX: usize = 48;
/// The longest id of a theme, a preset's or a member's own.
pub const THEME_ID_MAX: usize = 32;
/// The longest name of an accent.
pub const ACCENT_NAME_MAX: usize = 24;

/// The font of the app's own words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UiFont {
    #[default]
    InstrumentSans,
    System,
    Inter,
    Atkinson,
}

/// The font of what is read: messages and documents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadingFont {
    // The UI font, whichever it is.
    #[default]
    Same,
    InstrumentSans,
    System,
    Inter,
    Newsreader,
    Atkinson,
}

/// The font of code and the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CodeFont {
    #[default]
    #[serde(rename = "jetbrains_mono")]
    JetBrainsMono,
    SystemMono,
    IbmPlexMono,
    FiraCode,
}

/// Colors of code and changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CustomSyntaxPalette {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub string: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub added: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub deleted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub renamed: Option<String>,
}

/// Every color `#RRGGBB`. One left out follows from the others.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CustomThemePalette {
    pub ground: String,
    pub panel: String,
    pub control: String,
    pub text: String,
    pub text_muted: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub float: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub button: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub on_button: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub fault: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "CustomSyntaxPalette")]
    pub syntax: Option<CustomSyntaxPalette>,
}

/// A theme a member made: its colors in the dark and in the light.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CustomTheme {
    /// 1 to 32 of a-z, 0-9, `_` and `-`; no two alike.
    pub id: String,
    /// At most 48 characters.
    pub name: String,
    /// The preset it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub base: Option<String>,
    pub dark: CustomThemePalette,
    pub light: CustomThemePalette,
}

/// How the app looks to a member, on every device of his. Each left out is
/// the default, and a default is never written.
///
/// It reads whatever a later release wrote ([`AppearancePrefs::kept`]):
/// anything this build does not know is dropped, never failing the member
/// row. What a member sends ([`AppearancePrefsPatch`]) stays strict.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AppearancePrefs {
    /// A preset's id, or `custom:<id>` of one of `custom_themes`. Left out,
    /// Pill's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// An accent's name or `#RRGGBB`. Left out, the theme's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// Left out, Instrument Sans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_font: Option<UiFont>,
    /// Left out, the UI font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading_font: Option<ReadingFont>,
    /// Left out, JetBrains Mono.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_font: Option<CodeFont>,
    /// Long lines of code wrap (only `true` is kept).
    #[serde(default, skip_serializing_if = "is_false")]
    pub code_wrap: bool,
    /// The terminal and code take the theme's colors: on when left out, so
    /// only `false` is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_sync: Option<bool>,
    /// The themes he made, in his order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_themes: Option<Vec<CustomTheme>>,
}

impl<'de> Deserialize<'de> for AppearancePrefs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde_json::Value::deserialize(deserializer).map(|value| Self::kept(&value))
    }
}

/// A member's UI preferences. Each left out is the default: Search's and
/// the sidebar's default order, nothing folded, nothing starred, every
/// Settled section shown, Working and Snoozed shown, Waiting not, a thread
/// drawn with all of its work, the app as Pill comes.
///
/// As kept on the member row it reads whatever a later release wrote: a
/// category or section this build does not know is dropped from an order
/// and a fold, never failing the whole member row. What a member sends
/// (`member.set_ui_prefs`, [`MemberSetUiPrefs`]) stays strict.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemberUiPrefs {
    /// Search's categories in the member's order: each once.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_order")]
    pub search_order: Option<Vec<SearchCategory>>,
    /// Search's categories the member folded (only `true` is kept).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_folded")]
    pub search_collapsed: Option<BTreeMap<SearchCategory, bool>>,
    /// The sidebar's sections in the member's order: each once.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_order")]
    pub sidebar_order: Option<Vec<SidebarSection>>,
    /// The sidebar's sections the member folded (only `true` is kept).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_folded")]
    pub sidebar_collapsed: Option<BTreeMap<SidebarSection, bool>>,
    /// The models the member starred, in his order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favorite_models: Option<Vec<FavoriteModel>>,
    /// The sidebar hides a project's Settled outcomes (only `true` is
    /// kept). Search still finds them.
    #[serde(default, skip_serializing_if = "is_false", deserialize_with = "tolerant_bool")]
    pub hide_settled_outcomes: bool,
    /// The sidebar hides Home's Settled threads (only `true` is kept).
    /// Search still finds them.
    #[serde(default, skip_serializing_if = "is_false", deserialize_with = "tolerant_bool")]
    pub hide_settled_threads: bool,
    /// The sidebar hides a project's Settled discussions (only `true` is
    /// kept). Search still finds them.
    #[serde(default, skip_serializing_if = "is_false", deserialize_with = "tolerant_bool")]
    pub hide_settled_discussions: bool,
    /// The sidebar folds threads waiting in the background (on another
    /// thread, a tool or a task) into a Waiting section (only `true` is
    /// kept). Off by default.
    #[serde(default, skip_serializing_if = "is_false", deserialize_with = "tolerant_bool")]
    pub show_waiting_section: bool,
    /// The sidebar leaves running threads in its main list instead of a
    /// Working section (only `true` is kept). Off by default: Working shows.
    #[serde(default, skip_serializing_if = "is_false", deserialize_with = "tolerant_bool")]
    pub hide_working_section: bool,
    /// The sidebar hides its Snoozed section (only `true` is kept). Search
    /// still finds snoozed threads.
    #[serde(default, skip_serializing_if = "is_false", deserialize_with = "tolerant_bool")]
    pub hide_snoozed_threads: bool,
    /// A thread's finished replies are drawn as their answers, the work of
    /// each folded to one line (only `true` is kept; none is off). Drawn
    /// only where the hub says `feat:discussions_answers_only`.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_on")]
    pub answers_only: Option<bool>,
    /// How the app looks to him: theme, accent, fonts, code and his own
    /// themes. Left out, as Pill comes.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "tolerant_appearance")]
    pub appearance: Option<AppearancePrefs>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A value of a kept preference: one this build knows, or one a later
/// release added, read and let go.
#[derive(Deserialize)]
#[serde(untagged)]
enum Tolerant<T> {
    Known(T),
    Other(serde::de::IgnoredAny),
}

/// A kept order: entries this build does not know dropped, repeats kept
/// once; none left, no order.
fn tolerant_order<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + PartialEq,
{
    let Some(given) = Option::<Vec<Tolerant<T>>>::deserialize(deserializer)? else { return Ok(None) };
    let mut out: Vec<T> = Vec::new();
    for entry in given {
        if let Tolerant::Known(item) = entry {
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

/// A kept fold: keys this build does not know (and anything but `true`)
/// dropped; none left, no fold.
fn tolerant_folded<'de, D, K>(deserializer: D) -> Result<Option<BTreeMap<K, bool>>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: serde::de::DeserializeOwned + Ord,
{
    let Some(given) = Option::<BTreeMap<String, Tolerant<bool>>>::deserialize(deserializer)? else { return Ok(None) };
    let mut out: BTreeMap<K, bool> = BTreeMap::new();
    for (key, folded) in given {
        let Ok(key) = serde_json::from_value::<K>(serde_json::Value::String(key)) else { continue };
        if matches!(folded, Tolerant::Known(true)) {
            out.insert(key, true);
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

/// A kept switch: `true` only when it reads `true`; left out, `null` or
/// anything a later release wrote reads as off, never failing the row.
fn tolerant_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let given = Option::<Tolerant<bool>>::deserialize(deserializer)?;
    Ok(matches!(given, Some(Tolerant::Known(true))))
}

/// A kept choice that is on or not set: [`tolerant_bool`], off read as none.
fn tolerant_on<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(tolerant_bool(deserializer)?.then_some(true))
}

/// A kept appearance: what this build knows of it; nothing known, none.
fn tolerant_appearance<'de, D>(deserializer: D) -> Result<Option<AppearancePrefs>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let kept = AppearancePrefs::deserialize(deserializer)?;
    Ok((!kept.is_empty()).then_some(kept))
}

/// A field of a patch that is left out (`None`, no change), `null`
/// (`Some(None)`, back to the default) or a value.
fn set_or_clear<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

impl AppearancePrefs {
    /// Whether every field is its default.
    pub fn is_empty(&self) -> bool {
        self.theme.is_none()
            && self.accent.is_none()
            && self.ui_font.is_none()
            && self.reading_font.is_none()
            && self.code_font.is_none()
            && !self.code_wrap
            && self.terminal_sync.is_none()
            && self.custom_themes.is_none()
    }

    /// What this build knows of an appearance as it was kept, by this
    /// release or a later one. A value it would not take is dropped alone:
    /// a font it does not have, an optional color it cannot read; a theme
    /// goes whole only without what every theme needs (its id, name and
    /// core colors). Anything but an object is no appearance.
    pub fn kept(value: &serde_json::Value) -> Self {
        let mut custom_themes: Vec<CustomTheme> = Vec::new();
        for theme in value["custom_themes"].as_array().into_iter().flatten().filter_map(kept_theme) {
            if custom_themes.iter().all(|had| had.id != theme.id) {
                custom_themes.push(theme);
            }
        }
        Self {
            theme: value["theme"].as_str().and_then(|theme| normalize_theme(theme).ok().flatten()),
            accent: value["accent"].as_str().and_then(|accent| normalize_accent(accent).ok().flatten()),
            ui_font: kept_word(&value["ui_font"]),
            reading_font: kept_word(&value["reading_font"]),
            code_font: kept_word(&value["code_font"]),
            code_wrap: value["code_wrap"] == true,
            terminal_sync: (value["terminal_sync"] == false).then_some(false),
            custom_themes: (!custom_themes.is_empty()).then_some(custom_themes),
        }
    }

    /// Whether `theme` names one of the member's own that is not there.
    fn dangles(&self) -> bool {
        let Some(id) = self.theme.as_deref().and_then(|theme| theme.strip_prefix(CUSTOM_THEME_PREFIX)) else { return false };
        !self.custom_themes.iter().flatten().any(|theme| theme.id == id)
    }
}

/// `value` unless it is the default, which is never kept.
fn not_default<T: Default + PartialEq>(value: T) -> Option<T> {
    (value != T::default()).then_some(value)
}

/// A kept word of a fixed choice: one this build knows, and not the default.
fn kept_word<T: serde::de::DeserializeOwned + Default + PartialEq>(value: &serde_json::Value) -> Option<T> {
    value.is_string().then(|| serde_json::from_value(value.clone()).ok()).flatten().and_then(not_default)
}

fn kept_theme(value: &serde_json::Value) -> Option<CustomTheme> {
    let base = value["base"].as_str().filter(|base| is_id(base, THEME_ID_MAX, false));
    Some(CustomTheme {
        id: value["id"].as_str().filter(|id| is_id(id, THEME_ID_MAX, true))?.to_owned(),
        name: checked(value["name"].as_str()?, "a theme's `name`", CUSTOM_THEME_NAME_MAX).ok()?,
        base: base.map(str::to_owned),
        dark: kept_palette(&value["dark"])?,
        light: kept_palette(&value["light"])?,
    })
}

fn kept_palette(value: &serde_json::Value) -> Option<CustomThemePalette> {
    let color = |key: &str| value[key].as_str().and_then(hex_color);
    let code = |key: &str| value["syntax"][key].as_str().and_then(hex_color);
    let syntax = CustomSyntaxPalette {
        key: code("key"),
        string: code("string"),
        number: code("number"),
        name: code("name"),
        added: code("added"),
        deleted: code("deleted"),
        modified: code("modified"),
        renamed: code("renamed"),
    };
    Some(CustomThemePalette {
        ground: color("ground")?,
        panel: color("panel")?,
        control: color("control")?,
        text: color("text")?,
        text_muted: color("text_muted")?,
        float: color("float"),
        line: color("line"),
        button: color("button"),
        on_button: color("on_button"),
        fault: color("fault"),
        syntax: not_default(syntax),
    })
}

impl MemberUiPrefs {
    /// Whether nothing is set: every field left out, every switch off.
    pub fn is_empty(&self) -> bool {
        self.search_order.is_none()
            && self.search_collapsed.is_none()
            && self.sidebar_order.is_none()
            && self.sidebar_collapsed.is_none()
            && self.favorite_models.is_none()
            && !self.hide_settled_outcomes
            && !self.hide_settled_threads
            && !self.hide_settled_discussions
            && !self.show_waiting_section
            && !self.hide_working_section
            && !self.hide_snoozed_threads
            && self.answers_only.is_none()
            && self.appearance.as_ref().is_none_or(AppearancePrefs::is_empty)
    }
}

/// A change to how the app looks to a member. A field left out stays as it
/// was; `null`, or the default said by name, goes back to the default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppearancePrefsPatch {
    /// A preset's id (`pill` the default) or `custom:<id>` of one of `custom_themes`.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub theme: Option<Option<String>>,
    /// An accent's name (`default` the theme's own) or `#RRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub accent: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub ui_font: Option<Option<UiFont>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub reading_font: Option<Option<ReadingFont>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub code_font: Option<Option<CodeFont>>,
    /// Wrap long lines of code (off by default).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub code_wrap: Option<Option<bool>>,
    /// The terminal and code take the theme's colors (the default).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub terminal_sync: Option<Option<bool>>,
    /// The member's own themes, the whole list (at most 16; `[]` clears
    /// them). Dropping the one in use goes back to `pill`.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "set_or_clear")]
    pub custom_themes: Option<Option<Vec<CustomTheme>>>,
}

impl AppearancePrefsPatch {
    /// Whether it changes nothing: every field left out.
    pub fn is_empty(&self) -> bool {
        self.theme.is_none()
            && self.accent.is_none()
            && self.ui_font.is_none()
            && self.reading_font.is_none()
            && self.code_font.is_none()
            && self.code_wrap.is_none()
            && self.terminal_sync.is_none()
            && self.custom_themes.is_none()
    }
}

/// `member.set_ui_prefs`: a patch of the acting member's own UI
/// preferences. A field left out stays as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemberSetUiPrefs {
    /// Search's categories in order, each once; any left out follow in the
    /// default order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_order: Option<Vec<SearchCategory>>,
    /// Categories folded (`true`) or unfolded (`false`): merged into what
    /// is kept, the others as they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_collapsed: Option<BTreeMap<SearchCategory, bool>>,
    /// The sidebar's sections in order, each once; any left out follow in
    /// the default order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_order: Option<Vec<SidebarSection>>,
    /// Sections folded (`true`) or unfolded (`false`): merged into what is
    /// kept, the others as they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_collapsed: Option<BTreeMap<SidebarSection, bool>>,
    /// The starred models, the whole list in order (at most 100; `[]`
    /// clears them). A repeat is kept once.
    ///
    /// Each a `harness` (at most 64 characters) and a `model` (at most 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favorite_models: Option<Vec<FavoriteModel>>,
    /// Hide (`true`) or show (`false`) a project's Settled outcomes in the
    /// sidebar. Search always finds them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_settled_outcomes: Option<bool>,
    /// Hide (`true`) or show (`false`) Home's Settled threads in the
    /// sidebar. Search always finds them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_settled_threads: Option<bool>,
    /// Hide (`true`) or show (`false`) a project's Settled discussions in
    /// the sidebar. Search always finds them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_settled_discussions: Option<bool>,
    /// Show (`true`) or leave out (`false`) the sidebar's Waiting section:
    /// threads waiting in the background on another thread, a tool or a task.
    ///
    /// They fold away from what is ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_waiting_section: Option<bool>,
    /// Hide (`true`) or show (`false`) the sidebar's Working section; hidden,
    /// running threads stay in the main list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_working_section: Option<bool>,
    /// Hide (`true`) or show (`false`) the sidebar's Snoozed section. Search
    /// always finds snoozed threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_snoozed_threads: Option<bool>,
    /// Fold (`true`) or show (`false`) the work of each finished reply in a
    /// thread, its answer always shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers_only: Option<bool>,
    /// How the app looks: theme, accent, fonts, code and the member's own
    /// themes. A patch too: `null` in it goes back to the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<AppearancePrefsPatch>,
}

impl MemberSetUiPrefs {
    /// Whether the patch changes nothing: every field left out.
    pub fn is_empty(&self) -> bool {
        self.search_order.is_none()
            && self.search_collapsed.is_none()
            && self.sidebar_order.is_none()
            && self.sidebar_collapsed.is_none()
            && self.favorite_models.is_none()
            && self.hide_settled_outcomes.is_none()
            && self.hide_settled_threads.is_none()
            && self.hide_settled_discussions.is_none()
            && self.show_waiting_section.is_none()
            && self.hide_working_section.is_none()
            && self.hide_snoozed_threads.is_none()
            && self.answers_only.is_none()
            && self.appearance.as_ref().is_none_or(AppearancePrefsPatch::is_empty)
    }
}

/// An order as it is kept: refused when empty or when it names one twice;
/// whatever it leaves out of `canonical` follows, in `canonical`'s order.
pub fn normalize_order<T: Copy + PartialEq + std::fmt::Debug>(given: &[T], canonical: &[T], what: &str) -> Result<Vec<T>, String> {
    if given.is_empty() {
        return Err(format!("{what} names no entry: give each once, or leave it out"));
    }
    let mut out: Vec<T> = Vec::with_capacity(canonical.len().max(given.len()));
    for item in given {
        if out.contains(item) {
            return Err(format!("{what} names {item:?} twice"));
        }
        out.push(*item);
    }
    for item in canonical {
        if !out.contains(item) {
            out.push(*item);
        }
    }
    Ok(out)
}

/// Folded entries as they are kept: `patch` merged into `held`, every
/// `false` dropped (left out is unfolded); none left, nothing kept.
pub fn merge_collapsed<K: Ord + Copy>(held: Option<&BTreeMap<K, bool>>, patch: &BTreeMap<K, bool>) -> Option<BTreeMap<K, bool>> {
    let mut out: BTreeMap<K, bool> = held.cloned().unwrap_or_default();
    for (key, folded) in patch {
        out.insert(*key, *folded);
    }
    out.retain(|_, folded| *folded);
    (!out.is_empty()).then_some(out)
}

/// The starred models as they are kept: each trimmed, checked, and a
/// repeat dropped, the first kept in place.
pub fn normalize_favorites(given: &[FavoriteModel]) -> Result<Vec<FavoriteModel>, String> {
    if given.len() > FAVORITE_MODELS_MAX {
        return Err(format!("at most {FAVORITE_MODELS_MAX} favorite models"));
    }
    let mut out: Vec<FavoriteModel> = Vec::with_capacity(given.len());
    for fav in given {
        let harness = checked(&fav.harness, "a favorite's `harness`", FAVORITE_HARNESS_MAX)?;
        let model = checked(&fav.model, "a favorite's `model`", FAVORITE_MODEL_MAX)?;
        let fav = FavoriteModel { harness, model };
        if !out.contains(&fav) {
            out.push(fav);
        }
    }
    Ok(out)
}

fn checked(text: &str, what: &str, most: usize) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if text.chars().count() > most {
        return Err(format!("{what} is at most {most} characters"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("{what} holds a control character"));
    }
    Ok(text.to_owned())
}

/// Whether `text` is 1 to `most` of a-z, 0-9 and `-` (and `_`, where a
/// member's own theme is named).
fn is_id(text: &str, most: usize, underscore: bool) -> bool {
    (1..=most).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || (underscore && b == b'_'))
}

/// `#RRGGBB` in upper case, of exactly `#` and six hex digits: the one form
/// a color is taken in, so nothing else ever reaches a stylesheet.
fn hex_color(text: &str) -> Option<String> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_ascii_uppercase())
}

/// A theme as it is kept: none for Pill's own.
fn normalize_theme(given: &str) -> Result<Option<String>, String> {
    let known = match given.strip_prefix(CUSTOM_THEME_PREFIX) {
        Some(id) => is_id(id, THEME_ID_MAX, true),
        None => is_id(given, THEME_ID_MAX, false),
    };
    if !known {
        return Err(format!("`theme` is a preset's id (1 to {THEME_ID_MAX} of a-z, 0-9 and -) or `{CUSTOM_THEME_PREFIX}<id>` of one of `custom_themes`"));
    }
    Ok((given != DEFAULT_THEME).then(|| given.to_owned()))
}

/// An accent as it is kept: none for the theme's own (`default`, or empty).
fn normalize_accent(given: &str) -> Result<Option<String>, String> {
    if given.is_empty() || given == DEFAULT_ACCENT {
        return Ok(None);
    }
    if is_id(given, ACCENT_NAME_MAX, false) {
        return Ok(Some(given.to_owned()));
    }
    hex_color(given).map(Some).ok_or_else(|| format!("`accent` is an accent's name (1 to {ACCENT_NAME_MAX} of a-z, 0-9 and -) or a color, `#RRGGBB`"))
}

/// A member's own themes as they are kept, each checked; none left, none.
fn normalize_custom_themes(given: &[CustomTheme]) -> Result<Option<Vec<CustomTheme>>, String> {
    if given.len() > CUSTOM_THEMES_MAX {
        return Err(format!("at most {CUSTOM_THEMES_MAX} custom themes"));
    }
    let mut out: Vec<CustomTheme> = Vec::with_capacity(given.len());
    for theme in given {
        if !is_id(&theme.id, THEME_ID_MAX, true) {
            return Err(format!("a custom theme's `id` is 1 to {THEME_ID_MAX} of a-z, 0-9, _ and -"));
        }
        let id = theme.id.clone();
        if out.iter().any(|had| had.id == id) {
            return Err(format!("`custom_themes` names `{id}` twice"));
        }
        if theme.base.as_deref().is_some_and(|base| !is_id(base, THEME_ID_MAX, false)) {
            return Err(format!("custom theme `{id}`'s `base` is a preset's id: 1 to {THEME_ID_MAX} of a-z, 0-9 and -"));
        }
        out.push(CustomTheme {
            name: checked(&theme.name, "a custom theme's `name`", CUSTOM_THEME_NAME_MAX)?,
            base: theme.base.clone(),
            dark: normalize_palette(&theme.dark, &id, "dark")?,
            light: normalize_palette(&theme.light, &id, "light")?,
            id,
        });
    }
    Ok((!out.is_empty()).then_some(out))
}

fn normalize_palette(given: &CustomThemePalette, id: &str, side: &str) -> Result<CustomThemePalette, String> {
    let color = |key: &str, text: &str| hex_color(text).ok_or_else(|| format!("custom theme `{id}`'s `{side}.{key}` is no color: give `#RRGGBB`"));
    let maybe = |key: &str, text: &Option<String>| text.as_deref().map(|text| color(key, text)).transpose();
    let syntax = match &given.syntax {
        None => None,
        Some(code) => not_default(CustomSyntaxPalette {
            key: maybe("syntax.key", &code.key)?,
            string: maybe("syntax.string", &code.string)?,
            number: maybe("syntax.number", &code.number)?,
            name: maybe("syntax.name", &code.name)?,
            added: maybe("syntax.added", &code.added)?,
            deleted: maybe("syntax.deleted", &code.deleted)?,
            modified: maybe("syntax.modified", &code.modified)?,
            renamed: maybe("syntax.renamed", &code.renamed)?,
        }),
    };
    Ok(CustomThemePalette {
        ground: color("ground", &given.ground)?,
        panel: color("panel", &given.panel)?,
        control: color("control", &given.control)?,
        text: color("text", &given.text)?,
        text_muted: color("text_muted", &given.text_muted)?,
        float: maybe("float", &given.float)?,
        line: maybe("line", &given.line)?,
        button: maybe("button", &given.button)?,
        on_button: maybe("on_button", &given.on_button)?,
        fault: maybe("fault", &given.fault)?,
        syntax,
    })
}

/// `patch` applied to a kept appearance: what is kept after it (`None` when
/// every field is its default), or why it is refused.
///
/// What it keeps never names a theme that is not there: a `theme` the patch
/// itself names must be one of the themes kept after it, and one kept from
/// before goes back to Pill's own once its theme is gone.
pub fn apply_appearance_patch(held: Option<&AppearancePrefs>, patch: &AppearancePrefsPatch) -> Result<Option<AppearancePrefs>, String> {
    let mut out = held.cloned().unwrap_or_default();
    if let Some(themes) = &patch.custom_themes {
        out.custom_themes = normalize_custom_themes(themes.as_deref().unwrap_or_default())?;
    }
    if let Some(theme) = &patch.theme {
        out.theme = normalize_theme(theme.as_deref().unwrap_or(DEFAULT_THEME))?;
    }
    if out.dangles() {
        if patch.theme.is_some() {
            return Err(format!("`theme` names `{}`, which is not one of `custom_themes`", out.theme.unwrap_or_default()));
        }
        out.theme = None;
    }
    if let Some(accent) = &patch.accent {
        out.accent = normalize_accent(accent.as_deref().unwrap_or(DEFAULT_ACCENT))?;
    }
    if let Some(font) = patch.ui_font {
        out.ui_font = font.and_then(not_default);
    }
    if let Some(font) = patch.reading_font {
        out.reading_font = font.and_then(not_default);
    }
    if let Some(font) = patch.code_font {
        out.code_font = font.and_then(not_default);
    }
    if let Some(wrap) = patch.code_wrap {
        out.code_wrap = wrap.unwrap_or_default();
    }
    if let Some(sync) = patch.terminal_sync {
        out.terminal_sync = sync.filter(|sync| !sync);
    }
    Ok((!out.is_empty()).then_some(out))
}

/// `patch` applied to `held`: what is kept after it, or why it is refused.
/// `None` when nothing is left set.
pub fn apply_patch(held: Option<&MemberUiPrefs>, patch: &MemberSetUiPrefs) -> Result<Option<MemberUiPrefs>, String> {
    let mut out = held.cloned().unwrap_or_default();
    if let Some(order) = &patch.search_order {
        out.search_order = Some(normalize_order(order, &DEFAULT_SEARCH_ORDER, "`search_order`")?);
    }
    if let Some(folded) = &patch.search_collapsed {
        out.search_collapsed = merge_collapsed(out.search_collapsed.as_ref(), folded);
    }
    if let Some(order) = &patch.sidebar_order {
        out.sidebar_order = Some(normalize_order(order, &DEFAULT_SIDEBAR_ORDER, "`sidebar_order`")?);
    }
    if let Some(folded) = &patch.sidebar_collapsed {
        out.sidebar_collapsed = merge_collapsed(out.sidebar_collapsed.as_ref(), folded);
    }
    if let Some(favorites) = &patch.favorite_models {
        out.favorite_models = Some(normalize_favorites(favorites)?);
    }
    if let Some(hide) = patch.hide_settled_outcomes {
        out.hide_settled_outcomes = hide;
    }
    if let Some(hide) = patch.hide_settled_threads {
        out.hide_settled_threads = hide;
    }
    if let Some(hide) = patch.hide_settled_discussions {
        out.hide_settled_discussions = hide;
    }
    if let Some(show) = patch.show_waiting_section {
        out.show_waiting_section = show;
    }
    if let Some(hide) = patch.hide_working_section {
        out.hide_working_section = hide;
    }
    if let Some(hide) = patch.hide_snoozed_threads {
        out.hide_snoozed_threads = hide;
    }
    if let Some(on) = patch.answers_only {
        out.answers_only = on.then_some(true);
    }
    if let Some(appearance) = patch.appearance.as_ref().filter(|patch| !patch.is_empty()) {
        out.appearance = apply_appearance_patch(out.appearance.as_ref(), appearance)?;
    }
    Ok((!out.is_empty()).then_some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_put_outcomes_on_top_and_discussions_first_in_search() {
        assert_eq!(DEFAULT_SIDEBAR_ORDER, [SidebarSection::Outcomes, SidebarSection::Discussions]);
        assert_eq!(serde_json::to_value(DEFAULT_SEARCH_ORDER).unwrap(), json!(["discussions", "threads", "tasks", "outcomes"]));
        assert_eq!(serde_json::to_value(MemberUiPrefs::default()).unwrap(), json!({}));
    }

    #[test]
    fn an_order_is_completed_and_never_empty_nor_repeated() {
        let order = normalize_order(&[SearchCategory::Outcomes], &DEFAULT_SEARCH_ORDER, "o").unwrap();
        assert_eq!(order, [SearchCategory::Outcomes, SearchCategory::Discussions, SearchCategory::Threads, SearchCategory::Tasks]);
        assert!(normalize_order::<SearchCategory>(&[], &DEFAULT_SEARCH_ORDER, "o").is_err());
        assert!(normalize_order(&[SidebarSection::Outcomes, SidebarSection::Outcomes], &DEFAULT_SIDEBAR_ORDER, "o").is_err());
    }

    #[test]
    fn folded_entries_merge_and_unfolded_ones_go() {
        let held = BTreeMap::from([(SearchCategory::Tasks, true)]);
        let merged = merge_collapsed(Some(&held), &BTreeMap::from([(SearchCategory::Threads, true)])).unwrap();
        assert_eq!(merged.len(), 2);
        assert_eq!(merge_collapsed(Some(&merged), &BTreeMap::from([(SearchCategory::Threads, false), (SearchCategory::Tasks, false)])), None);
    }

    /// A row a later release wrote, with a category and a section this
    /// build does not know, reads with them dropped; what a member sends
    /// still refuses them.
    #[test]
    fn kept_prefs_read_values_a_later_release_added_and_drop_them() {
        let kept: MemberUiPrefs = serde_json::from_value(json!({
            "search_order": ["files", "tasks", "files", "tasks"],
            "search_collapsed": { "files": true, "tasks": true, "threads": false },
            "sidebar_order": ["pinned", "discussions"],
            "sidebar_collapsed": { "pinned": true },
            "favorite_models": [{ "harness": "codex", "model": "gpt" }],
            "later_field": { "any": "thing" }
        }))
        .unwrap();
        assert_eq!(kept.search_order, Some(vec![SearchCategory::Tasks]));
        assert_eq!(kept.search_collapsed, Some(BTreeMap::from([(SearchCategory::Tasks, true)])));
        assert_eq!(kept.sidebar_order, Some(vec![SidebarSection::Discussions]));
        assert_eq!(kept.sidebar_collapsed, None, "only an unknown key: no fold");
        assert_eq!(kept.favorite_models.as_ref().map(Vec::len), Some(1));
        // All unknown: no order at all; null and absent read as none.
        let unknown: MemberUiPrefs = serde_json::from_value(json!({ "search_order": ["files"], "sidebar_order": null })).unwrap();
        assert_eq!(unknown, MemberUiPrefs::default());
        // What it writes back is as before.
        assert_eq!(serde_json::to_value(&kept).unwrap()["search_order"], json!(["tasks"]));
        // A member's patch stays strict.
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "search_order": ["files"] })).is_err());
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "search_collapsed": { "files": true } })).is_err());
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "sidebar_order": ["pinned"] })).is_err());
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "sidebar_collapsed": { "pinned": true } })).is_err());
    }

    #[test]
    fn hide_settled_switches_are_off_by_default_and_only_on_is_written() {
        let none = MemberUiPrefs::default();
        assert!(!none.hide_settled_outcomes && !none.hide_settled_threads && !none.hide_settled_discussions);
        assert!(none.is_empty());
        assert_eq!(serde_json::to_value(&none).unwrap(), json!({}));
        let off: MemberUiPrefs = serde_json::from_value(json!({ "hide_settled_outcomes": false, "hide_settled_threads": false, "hide_settled_discussions": false })).unwrap();
        assert_eq!(off, MemberUiPrefs::default());
        assert_eq!(serde_json::to_value(&off).unwrap(), json!({}), "off is never written");
        let on = MemberUiPrefs { hide_settled_threads: true, ..Default::default() };
        assert!(!on.is_empty());
        assert_eq!(serde_json::to_value(&on).unwrap(), json!({ "hide_settled_threads": true }));
        let back: MemberUiPrefs = serde_json::from_value(serde_json::to_value(&on).unwrap()).unwrap();
        assert_eq!(back, on);
    }

    /// A kept switch reads `true` only when it is `true`: `null`, a string,
    /// a number or a shape a later release wrote all read as off, and the
    /// rest of the prefs still read.
    #[test]
    fn kept_hide_settled_switches_read_anything_and_never_fail() {
        for odd in [json!(null), json!("yes"), json!(1), json!({ "mode": "later" }), json!([true])] {
            let kept: MemberUiPrefs = serde_json::from_value(json!({
                "hide_settled_outcomes": odd.clone(),
                "hide_settled_threads": odd.clone(),
                "hide_settled_discussions": odd.clone(),
                "sidebar_order": ["discussions"]
            }))
            .unwrap_or_else(|e| panic!("{odd}: {e}"));
            assert!(!kept.hide_settled_outcomes && !kept.hide_settled_threads && !kept.hide_settled_discussions, "{odd}");
            assert_eq!(kept.sidebar_order, Some(vec![SidebarSection::Discussions]), "{odd}");
        }
        let all: MemberUiPrefs = serde_json::from_value(json!({ "hide_settled_outcomes": true, "hide_settled_threads": true, "hide_settled_discussions": true })).unwrap();
        assert!(all.hide_settled_outcomes && all.hide_settled_threads && all.hide_settled_discussions);
    }

    #[test]
    fn a_hide_settled_patch_is_strict_sets_one_switch_and_clears_to_none() {
        for bad in [json!("true"), json!(1), json!({})] {
            for field in ["hide_settled_outcomes", "hide_settled_threads", "hide_settled_discussions"] {
                assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ field: bad.clone() })).is_err(), "{field}: {bad}");
            }
        }
        // `null` is left out, as for every other field of the patch.
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "hide_settled_threads": null })).unwrap().is_empty());
        let patch: MemberSetUiPrefs = serde_json::from_value(json!({ "hide_settled_outcomes": true })).unwrap();
        assert!(!patch.is_empty());
        let held = MemberUiPrefs { sidebar_order: Some(vec![SidebarSection::Discussions, SidebarSection::Outcomes]), hide_settled_threads: true, ..Default::default() };
        let kept = apply_patch(Some(&held), &patch).unwrap().unwrap();
        assert!(kept.hide_settled_outcomes);
        assert!(kept.hide_settled_threads, "left out, kept");
        assert!(!kept.hide_settled_discussions);
        assert_eq!(kept.sidebar_order, held.sidebar_order, "left out, kept");
        // Again: the same.
        assert_eq!(apply_patch(Some(&kept), &patch).unwrap().as_ref(), Some(&kept));
        // The last switch off, nothing else set: no prefs at all.
        let only = MemberUiPrefs { hide_settled_discussions: true, ..Default::default() };
        let off = MemberSetUiPrefs { hide_settled_discussions: Some(false), ..Default::default() };
        assert_eq!(apply_patch(Some(&only), &off).unwrap(), None);
        assert_eq!(apply_patch(None, &off).unwrap(), None);
    }

    const SECTION_SWITCHES: [&str; 3] = ["show_waiting_section", "hide_working_section", "hide_snoozed_threads"];

    /// The sidebar's section switches are off by default (Working and
    /// Snoozed shown, Waiting not), only `true` is written, and a kept one
    /// reads anything a later release wrote without failing the row.
    #[test]
    fn sidebar_section_switches_are_off_by_default_tolerant_on_read_and_only_on_is_written() {
        let none = MemberUiPrefs::default();
        assert!(!none.show_waiting_section && !none.hide_working_section && !none.hide_snoozed_threads);
        let off: MemberUiPrefs = serde_json::from_value(json!({ "show_waiting_section": false, "hide_working_section": false, "hide_snoozed_threads": false })).unwrap();
        assert_eq!(off, MemberUiPrefs::default());
        assert_eq!(serde_json::to_value(&off).unwrap(), json!({}), "off is never written");
        for field in SECTION_SWITCHES {
            let on: MemberUiPrefs = serde_json::from_value(json!({ field: true })).unwrap();
            assert!(!on.is_empty(), "{field}");
            assert_eq!(serde_json::to_value(&on).unwrap(), json!({ field: true }), "{field}");
        }
        for odd in [json!(null), json!("yes"), json!(1), json!({ "mode": "later" }), json!([true])] {
            let kept: MemberUiPrefs = serde_json::from_value(json!({
                "show_waiting_section": odd.clone(),
                "hide_working_section": odd.clone(),
                "hide_snoozed_threads": odd.clone(),
                "hide_settled_threads": true
            }))
            .unwrap_or_else(|e| panic!("{odd}: {e}"));
            assert!(!kept.show_waiting_section && !kept.hide_working_section && !kept.hide_snoozed_threads, "{odd}");
            assert!(kept.hide_settled_threads, "{odd}");
        }
    }

    #[test]
    fn a_sidebar_section_patch_is_strict_sets_one_switch_and_clears_to_none() {
        for bad in [json!("true"), json!(1), json!({})] {
            for field in SECTION_SWITCHES {
                assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ field: bad.clone() })).is_err(), "{field}: {bad}");
            }
        }
        for field in SECTION_SWITCHES {
            assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ field: null })).unwrap().is_empty(), "{field}");
            assert!(!serde_json::from_value::<MemberSetUiPrefs>(json!({ field: false })).unwrap().is_empty(), "{field}");
        }
        let held = MemberUiPrefs { hide_settled_threads: true, hide_snoozed_threads: true, ..Default::default() };
        let patch = MemberSetUiPrefs { show_waiting_section: Some(true), hide_working_section: Some(true), ..Default::default() };
        let kept = apply_patch(Some(&held), &patch).unwrap().unwrap();
        assert!(kept.show_waiting_section && kept.hide_working_section);
        assert!(kept.hide_snoozed_threads && kept.hide_settled_threads, "left out, kept");
        assert_eq!(apply_patch(Some(&kept), &patch).unwrap().as_ref(), Some(&kept), "again: the same");
        let off = MemberSetUiPrefs { show_waiting_section: Some(false), hide_working_section: Some(false), hide_snoozed_threads: Some(false), hide_settled_threads: Some(false), ..Default::default() };
        assert_eq!(apply_patch(Some(&kept), &off).unwrap(), None, "the last switch off: no prefs");
    }

    /// Answers only is none until chosen: on is written, off goes back to
    /// none, and a kept one reads anything a later release wrote.
    #[test]
    fn answers_only_is_kept_only_when_on_and_reads_anything() {
        assert_eq!(MemberUiPrefs::default().answers_only, None);
        let on: MemberUiPrefs = serde_json::from_value(json!({ "answers_only": true })).unwrap();
        assert_eq!(on.answers_only, Some(true));
        assert!(!on.is_empty());
        assert_eq!(serde_json::to_value(&on).unwrap(), json!({ "answers_only": true }));
        for odd in [json!(false), json!(null), json!("yes"), json!(1), json!({ "mode": "later" }), json!([true])] {
            let kept: MemberUiPrefs = serde_json::from_value(json!({ "answers_only": odd.clone(), "hide_settled_threads": true })).unwrap_or_else(|e| panic!("{odd}: {e}"));
            assert_eq!(kept.answers_only, None, "{odd}");
            assert!(kept.hide_settled_threads, "{odd}: the rest still reads");
            assert_eq!(serde_json::to_value(&kept).unwrap(), json!({ "hide_settled_threads": true }), "{odd}: never written back");
        }
        // A row from before it reads as it did.
        let before: MemberUiPrefs = serde_json::from_value(json!({ "hide_snoozed_threads": true })).unwrap();
        assert_eq!(before, MemberUiPrefs { hide_snoozed_threads: true, ..Default::default() });
    }

    #[test]
    fn an_answers_only_patch_is_strict_leaves_the_rest_and_clears_to_none() {
        for bad in [json!("true"), json!(1), json!({})] {
            assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "answers_only": bad.clone() })).is_err(), "{bad}");
        }
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "answers_only": null })).unwrap().is_empty());
        let on: MemberSetUiPrefs = serde_json::from_value(json!({ "answers_only": true })).unwrap();
        let off: MemberSetUiPrefs = serde_json::from_value(json!({ "answers_only": false })).unwrap();
        assert!(!on.is_empty() && !off.is_empty());
        let held = MemberUiPrefs { hide_settled_threads: true, ..Default::default() };
        let kept = apply_patch(Some(&held), &on).unwrap().unwrap();
        assert_eq!(kept, MemberUiPrefs { hide_settled_threads: true, answers_only: Some(true), ..Default::default() });
        assert_eq!(apply_patch(Some(&kept), &on).unwrap().as_ref(), Some(&kept), "again: the same");
        let other = MemberSetUiPrefs { hide_snoozed_threads: Some(true), ..Default::default() };
        assert_eq!(apply_patch(Some(&kept), &other).unwrap().unwrap().answers_only, Some(true), "left out, kept");
        assert_eq!(apply_patch(Some(&kept), &off).unwrap(), Some(held));
        assert_eq!(apply_patch(None, &off).unwrap(), None, "off with nothing kept: still nothing");
    }

    #[test]
    fn favorites_are_trimmed_checked_and_kept_once() {
        let fav = |h: &str, m: &str| FavoriteModel { harness: h.into(), model: m.into() };
        let kept = normalize_favorites(&[fav(" codex ", "gpt:6/x"), fav("codex", "gpt:6/x"), fav("claude-code", "opus")]).unwrap();
        assert_eq!(kept, [fav("codex", "gpt:6/x"), fav("claude-code", "opus")]);
        assert!(normalize_favorites(&[fav("", "m")]).is_err());
        assert!(normalize_favorites(&[fav("h", "a\u{7}b")]).is_err());
        assert!(normalize_favorites(&[fav(&"h".repeat(65), "m")]).is_err());
        assert!(normalize_favorites(&[fav("h", &"m".repeat(201))]).is_err());
        assert!(normalize_favorites(&vec![fav("h", "m"); 101]).is_err());
    }

    /// Every case the app's own copy of these rules is held to too
    /// (`client/sync/test/predict.test.ts`): what a patch leaves of what was
    /// kept, or that it is refused, read as a member sends it.
    #[test]
    fn an_appearance_is_kept_cleared_and_refused_as_the_shared_cases_say() {
        #[derive(Deserialize)]
        struct Case {
            name: String,
            held: Option<serde_json::Value>,
            patch: serde_json::Value,
            kept: serde_json::Value,
        }
        let cases: Vec<Case> = serde_json::from_str(include_str!("appearance_cases.json")).unwrap();
        assert!(cases.len() > 70, "{}", cases.len());
        for case in cases {
            let name = case.name;
            let held: Option<MemberUiPrefs> = case.held.map(|held| serde_json::from_value(held).unwrap_or_else(|e| panic!("{name}: a kept row always reads: {e}")));
            let kept = serde_json::from_value::<MemberSetUiPrefs>(case.patch).map_err(|e| e.to_string()).and_then(|patch| apply_patch(held.as_ref(), &patch));
            if case.kept == "refused" {
                assert!(kept.is_err(), "{name}: {kept:?}");
                continue;
            }
            let kept = kept.unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(serde_json::to_value(&kept).unwrap(), case.kept, "{name}");
            // What is kept reads back as itself.
            let back: Option<MemberUiPrefs> = serde_json::from_value(case.kept).unwrap();
            assert_eq!(back, kept, "{name}");
        }
    }

    /// The order the app's copy writes the fields in too, so a change it
    /// drew ahead is told from the hub's row by its text.
    #[test]
    fn an_appearance_is_written_in_its_fields_order() {
        let dark = CustomThemePalette { ground: "#000001".into(), panel: "#000002".into(), control: "#000003".into(), text: "#000004".into(), text_muted: "#000005".into(), ..Default::default() };
        let light = CustomThemePalette {
            float: Some("#000006".into()),
            line: Some("#000007".into()),
            button: Some("#000008".into()),
            on_button: Some("#000009".into()),
            fault: Some("#00000A".into()),
            syntax: Some(CustomSyntaxPalette {
                key: Some("#000010".into()),
                string: Some("#000011".into()),
                number: Some("#000012".into()),
                name: Some("#000013".into()),
                added: Some("#000014".into()),
                deleted: Some("#000015".into()),
                modified: Some("#000016".into()),
                renamed: Some("#000017".into()),
            }),
            ..dark.clone()
        };
        let prefs = MemberUiPrefs {
            hide_snoozed_threads: true,
            appearance: Some(AppearancePrefs {
                theme: Some("custom:a".into()),
                accent: Some("moss".into()),
                ui_font: Some(UiFont::Inter),
                reading_font: Some(ReadingFont::Newsreader),
                code_font: Some(CodeFont::FiraCode),
                code_wrap: true,
                terminal_sync: Some(false),
                custom_themes: Some(vec![CustomTheme { id: "a".into(), name: "A".into(), base: Some("nord".into()), dark, light }]),
            }),
            ..Default::default()
        };
        let core = r##""ground":"#000001","panel":"#000002","control":"#000003","text":"#000004","text_muted":"#000005""##;
        let more = r##""float":"#000006","line":"#000007","button":"#000008","on_button":"#000009","fault":"#00000A","syntax":{"key":"#000010","string":"#000011","number":"#000012","name":"#000013","added":"#000014","deleted":"#000015","modified":"#000016","renamed":"#000017"}"##;
        let said = format!(
            r#"{{"hide_snoozed_threads":true,"appearance":{{"theme":"custom:a","accent":"moss","ui_font":"inter","reading_font":"newsreader","code_font":"fira_code","code_wrap":true,"terminal_sync":false,"custom_themes":[{{"id":"a","name":"A","base":"nord","dark":{{{core}}},"light":{{{core},{more}}}}}]}}}}"#
        );
        assert_eq!(serde_json::to_string(&prefs).unwrap(), said);
        assert_eq!(serde_json::from_str::<MemberUiPrefs>(&said).unwrap(), prefs);
    }

    /// A patch tells a field left out from one that is `null`, and is sent
    /// on as it came.
    #[test]
    fn an_appearance_patch_tells_null_from_left_out() {
        let none: MemberSetUiPrefs = serde_json::from_value(json!({ "appearance": {} })).unwrap();
        assert!(none.is_empty(), "every field left out: nothing given");
        assert!(serde_json::from_value::<MemberSetUiPrefs>(json!({ "appearance": null })).unwrap().is_empty());
        for field in ["theme", "accent", "ui_font", "reading_font", "code_font", "code_wrap", "terminal_sync", "custom_themes"] {
            let sent = json!({ "appearance": { field: null } });
            let patch: MemberSetUiPrefs = serde_json::from_value(sent.clone()).unwrap();
            assert!(!patch.is_empty(), "{field}: null is a change");
            assert_eq!(serde_json::to_value(&patch).unwrap(), sent, "{field}");
        }
        assert!(MemberUiPrefs { appearance: Some(AppearancePrefs::default()), ..Default::default() }.is_empty());
        assert_eq!(apply_patch(Some(&MemberUiPrefs { hide_settled_threads: true, ..Default::default() }), &none).unwrap().unwrap().appearance, None);
    }

    /// Every word of a font is one the app knows by the same name, the
    /// default first.
    #[test]
    fn every_font_is_said_by_its_name() {
        let ui = [UiFont::InstrumentSans, UiFont::System, UiFont::Inter, UiFont::Atkinson];
        assert_eq!(serde_json::to_value(ui).unwrap(), json!(["instrument_sans", "system", "inter", "atkinson"]));
        let reading = [ReadingFont::Same, ReadingFont::InstrumentSans, ReadingFont::System, ReadingFont::Inter, ReadingFont::Newsreader, ReadingFont::Atkinson];
        assert_eq!(serde_json::to_value(reading).unwrap(), json!(["same", "instrument_sans", "system", "inter", "newsreader", "atkinson"]));
        let code = [CodeFont::JetBrainsMono, CodeFont::SystemMono, CodeFont::IbmPlexMono, CodeFont::FiraCode];
        assert_eq!(serde_json::to_value(code).unwrap(), json!(["jetbrains_mono", "system_mono", "ibm_plex_mono", "fira_code"]));
        assert_eq!((ui[0], reading[0], code[0]), Default::default());
    }

    /// A refusal says which theme and which color, so whoever sent it (an
    /// importer, a thread) can mend it.
    #[test]
    fn a_refused_theme_says_what_is_wrong_and_where() {
        let theme = |edit: fn(&mut CustomTheme)| {
            let side = CustomThemePalette { ground: "#000000".into(), panel: "#000000".into(), control: "#000000".into(), text: "#FFFFFF".into(), text_muted: "#FFFFFF".into(), ..Default::default() };
            let mut theme = CustomTheme { id: "mine".into(), name: "Mine".into(), base: None, dark: side.clone(), light: side };
            edit(&mut theme);
            apply_appearance_patch(None, &AppearancePrefsPatch { custom_themes: Some(Some(vec![theme])), ..Default::default() })
        };
        assert!(theme(|_| {}).is_ok());
        let said = theme(|t| t.light.syntax = Some(CustomSyntaxPalette { added: Some("green".into()), ..Default::default() })).unwrap_err();
        assert_eq!(said, "custom theme `mine`'s `light.syntax.added` is no color: give `#RRGGBB`");
        let gone = AppearancePrefsPatch { theme: Some(Some("custom:gone".into())), ..Default::default() };
        assert_eq!(apply_appearance_patch(None, &gone).unwrap_err(), "`theme` names `custom:gone`, which is not one of `custom_themes`");
    }

    /// What a member may send is in the command's schema, down to a
    /// theme's colors; only what every theme needs is required.
    #[test]
    fn the_schema_says_the_whole_appearance() {
        let schema = serde_json::to_value(schemars::schema_for!(MemberSetUiPrefs)).unwrap();
        let defs = &schema["$defs"];
        let keys = |of: &str| defs[of]["properties"].as_object().unwrap_or_else(|| panic!("{of}: {schema}")).keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys("AppearancePrefsPatch"), ["accent", "code_font", "code_wrap", "custom_themes", "reading_font", "terminal_sync", "theme", "ui_font"].map(String::from));
        assert!(defs["AppearancePrefsPatch"].get("required").is_none());
        assert_eq!(defs["CustomThemePalette"]["required"], json!(["ground", "panel", "control", "text", "text_muted"]));
        assert_eq!(defs["CustomTheme"]["required"], json!(["id", "name", "dark", "light"]));
        assert_eq!(keys("CustomSyntaxPalette").len(), 8);
        let (kept, open) = crate::reads::schema_keys::<AppearancePrefs>();
        assert_eq!((kept.len(), open), (8, false));
        assert!(serde_json::to_value(schemars::schema_for!(AppearancePrefs)).unwrap().get("required").is_none(), "every field may be left out");
    }
}
