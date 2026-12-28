//! What models.dev's public catalog says of a model, for API providers
//! that list bare ids, and the search of it (`models.search`).
//!
//! An API provider's own list often says nothing but ids. What each model
//! holds and can do is then filled in from models.dev ([`Index::fill`]):
//! only what the provider left unsaid, never over its word, and never over
//! a member's (`pill_proto::catalog::Catalog::merge` keeps that). Unknown
//! stays unknown.
//!
//! The catalog is read whole, some 7 MB, and let go at once: an [`Index`]
//! keeps each model's id, name, context and flags alone, for
//! [`super::quota::discover::MODELS_DEV_FOR`]. A read sends no token, no
//! account and no user agent, and nothing typed in a search leaves the hub:
//! [`Index::search`] looks in the copy kept.
//!
//! All of it waits for [`FEATURE`]: a hub that does not say it reads
//! nothing here.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use pill_proto::reads::ModelsSearchArgs;
use pill_proto::usage::normalise_model;
use pill_proto::{FoundModel, Millis};
use serde::de::IgnoredAny;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::quota::discover::{models_dev_answer, MODELS_DEV_FOR};

/// The product feature it all waits for (`pill_proto::features`).
pub const FEATURE: &str = pill_proto::reads::MODELS_SEARCH_FEATURE;
/// How long a failed read is answered as it was before another is made.
const AGAIN_AFTER: Duration = Duration::from_secs(15);

/// A maker's own provider at models.dev, the first words its models' names
/// begin with, and what a router's `vendor/model` calls it.
const MAKERS: &[(&str, &[&str], &[&str])] = &[
    ("anthropic", &["claude"], &["anthropic"]),
    ("openai", &["gpt", "chatgpt", "codex", "o1", "o3", "o4"], &["openai"]),
    ("google", &["gemini", "gemma"], &["google"]),
    ("meta", &["muse", "llama"], &["meta", "meta-llama"]),
    ("xai", &["grok"], &["xai", "x-ai"]),
    ("deepseek", &["deepseek"], &["deepseek", "deepseek-ai"]),
    ("moonshotai", &["kimi"], &["moonshotai", "moonshot"]),
    ("zai", &["glm"], &["zai", "z-ai", "zai-org"]),
    ("alibaba", &["qwen", "qwq"], &["alibaba", "qwen"]),
    ("mistral", &["mistral", "ministral", "magistral", "codestral", "devstral", "pixtral"], &["mistral", "mistralai"]),
    ("minimax", &["minimax"], &["minimax", "minimaxai"]),
    ("cohere", &["command"], &["cohere"]),
];

/// The maker's own provider at models.dev for a model's id, where known.
fn maker_of(id: &str) -> Option<&'static str> {
    let lower = id.trim().to_ascii_lowercase();
    if let Some((path, _)) = lower.rsplit_once('/') {
        let vendor = path.rsplit('/').next().unwrap_or(path);
        if let Some((maker, ..)) = MAKERS.iter().find(|(_, _, vendors)| vendors.contains(&vendor)) {
            return Some(maker);
        }
    }
    let bare = lower.rsplit('/').next().unwrap_or(&lower);
    // Its first word, a version run into it let go of (`qwen3-max`).
    let word = bare.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default();
    let stem = word.trim_end_matches(|c: char| c.is_ascii_digit());
    MAKERS.iter().find(|(_, words, _)| words.contains(&word) || words.contains(&stem)).map(|(maker, ..)| *maker)
}

/// One provider's entry for a model, as models.dev has it.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    provider: Arc<str>,
    id: String,
    says: Says,
}

/// What an entry, or several together, say of a model. None: not said.
#[derive(Clone, Debug, Default, PartialEq)]
struct Says {
    name: Option<String>,
    context: Option<u64>,
    output: Option<u64>,
    tools: Option<bool>,
    reasoning: Option<bool>,
    vision: Option<bool>,
    pdf: Option<bool>,
    audio: Option<bool>,
    video: Option<bool>,
}

/// The one value every entry that gives one gives; none where two differ.
fn agreed<T: PartialEq + Clone>(entries: &[&Entry], of: impl Fn(&Says) -> &Option<T>) -> Option<T> {
    let mut said = entries.iter().filter_map(|e| of(&e.says).as_ref());
    let first = said.next()?;
    said.all(|v| v == first).then(|| first.clone())
}

impl Says {
    /// What `entries`, all of one model, say of it: its maker's own entry
    /// where it is among them, else what they agree on.
    fn of(entries: &[&Entry]) -> Says {
        if let Some(own) = entries.iter().find(|e| maker_of(&e.id) == Some(&*e.provider)) {
            return own.says.clone();
        }
        Says {
            name: agreed(entries, |s| &s.name),
            context: agreed(entries, |s| &s.context),
            output: agreed(entries, |s| &s.output),
            tools: agreed(entries, |s| &s.tools),
            reasoning: agreed(entries, |s| &s.reasoning),
            vision: agreed(entries, |s| &s.vision),
            pdf: agreed(entries, |s| &s.pdf),
            audio: agreed(entries, |s| &s.audio),
            video: agreed(entries, |s| &s.video),
        }
    }
}

/// One part of the answer, where it is shaped as models.dev's are; what is
/// not is passed over, and costs no other part.
#[derive(Deserialize)]
#[serde(untagged)]
enum Part<T> {
    Read(T),
    Odd(IgnoredAny),
}

/// Held flat in each shape below, so that it is read from an object alone: a
/// struct is else read from a list too, its fields by their places.
#[derive(Deserialize)]
struct Object {}

/// models.dev's answer, as far as it is read: every other field is passed
/// over without being kept.
#[derive(Deserialize)]
struct ProviderIn {
    #[serde(flatten)]
    _object: Object,
    #[serde(default)]
    models: BTreeMap<String, Part<ModelIn>>,
}

#[derive(Deserialize)]
struct ModelIn {
    #[serde(flatten)]
    _object: Object,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tool_call: Option<bool>,
    #[serde(default)]
    reasoning: Option<bool>,
    #[serde(default)]
    attachment: Option<bool>,
    #[serde(default)]
    modalities: Option<ModalitiesIn>,
    #[serde(default)]
    limit: Option<LimitIn>,
}

#[derive(Deserialize)]
struct ModalitiesIn {
    #[serde(flatten)]
    _object: Object,
    #[serde(default)]
    input: Vec<String>,
}

#[derive(Deserialize)]
struct LimitIn {
    #[serde(flatten)]
    _object: Object,
    #[serde(default)]
    context: Option<f64>,
    #[serde(default)]
    output: Option<f64>,
}

/// A limit as a count of tokens: models.dev writes 0 for one not known.
fn tokens(limit: Option<f64>) -> Option<u64> {
    limit.filter(|n| *n >= 1.0 && *n <= pill_proto::catalog::CONTEXT_WINDOW_MOST as f64).map(|n| n as u64)
}

impl ModelIn {
    fn says(self) -> Says {
        let input = self.modalities.map(|m| m.input).unwrap_or_default();
        let media = pill_proto::catalog::media_said(input.iter().map(String::as_str), false);
        // `attachment` says a file is taken, not that a picture is: it
        // counts only where the inputs are not listed and it says none is.
        let vision = if input.is_empty() { self.attachment.filter(|takes| !takes) } else { Some(input.iter().any(|m| m.trim().eq_ignore_ascii_case("image"))) };
        let (context, output) = self.limit.map_or((None, None), |l| (l.context, l.output));
        Says {
            name: self.name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()),
            context: tokens(context),
            output: tokens(output),
            tools: self.tool_call,
            reasoning: self.reasoning,
            vision,
            pdf: media.pdf,
            audio: media.audio,
            video: media.video,
        }
    }
}

/// models.dev's catalog, cut to what is asked of it.
#[derive(Debug, Default)]
pub struct Index {
    entries: Vec<Entry>,
    /// Entries by their exact id, and by their name brought to one form
    /// ([`normalise_model`]).
    by_id: HashMap<String, Vec<u32>>,
    by_name: HashMap<String, Vec<u32>>,
}

impl Index {
    /// The catalog's bytes, read and cut. An entry not shaped as
    /// models.dev's are is left out, nothing of it guessed, and the rest
    /// stand; an answer with none that are is an error, so it never takes a
    /// good one's place.
    pub fn read(bytes: &[u8]) -> Result<Index, String> {
        let no_catalog = || "models.dev answered with no catalog".to_owned();
        let whole: BTreeMap<String, Part<ProviderIn>> = serde_json::from_slice(bytes).map_err(|_| no_catalog())?;
        let mut index = Index::default();
        for (provider, of) in whole {
            let Part::Read(of) = of else { continue };
            let provider: Arc<str> = provider.into();
            for (key, model) in of.models {
                let Part::Read(model) = model else { continue };
                let id = model.id.as_deref().map(str::trim).filter(|id| !id.is_empty()).unwrap_or(&key).to_owned();
                if pill_proto::api::check_model_id(&id).is_err() {
                    continue;
                }
                let at = index.entries.len() as u32;
                index.by_id.entry(id.clone()).or_default().push(at);
                index.by_name.entry(normalise_model(&id)).or_default().push(at);
                index.entries.push(Entry { provider: provider.clone(), id, says: model.says() });
            }
        }
        if index.entries.is_empty() {
            return Err(no_catalog());
        }
        Ok(index)
    }

    fn at(&self, places: &[u32]) -> Vec<&Entry> {
        places.iter().map(|at| &self.entries[*at as usize]).collect()
    }

    /// What a model's own maker says of it, where models.dev has the maker's
    /// entry: under the id's last part (`vendor/model` is a router's way to
    /// write it), as written first, else its name in one form.
    fn makers(&self, id: &str) -> Option<&Entry> {
        let maker = maker_of(id)?;
        let bare = id.trim().rsplit('/').next().unwrap_or_default();
        let own: Vec<&Entry> = self.at(self.by_name.get(&normalise_model(bare))?).into_iter().filter(|e| *e.provider == *maker).collect();
        own.iter().find(|e| e.id.eq_ignore_ascii_case(bare)).or_else(|| own.first()).copied()
    }

    /// What is known of the model a provider lists as `id`: its maker's
    /// word, whatever routers say of the id as written; else by that exact
    /// id, else by its name in one form.
    fn known(&self, id: &str) -> Option<Says> {
        if let Some(own) = self.makers(id) {
            return Some(own.says.clone());
        }
        let places = self.by_id.get(id.trim()).or_else(|| self.by_name.get(&normalise_model(id)))?;
        Some(Says::of(&self.at(places)))
    }

    /// Fills in what a provider's list left unsaid of each model it found.
    ///
    /// The most output is filled only where it leaves room in the context
    /// window for what is asked: never one as large as the window, nor one
    /// said of a larger window than the provider gives. Left unknown, a
    /// harness keeps its own guard for a small window.
    pub fn fill(&self, found: &mut [FoundModel]) {
        for f in found {
            let id = if f.id.trim().is_empty() { f.name.clone() } else { f.id.clone() };
            let Some(known) = self.known(&id) else { continue };
            f.display_name = f.display_name.take().or(known.name);
            let smaller = matches!((f.context_window, known.context), (Some(here), Some(there)) if here < there);
            f.context_window = f.context_window.or(known.context);
            let output = known.output.filter(|most| !smaller && f.context_window.is_none_or(|window| *most < window));
            f.max_output_tokens = f.max_output_tokens.or(output);
            f.supports_tools = f.supports_tools.or(known.tools);
            f.supports_reasoning = f.supports_reasoning.or(known.reasoning);
            f.supports_vision = f.supports_vision.or(known.vision);
            f.supports_pdf = f.supports_pdf.or(known.pdf);
            f.supports_audio = f.supports_audio.or(known.audio);
            f.supports_video = f.supports_video.or(known.video);
        }
    }

    /// The models every word of `q` is in, by id or name, each id once:
    /// the id itself first, then those that begin with it, a maker's own
    /// before a router's name for it, shorter ids first.
    pub fn search(&self, q: &str, limit: usize) -> (Vec<Value>, usize) {
        let q = q.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return (Vec::new(), 0);
        }
        let mut hits: Vec<(u8, bool, usize, &str, &Vec<u32>)> = self
            .by_id
            .iter()
            .filter_map(|(id, places)| {
                let lower = id.to_lowercase();
                let named = |word: &str| places.iter().any(|at| self.entries[*at as usize].says.name.as_ref().is_some_and(|n| n.to_lowercase().contains(word)));
                if !words.iter().all(|w| lower.contains(w) || named(w)) {
                    return None;
                }
                let bare = lower.rsplit('/').next().unwrap_or(&lower);
                let rank = match () {
                    _ if lower == q => 0,
                    _ if bare == q => 1,
                    _ if lower.starts_with(&q) || bare.starts_with(&q) => 2,
                    _ => 3,
                };
                let own = self.at(places).iter().any(|e| maker_of(id) == Some(&*e.provider));
                Some((rank, !own, id.len(), id.as_str(), places))
            })
            .collect();
        hits.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
        let total = hits.len();
        let models = hits
            .into_iter()
            .take(limit)
            .map(|(_, _, _, id, places)| {
                let says = self.known(id).unwrap_or_else(|| Says::of(&self.at(places)));
                let mut row = json!({ "id": id });
                let fields = [
                    ("name", says.name.map(Value::from)),
                    ("context_window", says.context.map(Value::from)),
                    ("supports_tools", says.tools.map(Value::from)),
                    ("supports_reasoning", says.reasoning.map(Value::from)),
                    ("supports_vision", says.vision.map(Value::from)),
                ];
                for (key, value) in fields {
                    if let Some(value) = value {
                        row[key] = value;
                    }
                }
                row
            })
            .collect();
        (models, total)
    }
}

/// What was read of one address: the last index that was good, whatever its
/// age, and how the last try went.
struct Kept {
    url: String,
    /// When it was last tried, by the hub's clock.
    tried: Millis,
    /// Why the last try failed; None: it did not.
    failed: Option<String>,
    index: Option<Arc<Index>>,
}

impl Kept {
    /// Whether it is not yet time to read again: [`MODELS_DEV_FOR`] after a
    /// good read, [`AGAIN_AFTER`] a failed one. A clock set back is time.
    fn current(&self, now: Millis) -> bool {
        let good_for = if self.failed.is_none() { MODELS_DEV_FOR } else { AGAIN_AFTER };
        (0..good_for.as_millis() as Millis).contains(&(now - self.tried))
    }

    /// The good index, else why there is none.
    fn answer(&self) -> Result<Arc<Index>, String> {
        self.index.clone().ok_or_else(|| self.failed.clone().unwrap_or_else(|| "models.dev was not read".into()))
    }
}

/// models.dev as this hub keeps it: one index at a time, read when asked
/// for and at most every [`MODELS_DEV_FOR`]. A good one is let go only for a
/// newer good one: models.dev down costs nothing already known.
#[derive(Default)]
pub struct ModelsDev {
    client: OnceLock<Result<crate::decisions::Https, String>>,
    kept: Mutex<Option<Kept>>,
    /// Held through a read, so those who ask meanwhile wait for the one.
    reading: tokio::sync::Mutex<()>,
}

impl ModelsDev {
    fn with<T>(&self, url: &str, of: impl FnOnce(&Kept) -> T) -> Option<T> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.as_ref().filter(|k| k.url == url).map(of)
    }

    /// The last good index, however old, and whether it is current: one that
    /// is not is used all the same, and read again behind
    /// ([`Self::index`]). Nothing is read here.
    pub fn ready(&self, url: &str, now: Millis) -> Option<(Arc<Index>, bool)> {
        self.with(url, |kept| kept.index.clone().map(|index| (index, kept.current(now))))?
    }

    /// The index of the catalog at `url`: the one kept while it is current,
    /// else read now. A read that fails gives the last good one, where there
    /// is one.
    pub async fn index(&self, trusted: &[std::path::PathBuf], url: &str, now: Millis) -> Result<Arc<Index>, String> {
        let current = || self.with(url, |kept| kept.current(now).then(|| kept.answer())).flatten();
        if let Some(answer) = current() {
            return answer;
        }
        let _one = self.reading.lock().await;
        if let Some(answer) = current() {
            return answer;
        }
        let read = self.read(trusted, url).await.map(Arc::new);
        let before = self.ready(url, now).map(|(index, _)| index);
        let kept = match read {
            Ok(index) => Kept { url: url.to_owned(), tried: now, failed: None, index: Some(index) },
            Err(why) => Kept { url: url.to_owned(), tried: now, failed: Some(why), index: before },
        };
        let answer = kept.answer();
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) = Some(kept);
        answer
    }

    async fn read(&self, trusted: &[std::path::PathBuf], url: &str) -> Result<Index, String> {
        let client = match self.client.get() {
            Some(client) => client,
            None => {
                let trusted = trusted.to_vec();
                let made = tokio::task::spawn_blocking(move || crate::decisions::https(&trusted)).await.unwrap_or_else(|err| Err(err.to_string()));
                let _ = self.client.set(made);
                self.client.get().expect("set just now")
            }
        };
        let client = client.as_ref().map_err(Clone::clone)?;
        // No user agent: the hub asks for itself, not as any harness.
        let answer = models_dev_answer(client, url, None).await?;
        tokio::task::spawn_blocking(move || Index::read(&answer)).await.map_err(|err| err.to_string())?
    }
}

/// Answers `models.search`: `models` (each `{ id, name?, context_window?,
/// supports_tools?, supports_reasoning?, supports_vision? }`, what is not
/// known left out) and `total`, how many there are.
pub async fn search(way: &crate::way_in::WayIn, args: Value) -> Result<Value, String> {
    if !way.offers_feature(FEATURE) {
        return Err("searching models.dev is not on this hub yet".into());
    }
    let args: ModelsSearchArgs = serde_json::from_value(args).map_err(|err| format!("the arguments of `models.search`: {err}"))?;
    if args.q.trim().chars().count() < 2 {
        return Err("give `q`, at least 2 characters of a model's id or name".into());
    }
    if args.q.chars().count() > pill_proto::reads::MODELS_SEARCH_Q_MOST {
        return Err(format!("`q` is at most {} characters", pill_proto::reads::MODELS_SEARCH_Q_MOST));
    }
    let index = match way.models_known() {
        Some((index, _)) => index,
        None => way.models_dev_read().await?,
    };
    let (models, total) = index.search(&args.q, args.limit());
    Ok(json!({ "models": models, "total": total }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        Index::read(
            json!({
                "anthropic": { "id": "anthropic", "models": {
                    "claude-opus-5-6": { "id": "claude-opus-5-6", "name": "Claude Opus 5.6", "tool_call": true, "reasoning": true, "attachment": true, "modalities": { "input": ["text", "image", "pdf"] }, "limit": { "context": 1_000_000, "output": 64_000 } },
                } },
                "moonshotai": { "models": {
                    "kimi-k3": { "name": "Kimi K3", "tool_call": true, "reasoning": true, "limit": { "context": 512_000, "output": 0 } },
                } },
                "router-a": { "models": {
                    "kimi-k3": { "name": "Kimi K3 (A)", "tool_call": false, "limit": { "context": 128_000 } },
                    "anthropic/claude-opus-5.6": { "name": "Anthropic: Claude Opus 5.6", "limit": { "context": 200_000 } },
                    "acme-9b": { "name": "Acme 9B", "tool_call": true, "reasoning": false, "limit": { "context": 32_000 } },
                } },
                "router-b": { "models": {
                    "acme-9b": { "name": "Acme 9B", "tool_call": true, "limit": { "context": 64_000 } },
                    "two words": { "name": "Not an id" },
                } },
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap()
    }

    fn bare(id: &str) -> FoundModel {
        FoundModel { name: id.into(), id: id.into(), ..Default::default() }
    }

    #[test]
    fn a_bare_id_takes_its_makers_word_and_a_providers_own_word_stands() {
        let mut found = vec![bare("kimi-k3"), FoundModel { context_window: Some(100_000), supports_tools: Some(false), display_name: Some("K3 here".into()), ..bare("kimi-k3") }];
        index().fill(&mut found);
        assert_eq!((found[0].display_name.as_deref(), found[0].context_window, found[0].supports_tools, found[0].supports_reasoning), (Some("Kimi K3"), Some(512_000), Some(true), Some(true)));
        assert_eq!((found[0].max_output_tokens, found[0].supports_vision, found[0].supports_pdf), (None, None, None), "0 and what is not listed are unknown, never no");
        assert_eq!((found[1].display_name.as_deref(), found[1].context_window, found[1].supports_tools, found[1].supports_reasoning), (Some("K3 here"), Some(100_000), Some(false), Some(true)));
    }

    #[test]
    fn with_no_makers_entry_only_what_every_entry_agrees_on_is_taken() {
        let mut found = vec![bare("acme-9b"), bare("nobody-knows")];
        index().fill(&mut found);
        assert_eq!((found[0].display_name.as_deref(), found[0].context_window, found[0].supports_tools), (Some("Acme 9B"), None, Some(true)));
        assert_eq!(found[1], bare("nobody-knows"));
    }

    #[test]
    fn an_id_not_listed_as_written_is_found_by_its_name_in_one_form() {
        let mut found = vec![bare("anthropic/claude-opus-5-6-20261101")];
        index().fill(&mut found);
        assert_eq!((found[0].context_window, found[0].supports_vision, found[0].supports_pdf, found[0].supports_audio), (Some(1_000_000), Some(true), Some(true), Some(false)));
    }

    #[test]
    fn a_search_finds_every_word_in_an_id_or_name_the_id_itself_first() {
        let index = index();
        let ids = |q: &str, limit: usize| {
            let (rows, total) = index.search(q, limit);
            (rows.iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), total)
        };
        assert_eq!(ids("opus claude", 50).0, ["claude-opus-5-6", "anthropic/claude-opus-5.6"], "a maker's own first");
        assert_eq!(ids("KIMI-K3", 50), (vec!["kimi-k3".to_owned()], 1), "each id once");
        assert_eq!(ids("claude", 1), (vec!["claude-opus-5-6".to_owned()], 2));
        assert_eq!(ids("two words", 50).1, 0, "nothing that is no model id");
        assert_eq!(ids("  ", 50).1, 0);
        let (rows, _) = index.search("acme", 50);
        assert_eq!(rows[0], json!({ "id": "acme-9b", "name": "Acme 9B", "supports_tools": true, "supports_reasoning": false }), "what differs is left out");
    }

    #[test]
    fn a_maker_is_told_by_the_vendor_or_the_first_word() {
        for (id, maker) in [("claude-opus-5-6", Some("anthropic")), ("x-ai/grok-5", Some("xai")), ("o3-mini", Some("openai")), ("qwen3-max", Some("alibaba")), ("fireworks/accounts/kimi-k3", Some("moonshotai")), ("acme-9b", None), ("", None)] {
            assert_eq!(maker_of(id), maker, "{id}");
        }
    }

    #[test]
    fn what_is_no_catalog_is_refused() {
        for bad in ["", "[]", "{}", "{\"a\":1}", "{\"a\":[]}", "{\"a\":{\"models\":{}}}", "<html>"] {
            assert!(Index::read(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    /// One read serves everyone who asks at once, carries nothing of the
    /// hub or the search, and a failure is not asked again at once.
    #[tokio::test]
    async fn the_catalog_is_read_once_and_a_failure_is_kept_a_while() {
        use std::io::{Read, Write};
        let serve = |status: &'static str, body: &'static str| {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/api.json", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Vec::<String>::new()));
            let kept = seen.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    kept.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).to_lowercase());
                    let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                }
            });
            (url, seen)
        };
        let (url, seen) = serve("200 OK", r#"{"a":{"models":{"m-1":{}}}}"#);
        let dev = ModelsDev::default();
        assert!(dev.ready(&url, 0).is_none());
        let (a, b) = tokio::join!(dev.index(&[], &url, 0), dev.index(&[], &url, 0));
        assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()) && dev.ready(&url, 0).is_some_and(|(_, current)| current));
        let asked = seen.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].starts_with("get /api.json ") && !asked[0].contains("user-agent") && !asked[0].contains("authorization"), "{}", asked[0]);

        let (url, seen) = serve("500 Oops", "");
        assert!(dev.index(&[], &url, 0).await.is_err() && dev.index(&[], &url, 14_999).await.is_err());
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(dev.ready(&url, 0).is_none() && dev.index(&[], &url, 15_000).await.is_err());
        assert_eq!(seen.lock().unwrap().len(), 2, "and asked again once that while is over");
        assert!(dev.index(&[], "http://models.example/api.json", 0).await.is_err(), "plain HTTP elsewhere");
    }

    /// A good index outlives its time and a read that fails after it: it is
    /// said to be old, never gone.
    #[tokio::test]
    async fn a_good_index_stands_until_a_newer_good_one() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api.json", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let answers = [("200 OK", r#"{"a":{"models":{"m-1":{}}}}"#), ("500 Oops", ""), ("200 OK", r#"{"a":7}"#), ("200 OK", r#"{"a":{"models":{"m-2":{}}}}"#)];
            for ((status, body), stream) in answers.into_iter().zip(listener.incoming()) {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0u8; 4096]);
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        let dev = ModelsDev::default();
        let minutes = |n: Millis| n * 60_000;
        let first = dev.index(&[], &url, 0).await.unwrap();
        let (old, current) = dev.ready(&url, minutes(15)).unwrap();
        assert!(Arc::ptr_eq(&first, &old) && !current, "expired, and still there");
        // Two reads that fail, one of them an answer that is no catalog.
        for at in [15, 16] {
            assert!(Arc::ptr_eq(&first, &dev.index(&[], &url, minutes(at)).await.unwrap()));
            assert!(Arc::ptr_eq(&first, &dev.ready(&url, minutes(at)).unwrap().0));
        }
        let newer = dev.index(&[], &url, minutes(17)).await.unwrap();
        assert_eq!((newer.search("m-1", 5).1, newer.search("m-2", 5).1), (0, 1));
        assert!(dev.ready(&url, minutes(17)).unwrap().1);
    }

    /// The most output is filled only where it leaves room for a prompt.
    #[test]
    fn a_most_output_is_never_filled_past_the_window() {
        let index = Index::read(
            json!({ "anthropic": { "models": {
                "claude-a": { "limit": { "context": 200_000, "output": 64_000 } },
                "claude-b": { "limit": { "context": 32_000, "output": 32_000 } },
                "claude-c": { "limit": { "output": 64_000 } },
            } } })
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        let filled = |id: &str, window: Option<u64>, output: Option<u64>| {
            let mut found = [FoundModel { context_window: window, max_output_tokens: output, ..bare(id) }];
            index.fill(&mut found);
            (found[0].context_window, found[0].max_output_tokens)
        };
        assert_eq!(filled("claude-a", None, None), (Some(200_000), Some(64_000)));
        assert_eq!(filled("claude-a", Some(200_000), None), (Some(200_000), Some(64_000)));
        assert_eq!(filled("claude-a", Some(32_768), None), (Some(32_768), None), "the provider's own smaller window");
        assert_eq!(filled("claude-a", Some(100_000), None), (Some(100_000), None), "even where it would fit");
        assert_eq!(filled("claude-a", Some(32_768), Some(8_000)), (Some(32_768), Some(8_000)), "its own word stands");
        assert_eq!(filled("claude-b", None, None), (Some(32_000), None), "all of the window leaves no room");
        assert_eq!(filled("claude-c", Some(32_768), None), (Some(32_768), None), "above the window");
        assert_eq!(filled("claude-c", None, None), (None, Some(64_000)));
    }

    /// A router's `vendor/model` takes its maker's word over what routers
    /// say of that very id; with no maker's entry, what they agree on.
    #[test]
    fn a_routers_id_takes_its_makers_word_first() {
        let index = index();
        let mut found = vec![bare("anthropic/claude-opus-5.6"), bare("moonshotai/Kimi-K3"), bare("lab/acme-9b")];
        index.fill(&mut found);
        assert_eq!((found[0].display_name.as_deref(), found[0].context_window, found[0].max_output_tokens), (Some("Claude Opus 5.6"), Some(1_000_000), Some(64_000)), "never router-a's 200K");
        assert_eq!((found[1].display_name.as_deref(), found[1].context_window), (Some("Kimi K3"), Some(512_000)));
        assert_eq!(found[2], bare("lab/acme-9b"), "a name of nobody's maker is not guessed at");
        let (rows, _) = index.search("anthropic/claude-opus-5.6", 1);
        assert_eq!((&rows[0]["id"], &rows[0]["context_window"]), (&json!("anthropic/claude-opus-5.6"), &json!(1_000_000)), "a search says the same");
    }

    /// One odd entry, or provider, costs itself alone.
    #[test]
    fn an_odd_entry_is_left_out_and_the_rest_stand() {
        let index = Index::read(
            json!({
                "a": { "models": { "m-1": { "name": "One", "modalities": { "input": ["text", "Image"] } }, "m-2": { "name": 7 }, "m-3": "x", "m-4": { "limit": [] }, "m-6": ["m-6", "Six"] } },
                "b": 1,
                "c": { "models": [] },
                "e": [{ "m-7": {} }],
                "d": { "models": { "m-5": {} } },
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        let (rows, total) = index.search("m-", 10);
        assert_eq!((total, &rows[0], &rows[1]), (2, &json!({ "id": "m-1", "name": "One", "supports_vision": true }), &json!({ "id": "m-5" })));
    }
}
