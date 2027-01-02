//! What a task fits: its words weighed against each integration's
//! ([`fit_words`], [`rank`]), what an answer tells of how to use one
//! ([`guidance`]), and `integration_suggest` itself.

use super::*;
use super::tools::{connected_ids, described_with_use, listed_rows_of, told_of, Described, DescribedTo};

/// What a task word weighs where it names an integration (a one-word id
/// or name of more than [`SHORT_NAME_MOST`] letters).
pub const NAME_WEIGHT: usize = 4;
/// Where it is one of its one-word tags or capability tags, aliases or
/// display name, or a word of a many-word id, name, tag, alias or display
/// name the task says whole.
pub const TAG_WEIGHT: usize = 3;
/// Where its summary, about, summary line or recommend-when note says it,
/// or a word of a many-word id, name or tag the task does not say whole.
pub const TEXT_WEIGHT: usize = 2;
/// Where only its category or shelf says it (`video` of
/// `video_audio_images`): it adds to a fit, never makes one ([`rank`]),
/// and never passes a veto.
pub const CATEGORY_WEIGHT: usize = 1;
/// What a task that names an integration ([`Words::identity`]) adds:
/// "export my data from Notion" offers Notion before any mix of common
/// tags. Its program or a short name (`gh`, `aws`) adds it only beside
/// [`FIT_LEAST`] of other words ([`Identity::strong`]).
pub const IDENTITY_BOOST: usize = 8;
/// The least an integration a task does not name must weigh to be offered,
/// its category and shelf words aside: a tag, or more than one word it
/// says. One word it only mentions ("step" of FreeCAD's "export STEP",
/// "word" of Pandoc's "Word (DOCX)"), with or without its shelf ("check"
/// of a calendar's note and "mail" of its `mail_calendar` shelf), is not a
/// fit.
pub const FIT_LEAST: usize = 3;
/// The longest one-word id or name that is no name alone (`aws`, `opa`,
/// `wp`): like a program, it names an integration only beside other words
/// that fit ([`Identity::strong`]), and weighs nothing alone.
pub const SHORT_NAME_MOST: usize = 3;
/// The shortest exclude term matched by its [`stem`] (`videos`,
/// `animated`); a shorter one (`mov`, `gif`) is matched as written, or
/// with an `s`, so `mov` never vetoes "move" ([`stemmed_veto`]).
pub(super) const STEMMED_VETO_LEAST: usize = 4;

/// Whether a one-word exclude term is matched by its [`stem`]: four letters
/// or more and no `er` ending. A shorter one (`mov`) or one ending in `er`
/// (`trailer`, `teaser`, whose stems are `trail` and `tea`) is matched only
/// as written or with an `s`, so `trailer` never vetoes "trail", nor
/// `teaser` "teas".
pub(super) fn stemmed_veto(term: &str) -> bool {
    term.chars().count() >= STEMMED_VETO_LEAST && !term.ends_with("er")
}

/// One-word exclude terms that are units: matched only right after a
/// number, glued or spaced ("24fps", "29.97fps", "60 fps"), so a frame rate
/// vetoes and an "FPS game" never does.
pub(super) const NUMBERED_UNITS: &[&str] = &["fps"];

/// Whether a task's words say `unit` right after a number: glued to it
/// (`24fps`; `29.97fps` reads as `29` and `97fps`) or as the next word
/// (`60 fps`).
pub(super) fn numbered(raw: &[String], unit: &str) -> bool {
    let number = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    raw.iter().enumerate().any(|(at, w)| w.strip_suffix(unit).is_some_and(number) || (w == unit && at > 0 && number(&raw[at - 1])))
}

/// Whether a word as said is a phrase's last word as written, or its
/// plural or singular by an `s` ("rates" and "rate", "graphic" and
/// "graphics"), or by an `es` after s, x, z, ch or sh ("boxes" and "box"):
/// never another form ("walking" is no "walk", "notes" no "not").
pub(super) fn same_number(said: &str, written: &str) -> bool {
    let plural = |many: &str, one: &str| {
        many.strip_suffix('s') == Some(one) || (many.strip_suffix("es") == Some(one) && ["s", "x", "z", "ch", "sh"].iter().any(|end| one.ends_with(end)))
    };
    said == written || plural(said, written) || plural(written, said)
}

/// Words too common to say what a task is about: never counted.
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "that", "this", "into", "onto", "your", "yours", "our", "ours", "their", "them", "they", "you", "its", "need", "needs", "want", "wants", "make", "use",
    "uses", "used", "using", "can", "could", "would", "should", "will", "are", "was", "were", "been", "being", "has", "have", "had", "does", "did", "done", "not", "but", "all", "any", "out", "get",
    "set", "run", "new", "add", "how", "what", "when", "where", "which", "who", "why", "help", "user", "file", "work", "something", "thing", "things", "tool", "app", "please", "about", "over",
    "just", "like", "some", "more", "also", "then", "than", "very", "via", "per", "each", "every", "only", "own", "there", "here", "these", "those", "one", "let", "lets", "owner", "member", "other",
    "others", "else", "nor", "off", "me", "my", "it", "is", "be", "do", "to", "of", "in", "on", "an", "or", "at", "by", "as", "if", "so", "up", "we", "us", "no",
];

/// Words ending in `s` that are no plural: never a stop word's plural, nor
/// stemmed ("news" is never "new", nor "canvas" or "canvases" Canva).
const NO_PLURAL: &[&str] = &["canvas", "news"];

/// Words read as one, before a text is split, longest first: "to-do" is
/// never "to" and "do", both stop words, nor "on-call" or "on call" a
/// "call", nor "log in to", "log in as", "log in with", "log in using" or
/// "log in and" a "log". Any other spaced "log in", and "logged in", stays
/// as written: "the nginx log in the pod" is a log, no sign-in.
const ONE_WORD: &[(&str, &str)] = &[
    ("to-dos", "todos"),
    ("to-do", "todo"),
    ("e-mails", "emails"),
    ("e-mail", "email"),
    ("on-call", "oncall"),
    ("on call", "oncall"),
    ("logged-in", "loggedin"),
    ("log-ins", "logins"),
    ("log-in", "login"),
    ("log in using", "login using"),
    ("log in with", "login with"),
    ("log in and", "login and"),
    ("log in to", "login to"),
    ("log in as", "login as"),
    ("sign-ups", "signups"),
    ("sign-up", "signup"),
    ("sign up", "signup"),
    ("sign-ins", "signins"),
    ("sign-in", "signin"),
    ("sign in", "signin"),
];

/// The places a law is of, by the words that name them (lower case, a
/// name of many words matched whole, its last word also in its plural or
/// singular), each with the place it is within: a task naming Germany
/// names the EU too, so EU law still fits it. "US" names the United States
/// only as a task writes it, in capitals ([`Asked::new`]), never the "us"
/// of "help us"; a tag or alias, never a pronoun, may say `us`
/// ([`law_places`]). "Polish" names Poland only where it is no verb
/// ([`verb_place`]): "polish law" and "Polish Journal of Laws" are Poland,
/// never "polish this summary" nor "Polish it". A key of "" is a region or
/// a state whose words would otherwise say another place ("Latin American"
/// is not American, "New South Wales" not Wales, nor is an "American
/// Express" bill US law): it names no law's place.
/// A phrase of US federal Indian law ("Indian Child Welfare", "Indian
/// gaming", "Indian tribes", "Bureau of Indian Affairs", "Indian Health
/// Service") is the United States, never India: the longest name said
/// wins. "Indian reservation" is left out: it is also India's quota
/// policy. "Congressional" ("the Congressional Record", "congressional
/// bills") is the United States too. Words that
/// are mostly something else ("turkey", "georgia", "jersey", "english")
/// are left out. Read by [`Words::places`] and [`Asked::places`].
const JURISDICTIONS: &[(&str, &[&str], Option<&str>)] = &[
    ("eu", &["eu", "european union"], None),
    ("at", &["austria", "austrian"], Some("eu")),
    ("be", &["belgium", "belgian"], Some("eu")),
    ("bg", &["bulgaria", "bulgarian"], Some("eu")),
    ("hr", &["croatia", "croatian"], Some("eu")),
    ("cy", &["cyprus", "cypriot"], Some("eu")),
    ("cz", &["czechia", "czech republic", "czech"], Some("eu")),
    ("dk", &["denmark", "danish"], Some("eu")),
    ("ee", &["estonia", "estonian"], Some("eu")),
    ("fi", &["finland", "finnish"], Some("eu")),
    ("fr", &["france", "french"], Some("eu")),
    ("de", &["germany", "german"], Some("eu")),
    ("gr", &["greece", "greek"], Some("eu")),
    ("hu", &["hungary", "hungarian"], Some("eu")),
    ("ie", &["ireland", "irish"], Some("eu")),
    ("it", &["italy", "italian"], Some("eu")),
    ("lv", &["latvia", "latvian"], Some("eu")),
    ("lt", &["lithuania", "lithuanian"], Some("eu")),
    ("lu", &["luxembourg"], Some("eu")),
    ("mt", &["malta", "maltese"], Some("eu")),
    ("nl", &["netherlands", "dutch", "holland"], Some("eu")),
    ("pl", &["poland", "polish"], Some("eu")),
    ("pt", &["portugal", "portuguese"], Some("eu")),
    ("ro", &["romania", "romanian"], Some("eu")),
    ("sk", &["slovakia", "slovak"], Some("eu")),
    ("si", &["slovenia", "slovenian"], Some("eu")),
    ("es", &["spain", "spanish"], Some("eu")),
    ("se", &["sweden", "swedish"], Some("eu")),
    ("no", &["norway", "norwegian"], None),
    ("ch", &["switzerland", "swiss"], None),
    ("is", &["iceland", "icelandic"], None),
    ("uk", &["uk", "united kingdom", "britain", "great britain", "british", "england", "scotland", "scottish", "wales", "welsh", "northern ireland", "northern irish"], None),
    (
        "us",
        &[
            "usa",
            "united states",
            "american",
            "indian child welfare",
            "indian gaming",
            "indian tribe",
            "indian country",
            "american indian",
            "federal indian",
            "bureau of indian affairs",
            "indian affairs",
            "indian health service",
            "indian civil rights",
            "indian reorganization",
            "indian self determination",
            "indian removal",
            "indian claims",
            "congressional",
        ],
        None,
    ),
    ("ca", &["canada", "canadian"], None),
    ("mx", &["mexico", "mexican"], None),
    ("br", &["brazil", "brazilian"], None),
    ("ar", &["argentina", "argentine", "argentinian"], None),
    ("cl", &["chile", "chilean"], None),
    ("co", &["colombia", "colombian"], None),
    ("pe", &["peru", "peruvian"], None),
    ("uy", &["uruguay", "uruguayan"], None),
    ("au", &["australia", "australian"], None),
    ("nz", &["new zealand"], None),
    ("jp", &["japan", "japanese"], None),
    ("kr", &["korea", "south korea", "korean"], None),
    ("kp", &["north korea", "north korean"], None),
    ("cn", &["china", "chinese"], None),
    ("tw", &["taiwan", "taiwanese"], None),
    ("hk", &["hong kong"], None),
    ("sg", &["singapore", "singaporean"], None),
    ("in", &["india", "indian"], None),
    ("pk", &["pakistan", "pakistani"], None),
    ("id", &["indonesia", "indonesian"], None),
    ("my", &["malaysia", "malaysian"], None),
    ("th", &["thailand", "thai"], None),
    ("vn", &["vietnam", "vietnamese"], None),
    ("ph", &["philippines", "philippine", "filipino"], None),
    ("ru", &["russia", "russian"], None),
    ("ua", &["ukraine", "ukrainian"], None),
    ("tr", &["turkiye", "turkish"], None),
    ("il", &["israel", "israeli"], None),
    ("sa", &["saudi arabia", "saudi"], None),
    ("ae", &["united arab emirates", "uae", "emirati"], None),
    ("eg", &["egypt", "egyptian"], None),
    ("ng", &["nigeria", "nigerian"], None),
    ("ke", &["kenya", "kenyan"], None),
    ("za", &["south africa", "south african"], None),
    // A state whose words would say another place has a law of its own;
    // New Mexico's is also US federal law (CourtListener, GovInfo).
    ("au-nsw", &["new south wales"], None),
    ("us-nm", &["new mexico"], Some("us")),
    (
        "",
        &["american express", "europe", "european", "latin america", "latin american", "south america", "south american", "north america", "north american", "central america", "central american", "new england"],
        None,
    ),
];

/// The places ([`JURISDICTIONS`]) these words name, each with the place it
/// is within where `within`, and which of the words name one: at each word
/// the longest name said there wins ("northern ireland" is the UK, never
/// Ireland; "south korea" one place), and a word is read once.
fn places_named(words: &[String], within: bool) -> (std::collections::BTreeSet<&'static str>, Vec<bool>) {
    type Name = (Vec<&'static str>, &'static str, Option<&'static str>);
    // Each name as its words, longest first, read once.
    static NAMES: OnceLock<Vec<Name>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut names: Vec<Name> = JURISDICTIONS.iter().flat_map(|&(key, names, parent)| names.iter().map(move |&name| (name.split(' ').collect(), key, parent))).collect();
        names.sort_by_key(|(name, ..)| std::cmp::Reverse(name.len()));
        names
    });
    let (mut places, mut at) = (std::collections::BTreeSet::new(), vec![false; words.len()]);
    let mut i = 0;
    while i < words.len() {
        let found = names.iter().find(|(name, ..)| {
            let Some(run) = words.get(i..i + name.len()) else { return false };
            let (said_last, said) = run.split_last().expect("a name has a word");
            said.iter().zip(name).all(|(w, n)| w == n) && same_number(said_last, name[name.len() - 1])
        });
        let Some(&(ref name, key, parent)) = found else {
            i += 1;
            continue;
        };
        at[i..i + name.len()].fill(true);
        if !key.is_empty() {
            places.insert(key);
            places.extend(parent.filter(|_| within));
        }
        i += name.len();
    }
    (places, at)
}

/// The places an integration tagged `law` or `legal` reads the law of: those
/// its id, name, tags, capability tags, aliases and display name name
/// ([`JURISDICTIONS`]; `us` said there is the United States, as in
/// `us-law`), never their parents, nor what its prose says ("in Chinese"
/// is a language). Empty for any other integration, and for a law
/// integration of no one place (GLEIF, Women, Business and the Law).
pub(super) fn law_places(entry: &Entry, tagged: &std::collections::BTreeSet<String>) -> std::collections::BTreeSet<&'static str> {
    if !tagged.contains(&stem("law")) && !tagged.contains(&stem("legal")) {
        return std::collections::BTreeSet::new();
    }
    let m = &entry.manifest;
    let texts = [entry.id.as_str(), m.name.as_str()].into_iter().chain(m.tags.iter().chain(&m.agent_hints.capability_tags).chain(&m.aliases).map(String::as_str)).chain(m.display_name.as_deref());
    texts
        .flat_map(|text| {
            let words: Vec<String> = raw_words(text).map(|w| if w == "us" { "usa".to_owned() } else { w }).collect();
            places_named(&words, false).0
        })
        .collect()
}

/// A task's text with "US" and "U.S." as written, in capitals, read as
/// "USA": the United States, never the "us" of "help us" ([`JURISDICTIONS`]).
fn us_written(task: &str) -> String {
    let mut text = task.replace("U.S.A.", "USA").replace("U.S.", "USA");
    let mut from = 0;
    while let Some(at) = text[from..].find("US").map(|at| at + from) {
        let end = at + 2;
        let whole = !text[..at].chars().next_back().is_some_and(char::is_alphanumeric) && !text[end..].chars().next().is_some_and(char::is_alphanumeric);
        if whole {
            text.replace_range(at..end, "USA");
        }
        from = end;
    }
    text
}

/// Place names ([`JURISDICTIONS`]) that are also a verb ("polish this
/// summary"). One names its place, and is no verb, by what follows it
/// ([`verb_place`]). A tag or alias says them in lower case ([`law_places`]).
const VERB_PLACES: &[&str] = &["polish"];

/// The words that follow a [`VERB_PLACES`] word only where it is the verb:
/// a determiner, a pronoun or a particle.
const VERB_NEXT: &[&str] = &[
    "this", "that", "these", "those", "the", "a", "an", "my", "our", "your", "his", "her", "their", "its", "it", "them", "me", "us", "up", "off", "some", "all", "every", "each", "then",
];

/// The words that join a [`VERB_PLACES`] word to another verb or a purpose
/// ("polish and shorten my summary", "polish for clarity"), unless a place's
/// name comes next ("Polish and German law").
const VERB_JOINS: &[&str] = &["and", "or", "for", "so", "until", "before", "again"];

/// Words that, joined to a [`VERB_PLACES`] word by "and" or "or", say
/// another law beside its place's, though [`JURISDICTIONS`] names no place
/// by them: "Polish and English contract law", "Polish and foreign
/// statutes".
const JOINED_LAWS: &[&str] = &["english", "international", "foreign", "domestic", "comparative", "national"];

/// Nouns of a place's law: in lower case, a [`VERB_PLACES`] word before one
/// is the place ("polish employment law"), before any other the verb.
const LAW_NOUNS: &[&str] = &["law", "statute", "constitution", "legislation", "regulation", "act", "court", "civil", "criminal", "penal", "labour", "labor"];

/// Nouns of a statute among [`LAW_NOUNS`]: one before a text's noun is what
/// the text is of ("Polish law summary", "polish statutes report"). Never
/// "court": "polish court opinion summary" is the verb.
const STATUTE_NOUNS: &[&str] = &["law", "statute", "act", "constitution", "legislation"];

/// Nouns of a text one polishes: a [`VERB_PLACES`] word before one is the
/// verb ("polish legal brief citing court opinions"), unless a law noun is
/// right after it ("Polish draft law") or a statute's before it
/// ([`STATUTE_NOUNS`]).
const DRAFT_NOUNS: &[&str] = &[
    "wording", "grammar", "prose", "copy", "text", "writing", "draft", "summary", "summaries", "brief", "memo", "memorandum", "letter", "email", "essay", "paper", "paragraph", "sentence", "report",
    "note", "motion", "complaint", "petition", "argument", "introduction", "intro", "conclusion", "abstract", "slide", "deck", "presentation", "post", "document", "doc",
];

/// How many words after a [`VERB_PLACES`] word are read for the noun it
/// stands before, to the first stop word.
const NOUN_WITHIN: usize = 5;

/// A task's word as written, as [`verb_place`] reads it.
struct Written {
    lower: String,
    /// It starts with a capital.
    capital: bool,
    /// It starts the task, a sentence, a line or a quote, where any word has
    /// a capital.
    opens: bool,
    /// Only spaces are between it and the word before.
    follows: bool,
}

/// A task's words as written, "US" read as the United States
/// ([`us_written`]).
fn written_words(task: &str) -> Vec<Written> {
    let text = us_written(task);
    let mut words: Vec<Written> = Vec::new();
    let (mut opens, mut follows) = (true, false);
    for piece in text.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word = piece.trim_end_matches(|c: char| !c.is_alphanumeric());
        if !word.is_empty() {
            words.push(Written { lower: word.to_lowercase(), capital: word.starts_with(char::is_uppercase), opens, follows });
            (opens, follows) = (false, true);
        }
        let between = &piece[word.len()..];
        follows &= between.trim().is_empty();
        opens |= between.contains(['.', ':', ';', '!', '?', '\n', '"', '“', '(']);
    }
    words
}

/// Whether the [`VERB_PLACES`] word at `at` is the verb, and names no place:
///
/// - as the task's last word, or before a word only a verb takes
///   ([`VERB_NEXT`]: "Polish this summary", "polish it up");
/// - before a joining word ([`VERB_JOINS`]: "polish and shorten my summary",
///   "polish for clarity"), unless a place comes next ("Polish and North
///   Korean law"), or "and" or "or" joins it to another law
///   ([`JOINED_LAWS`]) or, both written as names, to another name ("Polish or
///   New York contract law");
/// - before a noun of a text ([`DRAFT_NOUNS`]: "polish wording in my
///   summary") and, in lower case, before any but a law's ([`LAW_NOUNS`]:
///   "polish employment law"); never right after "the" or "this" where a
///   noun of either comes next ("summarize the polish law report", but "do
///   the polish pass on my summary").
///
/// A capital inside a sentence ("compare Polish and foreign statutes",
/// "translate this Polish brief") is a name's: the place, whatever noun or
/// verb seems to follow, but never before [`VERB_NEXT`]. In a task all in
/// capitals or in title case a capital says nothing.
fn verb_place(words: &[Written], at: usize) -> bool {
    let lower = |at: usize| words.get(at).map(|w| w.lower.as_str());
    let any_of = |known: &[&str], word: &str| known.iter().any(|k| same_number(word, k));
    if !any_of(VERB_PLACES, &words[at].lower) {
        return false;
    }
    let Some(next) = lower(at + 1).filter(|next| !VERB_NEXT.contains(next)) else { return true };
    let capital = words[at].capital;
    let name = capital && !words[at].opens && words.iter().any(|w| !w.capital && w.lower.chars().count() >= 4);
    if VERB_JOINS.contains(&next) {
        let rest: Vec<String> = words[at + 2..].iter().map(|w| w.lower.clone()).collect();
        if places_named(&rest, false).1.first() == Some(&true) {
            return false;
        }
        let Some(joined) = words.get(at + 2).filter(|_| matches!(next, "and" | "or")) else { return true };
        if lower(at + 3).is_some_and(|after| VERB_NEXT.contains(&after)) {
            return true;
        }
        let both_names = capital && joined.capital && !words[at + 1].capital;
        return !(name || both_names || JOINED_LAWS.contains(&joined.lower.as_str()));
    }
    if name {
        return false;
    }
    let nouns: Vec<&str> = words[at + 1..].iter().take(NOUN_WITHIN).map(|w| w.lower.as_str()).take_while(|w| !stop_word(w)).collect();
    let law = |word: &str| any_of(LAW_NOUNS, word);
    let determined = at > 0 && words[at].follows && matches!(words[at - 1].lower.as_str(), "the" | "this");
    if determined && nouns.iter().any(|noun| law(noun) || any_of(DRAFT_NOUNS, noun)) {
        return false;
    }
    let of_statute = |i: usize| nouns[..i].iter().any(|noun| any_of(STATUTE_NOUNS, noun));
    let draft = nouns.iter().enumerate().any(|(i, noun)| any_of(DRAFT_NOUNS, noun) && !nouns.get(i + 1).is_some_and(|after| law(after)) && !of_statute(i));
    draft || (!capital && !nouns.iter().any(|noun| law(noun)))
}

/// A task's words as [`Asked::places`] reads them: in lower case, with a
/// [`VERB_PLACES`] word read as the verb ([`verb_place`]) left empty, so it
/// names no place nor joins a name of many words.
fn place_words(task: &str) -> Vec<String> {
    let words = written_words(task);
    (0..words.len()).map(|at| if verb_place(&words, at) { String::new() } else { words[at].lower.clone() }).collect()
}

/// What a bill for money is of: "gas bill", "credit card bill", "overdue
/// bill". Left out where a legislature's bill is as likely ("energy",
/// "power", "childcare", "infrastructure"): those are the member's only as "my"
/// or "our" bill ([`household_bill`]).
const HOUSEHOLD_BILLS: &[&str] = &[
    "gas", "electric", "electricity", "water", "sewer", "sewage", "trash", "garbage", "heating", "utility", "utilities", "phone", "telephone", "cell", "mobile", "landline", "wireless", "internet",
    "wifi", "cable", "tv", "satellite", "streaming", "hospital", "medical", "doctor", "dental", "dentist", "vet", "veterinary", "ambulance", "pharmacy", "parking", "toll", "towing", "mechanic",
    "plumber", "hotel", "restaurant", "bar", "dinner", "lunch", "grocery", "card", "rent", "closing", "daycare", "overdue", "unpaid", "itemized", "monthly",
];

/// Words that make a task about a household bill one of law, or of a
/// legislature, too: "federal regulations on my medical bills", "my
/// senator's vote on the dental bill". "Court", "case" and "rule" are only
/// beside some words ([`law_asked`]); "code", "notice" and "research" never:
/// a hospital bill has a code.
const LAW_ASKS: &[&str] = &[
    "law", "legal", "statute", "regulation", "legislation", "act", "federal", "congress", "congressional", "senate", "senator", "parliament", "legislature", "sponsor", "bipartisan", "government", "cfr",
    "usc", "compliance", "regulatory", "opinion", "docket", "pacer", "lawsuit", "suit", "litigation", "citation", "filing", "ruling", "judgment", "precedent",
];

/// What a court charges: "the court fee on my parking bill" is no court
/// case.
const COURT_CHARGES: &[&str] = &["fee", "cost", "fine"];

/// Whether a task (its [`raw_words`]) asks of law or a legislature: it says
/// one of [`LAW_ASKS`], a court but for what it charges
/// ([`COURT_CHARGES`]), a case but for "in case", a rule on something ("FCC
/// rules on phone bills", never "the rule for splitting the bill"), or the
/// US Code, or cites it or the CFR with dots ("42 U.S.C. 1395").
fn law_asked(raw: &[String]) -> bool {
    let any_of = |known: &[&str], word: &str| known.iter().any(|k| same_number(word, k));
    // "In case", "in any case", "in this case": no legal matter.
    let in_case = |before: &[String]| match before {
        [.., last] if last == "in" => true,
        [.., first, last] => first == "in" && matches!(last.as_str(), "any" | "this" | "that" | "either"),
        _ => false,
    };
    raw.iter().enumerate().any(|(at, w)| {
        let after = raw.get(at + 1).map(String::as_str);
        any_of(LAW_ASKS, w)
            || (same_number(w, "court") && !after.is_some_and(|after| any_of(COURT_CHARGES, after)))
            || w == "cases"
            || (w == "case" && !in_case(&raw[..at]))
            || (same_number(w, "rule") && after == Some("on"))
            || (w == "us" && after == Some("code"))
            || [["u", "s", "c"], ["c", "f", "r"]].iter().any(|cited| raw[at..].iter().take(3).eq(cited))
    })
}

/// Whether a task (its [`raw_words`]) is about a bill for money, and asks
/// nothing of law ([`law_asked`]): "bill" there is no bill in Congress. A
/// bill is one where the word before it says what for ([`HOUSEHOLD_BILLS`]),
/// where it is "my" or "our" bill with only what it is of between ("our last
/// energy bill", never "my senator's bill" nor "my notes on the bill"), or
/// where it is from one ("the bill from the electric company"). Only the
/// bill's own words are read, so "my court case" and "our federal grant"
/// stay legal matters.
fn household_bill(raw: &[String]) -> bool {
    let household = |w: &String| HOUSEHOLD_BILLS.contains(&w.as_str());
    let bill = |at: usize| {
        let owned = raw[at.saturating_sub(3)..at].iter().rev().find(|w| stop_word(w) || w.chars().count() == 1).is_some_and(|w| matches!(w.as_str(), "my" | "our"));
        let from = raw.get(at + 1).is_some_and(|w| w == "from") && raw[at + 2..].iter().take(3).any(household);
        owned || from || (at > 0 && household(&raw[at - 1]))
    };
    !law_asked(raw) && raw.iter().enumerate().any(|(at, w)| same_number(w, "bill") && bill(at))
}

/// Verbs of looking a law up: another country's law says them of itself
/// ("Finds a Korean statute", "Reads UK Acts"), which says nothing of which
/// law a task that names no place is after. They weigh there only as a tag;
/// for US law ("search cases on qualified immunity") and for a law of a
/// place the task names ("read article 5 of the Polish constitution"), as
/// any other word.
const LOOKUP_WORDS: &[&str] = &["find", "read", "search", "fetch"];

/// Whether a stem is one of [`LOOKUP_WORDS`]'.
fn lookup_word(word: &str) -> bool {
    static STEMS: OnceLock<std::collections::BTreeSet<String>> = OnceLock::new();
    STEMS.get_or_init(|| LOOKUP_WORDS.iter().map(|w| stem(w)).collect()).contains(word)
}

/// Words any law says ("law", "article", "act"): a law of its own places
/// ([`Words::places`]) is no fit for a task that names none of them where
/// these are all of its words the task has, places aside ("Qatar law
/// article 5", "employment law article 5"). Matched by [`stem`].
const GENERIC_LAW: &[&str] = &["law", "legal", "article", "section", "act", "code", "statute", "constitution", "regulation", "legislation"];

/// Whether a stem is one of [`GENERIC_LAW`]'s.
pub(super) fn generic_law(word: &str) -> bool {
    static STEMS: OnceLock<std::collections::BTreeSet<String>> = OnceLock::new();
    STEMS.get_or_init(|| GENERIC_LAW.iter().map(|w| stem(w)).collect()).contains(word)
}

/// Words in a name that say what kind of program it is, not what it is
/// for ("Nextcloud MCP Server"): never a name's word.
pub(super) const PROGRAM_WORDS: &[&str] = &["mcp", "cli", "server", "sdk", "toolkit"];

/// Two-letter words that say what a task is about: kept, where every
/// other word under three letters is dropped.
const SHORT_TERMS: &[&str] = &["3d", "2d", "ai", "ml", "pr", "ci", "cd", "db", "fx", "hr", "qa", "ui", "ux", "s3", "ip", "os", "js", "ts", "go", "kv", "ad", "ec"];

/// What [`stem`] strips from a word's end, longest first: `ies` becomes
/// `i`. Never `ion`: "production" is no "product", "station" no "stat",
/// "edition" no "edit". A stem keeps at least three letters.
const SUFFIXES: &[&str] = &["ings", "ies", "ing", "ers", "es", "ed", "er", "s", "e"];

/// A word's stem, for matching plurals and forms (`diagrams` and
/// `diagram`, `transcoding` and `transcode`, `invoices` and `invoice`,
/// `trimming` and `trim`, `cookies` and `cookie`, `modelling` and
/// `model`): suffixes stripped until none is left, each stem keeping three
/// letters or more, then a last `y` after a vowel becomes `i` (`policy`
/// and `policies`) and a last `ll` of a longer word one `l` (`modell`,
/// `install`). A word under four letters is its own stem, and a stem is
/// always a whole word's, never a piece from its middle (`art` never
/// matches `start`, nor `pay` `display`). A word in `-ese` (a demonym or
/// language: "Japanese", "Taiwanese", "Chinese") is its own stem, and
/// its plural in `-eses` too ("cheeses" and "cheese"): never its country's
/// ("japan") nor a piece of another word ("chin").
pub fn stem(word: &str) -> String {
    if NO_PLURAL.contains(&word) {
        return word.to_owned();
    }
    if let Some(ese) = [word, word.strip_suffix('s').unwrap_or_default()].into_iter().find(|w| w.ends_with("ese") && w.chars().count() > 4) {
        return ese.to_owned();
    }
    let once = |w: &str| -> Option<String> {
        if w.chars().count() < 4 {
            return None;
        }
        let stripped = SUFFIXES.iter().find_map(|suffix| {
            let rest = w.strip_suffix(suffix)?;
            if rest.chars().count() < 3 {
                return None;
            }
            if *suffix == "ies" {
                return Some(format!("{rest}i"));
            }
            // `trimming`, `logged`, `shipper`: one of a doubled last
            // letter goes (never `ll`, `ss` or `zz` here: `billing`,
            // `passed`).
            let mut tail = rest.chars().rev();
            let (last, before) = (tail.next(), tail.next());
            let doubled = matches!(*suffix, "ing" | "ings" | "ed" | "er" | "ers") && last == before && last.is_some_and(|c| c.is_alphabetic() && !matches!(c, 'l' | 's' | 'z'));
            Some(if doubled && rest.chars().count() > 3 { rest[..rest.len() - last.map_or(0, char::len_utf8)].to_owned() } else { rest.to_owned() })
        });
        // `policy`, `copy`: a last `y` after a vowel is an `i`, as `ies` is.
        stripped.or_else(|| w.strip_suffix('y').filter(|rest| rest.contains(['a', 'e', 'i', 'o', 'u'])).map(|rest| format!("{rest}i")))
    };
    let mut word = word.to_owned();
    // Each pass is shorter or ends in `i`, so this ends; six is past any
    // real word's.
    for _ in 0..6 {
        match once(&word) {
            Some(shorter) if !NO_PLURAL.contains(&word.as_str()) => word = shorter,
            _ => break,
        }
    }
    if word.ends_with("ll") && word.chars().count() >= 5 {
        word.pop();
    }
    word
}

/// Whether a word is too common to count: a stop word, or its plural
/// (`files`, `users`; never a longer word, so `workers` counts, nor a word
/// that is no plural, [`NO_PLURAL`]).
pub(super) fn stop_word(word: &str) -> bool {
    STOP_WORDS.contains(&word) || (!NO_PLURAL.contains(&word) && word.strip_suffix('s').is_some_and(|one| one.len() >= 3 && STOP_WORDS.contains(&one)))
}

/// A text in lower case, each hyphenated word read as one ([`ONE_WORD`])
/// where it stands whole.
fn lowered(text: &str) -> String {
    let mut text = text.to_lowercase();
    for (hyphenated, one) in ONE_WORD {
        let mut from = 0;
        while let Some(at) = text[from..].find(hyphenated).map(|at| at + from) {
            let end = at + hyphenated.len();
            let whole = !text[..at].chars().next_back().is_some_and(char::is_alphanumeric) && !text[end..].chars().next().is_some_and(char::is_alphanumeric);
            if whole {
                text.replace_range(at..end, one);
                from = at + one.len();
            } else {
                from = end;
            }
        }
    }
    text
}

/// A text's words, lower case, split at anything not a letter or a digit,
/// stop words and all: what [`Words::identity`] is matched on.
pub fn raw_words(text: &str) -> impl Iterator<Item = String> {
    lowered(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect::<Vec<_>>().into_iter()
}

/// A text's words that say what it is about: [`raw_words`], each of three
/// letters or more or a two-letter term ([`SHORT_TERMS`]), and no stop
/// word.
pub fn task_words(text: &str) -> impl Iterator<Item = String> {
    query_words(text).filter(|w| is_task_word(w))
}

/// Whether a word, already no stop word, is long enough to say what a task
/// is about ([`task_words`]).
pub(super) fn is_task_word(word: &str) -> bool {
    !stop_word(word) && (word.chars().count() >= 3 || SHORT_TERMS.contains(&word))
}

/// A catalog query's words: [`task_words`] of any length, so a short name
/// (`gh`, `az`) is still looked for.
fn query_words(text: &str) -> impl Iterator<Item = String> {
    raw_words(text).filter(|w| !stop_word(w))
}

/// A task, read once for every integration it is fitted to ([`fit_words`]):
/// its [`task_words`]' stems once each, and its [`raw_words`], as written
/// and as stems, for phrases ("10-K", "R Markdown", "Lean 4") and names.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    unique: std::collections::BTreeSet<String>,
    pub(super) raw: Vec<String>,
    pub(super) raw_stems: Vec<String>,
    /// The places it names ([`JURISDICTIONS`]), each with the place it is
    /// within ("German" is Germany and the EU); "US" only as written, and
    /// "Polish" only where it is no verb ([`place_words`]).
    pub(super) places: std::collections::BTreeSet<&'static str>,
    /// The stems of its words that name a place or a region, as written or
    /// not: "polish" in "polish this paragraph" names no place, and is
    /// still no law's subject.
    pub(super) place_stems: std::collections::BTreeSet<String>,
    /// It is about a bill for money and says no word of law
    /// ([`household_bill`]).
    pub(super) household_bill: bool,
    /// It says "federal" and names no place: US law first, any other federal
    /// law after ([`seat_laws`]).
    federal: bool,
}

impl Asked {
    pub fn new(task: &str) -> Asked {
        let raw: Vec<String> = raw_words(task).collect();
        let (places, _) = places_named(&place_words(task), true);
        let placed: Vec<String> = raw_words(&us_written(task)).collect();
        let (_, at) = places_named(&placed, false);
        let place_stems = placed.iter().zip(at).filter(|(_, at)| *at).map(|(w, _)| stem(w)).collect();
        Asked {
            unique: task_words(task).map(|w| stem(&w)).collect(),
            raw_stems: raw.iter().map(|w| stem(w)).collect(),
            household_bill: household_bill(&raw),
            federal: places.is_empty() && raw.iter().any(|w| w == "federal"),
            raw,
            places,
            place_stems,
        }
    }
}

/// How an integration fits a task ([`fit_words`]), in the order
/// [`rank`] sorts by after its score: its words the task has (its
/// category and shelf words aside), whether the task names it, how many of
/// those are its tags or its note's, and how many its names or tags alone,
/// said whole; whether the task says a phrase of it whole; and what of its
/// score only its category or shelf gives ([`CATEGORY_WEIGHT`] each), which
/// never makes it fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fit {
    pub score: usize,
    pub matched: usize,
    pub named: bool,
    pub tagged: usize,
    pub own: usize,
    pub phrased: bool,
    pub shelf: usize,
}

/// Whether `whole` is a run of `words`.
pub(super) fn says(words: &[String], whole: &[String]) -> bool {
    !whole.is_empty() && words.windows(whole.len()).any(|run| run == whole)
}

/// How well an integration fits a task: each of the task's words, once
/// (by its [`stem`]), weighs what it weighs where the integration has it
/// ([`Words::weight`]), whole words and their forms only, a phrase's words
/// [`TAG_WEIGHT`] where the task says it whole; plus [`IDENTITY_BOOST`]
/// where the task names it. 0 where the task says what it must never be
/// offered for ([`Words::veto`]), or, for a law integration of its own
/// places ([`Words::places`]), where the task names places, none of them
/// its, or has none of its words but places, or, naming none of its places,
/// none but the words any law says ([`GENERIC_LAW`]), or is about a
/// household bill ([`household_bill`]); unless the task names it by its id
/// or name. Another country's law's own verbs of looking up
/// ([`LOOKUP_WORDS`]) weigh nothing where the task names none of its places.
/// One entry's words, read alone: [`rank`] reads them once per
/// catalog.
pub fn fit(entry: &Entry, task: &str) -> usize {
    fit_words(&entry.words(), &Asked::new(task)).map_or(0, |fit| fit.score)
}

/// [`fit`], over words and a task already read; `None` where it does not
/// fit at all (vetoed, a law of other places, a law for a household bill, a
/// law of its own places whose words the task has are only places or, naming
/// none of them, only the words any law says, or nothing in common).
pub fn fit_words(words: &Words, asked: &Asked) -> Option<Fit> {
    let said = |known: &&Identity| says(&asked.raw, &known.words);
    let strong = words.identity.iter().filter(said).any(|known| known.strong);
    // The stems of its program or short name the task says: they never
    // count toward the FIT_LEAST that lets one name it ("call Opa", "my
    // pup").
    let weak: std::collections::BTreeSet<String> = words.identity.iter().filter(said).filter(|known| !known.strong).flat_map(|known| known.words.iter().map(|w| stem(w))).collect();
    if !strong && words.vetoed(asked) {
        return None;
    }
    // A law of other places than the task names is no fit: "Singapore law"
    // never offers Japan's statutes, nor "US court records" EU law.
    let bound = !strong && !words.places.is_empty();
    if bound && !asked.places.is_empty() && asked.places.is_disjoint(&words.places) {
        return None;
    }
    // Whether the task names a place whose law it is.
    let placed = !asked.places.is_disjoint(&words.places);
    // "Research why my gas bill went up" is no bill in Congress, "the
    // Canadian dental bill" is one in Canada's Parliament.
    if bound && !placed && asked.household_bill {
        return None;
    }
    // A law of no place the task names and not the US's, whose verbs of
    // looking up say nothing of the law a task is after.
    let elsewhere = bound && !placed && !words.places.contains("us");
    let mut fit = Fit::default();
    // What the words other than places weigh, a name, tag or text each:
    // a law integration needs one ("translate the menu into Japanese",
    // "Polish text into German" are no law).
    let mut beside_places = 0;
    // What of that is more than any law says (GENERIC_LAW): a law of its
    // own places needs one where the task names none of them ("Qatar law
    // article 5" is no other country's law).
    let mut specific = 0;
    // What the words other than its weak identity's weigh.
    let mut beside = 0;
    let mut counted: std::collections::BTreeSet<&String> = std::collections::BTreeSet::new();
    // A phrase weighs only where the task says it whole: each of its words
    // (stop words aside) once, as a tag.
    for phrase in words.phrases.iter().filter(|phrase| says(&asked.raw_stems, phrase)) {
        for w in phrase.iter().filter(|w| !stop_word(w)) {
            if counted.insert(w) {
                let weight = words.weight(w).max(TAG_WEIGHT);
                fit.score += weight;
                if !weak.contains(w) {
                    beside += weight;
                }
                if !asked.place_stems.contains(w) {
                    beside_places += weight;
                    if !generic_law(w) {
                        specific += weight;
                    }
                }
                fit.matched += 1;
                fit.tagged += 1;
                fit.own += 1;
                fit.phrased = true;
            }
        }
    }
    for w in asked.unique.iter().filter(|w| !counted.contains(w)) {
        let weight = words.weight(w);
        if elsewhere && weight < TAG_WEIGHT && lookup_word(w) {
            continue;
        }
        if weight == CATEGORY_WEIGHT {
            fit.score += weight;
            fit.shelf += weight;
        } else if weight > 0 {
            fit.score += weight;
            if !weak.contains(w) {
                beside += weight;
            }
            if !asked.place_stems.contains(w) {
                beside_places += weight;
                if !generic_law(w) {
                    specific += weight;
                }
            }
            fit.matched += 1;
            fit.own += usize::from(weight >= TAG_WEIGHT);
        }
        if words.tagged.contains(w) || words.recommended.contains(w) {
            fit.tagged += 1;
        }
    }
    // Its id or name names it outright; its program or a short name only
    // beside FIT_LEAST of other words, never its own ("aws" alone weighs
    // its tag, 3, and no boost).
    if strong || (!weak.is_empty() && beside >= FIT_LEAST) {
        fit.named = true;
        fit.score += IDENTITY_BOOST;
    }
    if bound && (beside_places == 0 || (specific == 0 && !placed)) {
        return None;
    }
    (fit.score > 0).then_some(fit)
}

/// What an agent is told of an integration a task fits, to use it or
/// suggest it well: what a member calls it, what sets it apart, when to
/// reach for it, its line, its tags, examples, what to take care of and,
/// for a cloud integration, how to make an Agent-Managed node through it.
pub fn guidance(entry: &Entry) -> serde_json::Map<String, Value> {
    let m = &entry.manifest;
    let hints = &m.agent_hints;
    let mut said = serde_json::Map::new();
    if let Some(display) = m.display_name.as_deref().filter(|d| !d.trim().is_empty()) {
        said.insert("display_name".into(), json!(display));
    }
    if let Some(about) = m.about.as_deref().filter(|a| !a.trim().is_empty()) {
        said.insert("about".into(), json!(about));
    }
    if let Some(when) = entry.recommend_when() {
        said.insert("recommend_when".into(), json!(when));
    }
    said.insert("summary_line".into(), json!(hints.summary_line));
    said.insert("capability_tags".into(), json!(hints.capability_tags));
    said.extend(usage_hints(entry, true));
    if let Some(node) = agent_managed_node(entry) {
        said.insert("agent_managed_node".into(), node);
    }
    said
}

/// An integration's examples and what to take care of, each only where its
/// manifest says any: for a suggestion ([`guidance`]) and a narrow catalog
/// lookup ([`CATALOG_NARROW_MOST`]). Where the hub offers no `renders`
/// ([`media_render::FEATURE`]), a note on their tools is left out: they
/// would be refused.
pub(super) fn usage_hints(entry: &Entry, renders: bool) -> serde_json::Map<String, Value> {
    let hints = &entry.manifest.agent_hints;
    let mut said = serde_json::Map::new();
    if !hints.quick_examples.is_empty() {
        said.insert("quick_examples".into(), json!(hints.quick_examples));
    }
    if let Some(files) = files_hint(entry) {
        said.insert("files".into(), json!(files));
    }
    let notes: Vec<&String> = hints.safety_notes.iter().filter(|note| renders || !media_render::names_render_tools(note)).collect();
    if !notes.is_empty() {
        said.insert("safety_notes".into(), json!(notes));
    }
    said
}

/// Which folder the file names in a program's examples are in, for one that
/// starts in the thread's or whose examples name a file
/// ([`names_a_file`]): an agent that gave the others a bare name would be told
/// there is no such file, or lose what they wrote.
pub(super) fn files_hint(entry: &Entry) -> Option<&'static str> {
    let runtime = &entry.manifest.runtime;
    if runtime.mode != RuntimeMode::Cli {
        return None;
    }
    match runtime.run_folder {
        Some(_) => Some("On its own machine it starts in this thread's folder, or the `folder` in it a call names. From elsewhere it starts in an empty one."),
        None => entry.manifest.agent_hints.quick_examples.iter().any(|example| names_a_file(example)).then_some("It starts in an empty folder: put full paths in place of the file names in these examples."),
    }
}

/// The endings of the files the built-ins' examples name. Known ones alone:
/// a dot is in a command (`render.frame`), a resource and a site's name too.
const EXAMPLE_FILES: &[&str] = &[
    "bam", "bib", "bru", "csv", "docx", "excalidraw", "exe", "fa", "fasta", "glb", "gltf", "html", "ipa", "ipynb", "jpg", "json", "kicad_pcb", "kicad_sch", "lean", "log", "md", "mmd", "mov", "mp3", "mp4", "ocio", "otio", "pdf", "png", "pptx", "py", "qmd", "rego",
    "sarif", "sol", "sql", "step", "stl", "svg", "tape", "tar", "tex", "tiff", "toml", "txt", "typ", "wav", "webp", "xlsx", "xml", "yaml", "yar", "yml", "zip",
];

/// Whether an example command names a file or a folder beside it
/// (`report.pdf`, `-o=out.png`, `./rules`), as opposed to a full path or an
/// address.
pub(super) fn names_a_file(example: &str) -> bool {
    example.split([' ', '=', ';', '\'', '"']).any(|word| {
        let beside = !word.contains("://") && !word.starts_with(['/', '~', '$']);
        word.starts_with("./") || (beside && word.rsplit_once('.').is_some_and(|(stem, end)| !stem.is_empty() && EXAMPLE_FILES.contains(&end)))
    })
}

/// How an agent makes a server through a cloud, VPS or hypervisor
/// integration and attaches it as an Agent-Managed node
/// (`agent_hints.agent_managed_node`, wiki
/// `architecture/agent-managed-cloud-nodes`), whole, for
/// `integration_suggest` and `integration_catalog`. None where the
/// manifest says nothing, or says it is not supported.
pub fn agent_managed_node(entry: &Entry) -> Option<Value> {
    entry.manifest.agent_hints.agent_managed_node.as_ref().filter(|node| node.supported).map(|node| json!(node))
}

/// The catalog's marker that an integration can make an Agent-Managed
/// node: its transports alone (`{"transports": ["ssh_tunnel", ...]}`).
/// The catalog stays compact (its note alone); `integration_suggest`
/// ([`guidance`]) says how in full. None where [`agent_managed_node`] is.
pub fn agent_managed_node_marker(entry: &Entry) -> Option<Value> {
    entry.manifest.agent_hints.agent_managed_node.as_ref().filter(|node| node.supported).map(|node| json!({ "transports": node.transports }))
}

/// What the catalog says of each beside [`described`]: its display name,
/// when to reach for it (its summary line where it says nothing) and, for a
/// cloud integration, that it can make an Agent-Managed node, by its
/// transports alone ([`agent_managed_node_marker`]).
pub fn catalog_note(entry: &Entry) -> serde_json::Map<String, Value> {
    let mut said = serde_json::Map::new();
    if let Some(display) = entry.manifest.display_name.as_deref().filter(|d| !d.trim().is_empty()) {
        said.insert("display_name".into(), json!(display));
    }
    said.insert("recommend_when".into(), json!(entry.recommend_when().unwrap_or(&entry.manifest.agent_hints.summary_line)));
    if let Some(marker) = agent_managed_node_marker(entry) {
        said.insert("agent_managed_node".into(), marker);
    }
    said
}

/// Whether an integration has every word of a catalog query, each whole
/// or a form of it ([`stem`]), a word of a many-word alias included; a
/// one-letter piece ("owner's" `s`) is no word. A query with no word left
/// (stop words alone) matches nothing.
pub fn matches_query(words: &Words, query: &str) -> bool {
    let asked: Vec<String> = query_words(query).filter(|w| w.chars().count() >= 2).collect();
    !asked.is_empty() && asked.iter().all(|w| words.has(&stem(w)) || words.called.contains(w))
}

/// The integrations of `catalog` a task fits, best first, at most
/// [`SUGGEST_MOST`]: what `integration_suggest` names. One it is not
/// named for must weigh [`FIT_LEAST`] without its category and shelf
/// words. Ties go to the one a word of the task is the name of ("email my
/// representative about a bill" is Emails'), then the one with more of the
/// task's words (its category and shelf aside), then the one it names, then
/// a law of a place the task names ([`Words::places`]: "the Congressional
/// Record" is GovInfo's, never a call recorder's), then the one with more of
/// them among its tags and note, then the one with more of them among its
/// names and tags as written, not as a form ("to-do" is Todoist's tag;
/// "printer" is only a form of OpenSCAD's "printing"), then the one whose
/// rarest name or tag the task says fewer integrations claim ("subtitles" is
/// FFmpeg's alone, "video" many tools'), then by id. The laws among them
/// then take their places in their own order ([`seat_laws`]). Where the task
/// names one outright, those that fit it only by words that one has too are
/// left out ([`adds_nothing`]: "message someone on Telegram" is no
/// property manager's, for all its "guest messaging"). The task is read
/// once, and each entry's words are read once per catalog.
pub fn rank<'a>(catalog: &'a Catalog, task: &str) -> Vec<(usize, &'a Entry)> {
    rank_among(catalog, task, |_| true)
}

/// [`rank`] without the built-ins held back
/// ([`HIDDEN_BUILT_IN_INTEGRATIONS`]), left out before the cut so none takes
/// the place of one that can be offered.
pub fn rank_offered<'a>(catalog: &'a Catalog, task: &str) -> Vec<(usize, &'a Entry)> {
    rank_among(catalog, task, |e| !is_hidden_built_in(&e.id))
}

pub(super) fn rank_among<'a>(catalog: &'a Catalog, task: &str, offered: impl Fn(&Entry) -> bool) -> Vec<(usize, &'a Entry)> {
    let asked = Asked::new(task);
    let claims = |words: &Words, w: &String| words.named.contains(w) || words.tagged.contains(w);
    let claimed: BTreeMap<&String, usize> = asked.unique.iter().map(|w| (w, catalog.all_words().values().filter(|words| claims(words, w)).count())).collect();
    let raw: std::collections::BTreeSet<&String> = asked.raw.iter().collect();
    let mut ranked: Vec<Ranked> = catalog
        .iter()
        .filter(|entry| offered(entry))
        .filter_map(|entry| {
            let words = catalog.words(&entry.id)?;
            Some(Ranked {
                fit: fit_words(words, &asked)?,
                called: words.names.iter().any(|name| asked.raw.iter().any(|w| is_task_word(w) && same_number(w, name))),
                placed: !words.places.is_disjoint(&asked.places),
                written: raw.iter().filter(|w| words.written.contains(**w)).count(),
                rarest: claimed.iter().filter(|(w, _)| claims(words, w)).map(|(_, n)| *n).min().unwrap_or(usize::MAX),
                places: &words.places,
                entry,
            })
        })
        .filter(|one| one.fit.named || one.fit.score - one.fit.shelf >= FIT_LEAST)
        .collect();
    // One the task names counts though it cannot be offered: what only says
    // the words beside its name is no stand-in for it.
    let named: Vec<&Words> = catalog.all_words().values().filter(|words| fit_words(words, &asked).is_some_and(|fit| fit.named)).collect();
    if !named.is_empty() {
        ranked.retain(|one| one.fit.named || one.called || one.fit.phrased || !catalog.words(&one.entry.id).is_some_and(|words| adds_nothing(words, &named, &asked)));
    }
    ranked.sort_by(|a, b| {
        let order = b.fit.score.cmp(&a.fit.score).then(b.called.cmp(&a.called)).then(b.fit.matched.cmp(&a.fit.matched)).then(b.fit.named.cmp(&a.fit.named)).then(b.placed.cmp(&a.placed));
        order.then(b.fit.tagged.cmp(&a.fit.tagged)).then(b.written.cmp(&a.written)).then(a.rarest.cmp(&b.rarest)).then_with(|| a.entry.id.cmp(&b.entry.id))
    });
    seat_laws(&asked, &mut ranked);
    ranked.truncate(SUGGEST_MOST);
    ranked.into_iter().map(|one| (one.fit.score, one.entry)).collect()
}

/// Whether an integration the task does not name fits it only by words that
/// those it does name (`named`) have too, none of them their name: it then
/// answers nothing the named ones do not ("message someone on Telegram":
/// Hospitable has only "message"). One with a word of its own stays
/// ("send a Telegram reminder from my calendar"), as does one that says it
/// works with the named one's name ("check my emails": a mail provider's
/// own integration).
fn adds_nothing(words: &Words, named: &[&Words], asked: &Asked) -> bool {
    let has = |words: &Words, w: &str| words.weight(w) > CATEGORY_WEIGHT;
    let a_name = |w: &String| named.iter().any(|one| one.identity.iter().any(|known| says(&asked.raw, &known.words) && known.words.iter().any(|part| stem(part) == *w)));
    asked.unique.iter().filter(|w| has(words, w)).all(|w| !a_name(w) && named.iter().any(|one| has(one, w)))
}

/// An integration that fits a task, with what [`rank`] sorts it by.
#[derive(Clone, Copy)]
struct Ranked<'a> {
    fit: Fit,
    /// A word of the task is its one-word id or name as written
    /// ([`Words::names`]), or its plural or singular.
    called: bool,
    /// The task names a place it reads the law of.
    placed: bool,
    written: usize,
    rarest: usize,
    places: &'a std::collections::BTreeSet<&'static str>,
    entry: &'a Entry,
}

/// Reorders the laws of their own places ([`Words::places`]) among the
/// positions they hold, every other integration left where it is.
/// "Federal" with no place named is US law ([`Asked::federal`]): where one of
/// the US fits, any other country's comes after it ("the federal statute that
/// governs my retirement plan" is GovInfo's before Australia's), still
/// offered, unless the task names it or says a phrase of it whole ("Criminal
/// Code" is Canada's). Then, of two US laws that weigh the same, first the
/// one with more of the task's words among its names and tags: "federal court
/// opinions" are CourtListener's ("courts", "opinions") before GovInfo's,
/// which only mentions them. Never so between countries: "research
/// legislation on tax rules" would be five other countries' ("research" and
/// "legislation" are their tags), GovInfo cut.
fn seat_laws(asked: &Asked, ranked: &mut [Ranked]) {
    let seats: Vec<usize> = (0..ranked.len()).filter(|&at| !ranked[at].places.is_empty()).collect();
    let mut laws: Vec<Ranked> = seats.iter().map(|&at| ranked[at]).collect();
    let home = asked.federal && laws.iter().any(|law| law.places.contains("us"));
    let elsewhere = |law: &Ranked| home && !law.places.contains("us") && !law.fit.named && !law.fit.phrased;
    laws.sort_by_key(|law| (elsewhere(law), std::cmp::Reverse(law.fit.score)));
    let ours: Vec<usize> = (0..laws.len()).filter(|&at| laws[at].places.contains("us")).collect();
    let mut us: Vec<Ranked> = ours.iter().map(|&at| laws[at]).collect();
    us.sort_by_key(|law| std::cmp::Reverse((law.fit.score, law.fit.own)));
    for (at, law) in ours.into_iter().zip(us) {
        laws[at] = law;
    }
    for (at, law) in seats.into_iter().zip(laws) {
        ranked[at] = law;
    }
}

/// What holds a connection none of whose profiles is usable, the one the
/// owner fixes first: a sign-in that ended (`signed_out`), else a
/// machine's permission taken back (`permission`), else its program gone
/// (`not_installed`), else a vault locked (`locked`).
pub(super) fn blocked_by(states: &[pill_proto::ProfileAuthState]) -> &'static str {
    use pill_proto::ProfileAuthState as S;
    if states.contains(&S::Expired) {
        "signed_out"
    } else if states.contains(&S::PermissionRevoked) {
        "permission"
    } else if states.contains(&S::MissingBinary) {
        "not_installed"
    } else if states.contains(&S::Locked) {
        "locked"
    } else {
        "signed_out"
    }
}

/// What a suggestion says to do next of one the thread is given whose every
/// use cannot run now (signed out, the vault locked).
pub(super) const UNAVAILABLE_NEXT: &str = "it is given to this thread but cannot run now: suggest the owner put right what `unavailable` says, in plain words; no access request is needed";

/// What a suggestion says to do next: an MCP server it may use, through
/// its MCP tools; any other, through `integration_exec`. A thread in an
/// Isolated VM (`in_vm`) is named no test: it is refused one
/// (`tools::VM_HELD`).
pub(super) fn next_step(entry: &Entry, one: &Value, in_vm: bool) -> &'static str {
    if one["usable"].as_array().is_some_and(|u| !u.is_empty()) {
        if is_mcp(entry) { "use it through its MCP tools" } else { "use it: `integration_exec`" }
    } else if one["unavailable"].as_array().is_some_and(|u| !u.is_empty()) {
        UNAVAILABLE_NEXT
    } else if one["state"] == "not_checked" && in_vm {
        "it is connected but not checked yet: suggest the owner run Test connection in Settings, in plain words"
    } else if one["state"] == "not_checked" {
        "it is connected but not checked yet: `integration_profile_test`, or suggest the owner run Test connection in Settings, in plain words"
    } else if one["state"] == "not_ready" {
        match one["blocked"].as_str() {
            Some("permission") => "its machine took back a permission it needs: suggest the owner allow it again in Settings, in plain words",
            Some("not_installed") => "its program is not installed on the machine that keeps it: suggest the owner install it again in Settings, in plain words",
            Some("locked") => "its vault is locked: suggest the owner unlock it, in plain words",
            _ => "no profile of it is signed in: suggest the owner sign one in again in Settings, in plain words",
        }
    } else if one["connected"] == true && one["remote_ok"] != true {
        "it runs only on the machine that keeps it: a thread there may use it"
    } else if one["connected"] == true {
        "ask for it: `integration_request_access`"
    } else {
        "suggest connecting it to the owner, in plain words"
    }
}

/// What a suggestion says to do next ([`next_step`]), where a thread on the
/// machine that keeps it (`on_host`), given nothing of it, may still ask for
/// it; one it is given that cannot run now is never sent to ask.
pub(super) fn suggest_next(entry: &Entry, one: &Value, on_host: bool, in_vm: bool) -> &'static str {
    if on_host && one["connected"] == true && one["usable"].as_array().is_some_and(Vec::is_empty) && one.get("unavailable").is_none() {
        "ask for it: `integration_request_access`"
    } else {
        next_step(entry, one, in_vm)
    }
}

/// [`next_step`] of one whose access could not be read
/// ([`Described::unread`]): asking for more of it would not mend that.
const ACCESS_UNREAD_NEXT: &str = "what you may use of it could not be read from the record: tell the owner, in plain words, that the hub's log says why";

/// `integration_suggest`.
pub(super) async fn suggest(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let found = suggested_for(way, thread, args).await?;
    say_suggestion(way, thread, args, &found);
    let Suggested { rows, unread, dismissed, best_unread } = found;
    let mut said = json!({ "suggestions": rows });
    // The card of a direct call reads this answer alone (`readSuggestion`):
    // it is told which not to offer, as [`suggestion_entry`] is, before
    // anything a harness may cut ([`not_offered_first`]).
    if !unread.is_empty() {
        said["unreadable"] = json!(unread);
    }
    if !dismissed.is_empty() {
        said["dismissed"] = json!(dismissed);
    }
    // The best fit is not among the rows then, so the first of them is not
    // it: said, as the card could not tell that from one further down left out.
    if best_unread {
        said["best_unreadable"] = json!(true);
    }
    Ok(said)
}

/// What an agent is told to do next of one not connected that a member said
/// Not now to in its thread (`integration.suggest_dismiss`).
const DISMISSED_NEXT: &str = "the owner said Not now to connecting it in this thread: carry on without it and don't suggest it here again (if they ask for it later, it is connected in Settings, Integrations)";

/// What [`suggest`] found for a task.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Suggested {
    /// What it answers with, the best fit first.
    pub rows: Vec<Value>,
    /// The ids of those that would be suggested, or that the agent named,
    /// left out as their own rows do not read.
    pub unread: BTreeSet<String>,
    /// The ids of those suggested, or that the agent named, a member said
    /// Not now to in this thread ([`Thread::suggestions_dismissed`]): none is
    /// offered there again.
    pub dismissed: BTreeSet<String>,
    /// The best fit for the task is one of `unread`, so the first of `rows`
    /// is a weaker one: never offered in its place.
    pub best_unread: bool,
}

/// What [`suggest`] answers with and offers.
pub(super) async fn suggested_for(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Suggested, String> {
    let task = text_arg(args, "task").ok_or("say the `task`")?.to_owned();
    // The built-ins and the owner's approved plugins: one in test, or held
    // back, is never suggested.
    let known = way.custom_plugins.for_agents();
    let code_sign_in = way.offers_feature(CODE_SIGN_IN);
    let connected = connected_ids(way, &known, code_sign_in).await?;
    let renders = way.offers_feature(media_render::FEATURE);
    let leases = way.offers_feature(vault_lease::FEATURE);
    // Where drafts are not offered, what is said of one says nothing of them.
    let drafts = way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE);
    let said = |entry: &Entry| if drafts { entry.clone() } else { outward_email_cal::before_drafts(entry).into_owned() };
    let ranked: Vec<(usize, Entry)> = rank_among(&known, &task, |e| !is_withheld_built_in(&e.id, |feature| way.offers_feature(feature)) && told_of(e, code_sign_in, &connected)).into_iter().map(|(score, e)| (score, said(e))).collect();
    // Those the agent named that were not ranked: whether each reads is
    // looked at all the same, as its card would offer to connect it.
    let named: BTreeMap<String, Entry> = named_integrations(args).iter().filter_map(|id| known.get(&id_as_kept(id))).filter(|e| !ranked.iter().any(|(_, ranked)| ranked.id == e.id)).map(|e| (e.id.clone(), e.clone())).collect();
    let asked_for: BTreeSet<String> = ranked.iter().map(|(_, e)| e.id.clone()).chain(named_integrations(args).iter().map(|id| id_as_kept(id))).collect();
    let (id, now) = (thread.clone(), way.clock.now());
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone());
    way.record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            let runtime = crate::access_policy::runtime_of(store, &row)?;
            let in_vm = crate::file_write::runs_in_vm(store, &row)?;
            let to = DescribedTo { store, row: Some(&row), runtime: runtime.as_ref(), tokens: Some(&tokens), now };
            let (mut uses, mut out, mut unread) = (None, Vec::new(), BTreeSet::new());
            let dismissed: BTreeSet<String> = row.suggestions_dismissed.iter().filter(|id| asked_for.contains(*id)).cloned().collect();
            for entry in named.values() {
                if listed_rows_of(store, entry, &id)?.is_none() {
                    unread.insert(entry.id.clone());
                }
            }
            for (_, entry) in &ranked {
                let Some((connection, profiles)) = listed_rows_of(store, entry, &id)? else {
                    unread.insert(entry.id.clone());
                    continue;
                };
                let Described { said: mut one, unread: access_unread } = described_with_use(&to, &mut uses, entry, connection.as_slice(), &profiles)?;
                // A thread on the machine that keeps it may still ask.
                let on_host = matches!(runtime.as_ref(), Some(EffectiveRuntime::Node { node }) if hosts_of(connection.as_slice(), &profiles, &entry.id, None).contains(node));
                // A Not now was to connecting it: one connected since and not
                // ready (`state`) is said to be that.
                let next = if access_unread {
                    ACCESS_UNREAD_NEXT
                } else if dismissed.contains(&entry.id) && !said_connected(&one) && one.get("state").is_none() {
                    DISMISSED_NEXT
                } else {
                    suggest_next(entry, &one, on_host, in_vm)
                };
                one["next"] = json!(next);
                if let Some(fields) = one.as_object_mut() {
                    fields.extend(guidance(entry));
                    if !renders {
                        fields.remove("safety_notes");
                        fields.extend(usage_hints(entry, renders));
                    }
                    if !leases {
                        vault_lease::leave_out_unlock(fields);
                    }
                }
                out.push(one);
            }
            let best_unread = ranked.first().is_some_and(|(_, entry)| unread.contains(&entry.id));
            Ok(Some(Suggested { rows: out, unread, dismissed, best_unread }))
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("there is no thread {thread}"))
}

/// A number for each suggestion said into a transcript in this run of the
/// hub, so no two share a key.
static SUGGEST_ENTRY_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The id a suggestion's argument or answer names an integration by.
fn suggested_id(v: &Value) -> Option<String> {
    let id = match v {
        Value::String(id) => Some(id.as_str()),
        _ => ["id", "integration", "catalog_id"].iter().find_map(|key| v.get(*key).and_then(Value::as_str)),
    };
    id.map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned)
}

/// The integrations an agent named itself in a suggestion (`integrations` or
/// `integration`), once each, as it wrote them.
fn named_integrations(args: &Value) -> Vec<String> {
    let listed: Vec<&Value> = match args.get("integrations").or_else(|| args.get("integration")) {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(one @ Value::String(_)) => vec![one],
        _ => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for id in listed.into_iter().filter_map(suggested_id) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Whether a suggestion is said to be connected already.
fn said_connected(one: &Value) -> bool {
    one.get("connected") == Some(&Value::Bool(true))
}

/// The transcript entry of a suggestion (`integration_suggest`), offering
/// what the card of a direct call offers (`readSuggestion` in the client's
/// `ThreadSuggestCard.tsx`, which this must agree with in every case), so a
/// call from inside a Code Mode script shows the same card: the integrations
/// the agent named ([`named_integrations`]), else the best fit alone, where it
/// is not connected. A ranked list is the catalog's guess, not the agent's
/// ask: where its best fit is connected the task has what it needs, and a
/// weaker one further down is never offered in its place ("message someone on
/// Telegram", Telegram connected, asks for no other). One held back
/// ([`is_withheld_built_in`]; `offers` as there) is never shown, though the
/// agent named it; nor is one whose own connection or profiles do not read
/// ([`Suggested::unread`]): it may be connected, and is none to connect, and
/// where it is the best fit no weaker one is offered in its place
/// ([`Suggested::best_unread`]); nor one a member said Not now to in this
/// thread ([`Suggested::dismissed`]). Its reason is the agent's own words
/// (`reason`, else `task`, else `summary`). None where there is nothing to
/// offer.
pub(super) fn suggestion_entry(args: &Value, found: &Suggested, offers: impl Fn(&str) -> bool) -> Option<pill_proto::transcript::EntryBody> {
    let left_out = |id: &str| {
        let id = id_as_kept(id);
        found.unread.contains(&id) || found.dismissed.contains(&id)
    };
    let mut named = named_integrations(args);
    let (integrations, connected) = if named.is_empty() {
        let best = found.rows.first().filter(|one| !found.best_unread && !said_connected(one)).and_then(suggested_id).filter(|id| !left_out(id))?;
        (vec![best], Vec::new())
    } else {
        named.retain(|id| !is_withheld_built_in(id, &offers) && !left_out(id));
        // Only ones held back, not read or dismissed: no card, never another
        // in their place.
        if named.is_empty() {
            return None;
        }
        let connected = found.rows.iter().filter(|one| said_connected(one)).filter_map(suggested_id).filter(|id| named.contains(id)).collect();
        (named, connected)
    };
    let reason = ["reason", "task", "summary"].iter().find_map(|key| args.get(*key).and_then(Value::as_str)).unwrap_or_default().trim().to_owned();
    Some(pill_proto::transcript::EntryBody::IntegrationSuggest { integrations, connected, reason, state: Some("open".into()) })
}

/// Says a suggestion into the calling thread's transcript as an entry of
/// its own, so its card shows with what it named whether the agent called
/// the tool directly or from inside a Code Mode script (whose calls the
/// thread never shows as tool calls of their own). Only on what runs the
/// thread, where that reads such an entry
/// ([`pill_proto::wire::INTEGRATION_SUGGEST_ENTRY_FEATURE`]) and takes the
/// hub's entries ([`crate::consult::send_thread_entry`]): an older node
/// would not read the frame at all. Anywhere else the call's answer is all
/// there is, as before.
fn say_suggestion(way: &WayIn, thread: &ThreadId, args: &Value, found: &Suggested) {
    let Some(entry) = suggestion_entry(args, found, |feature| way.offers_feature(feature)) else { return };
    let Some(nodes) = way.places.nodes.get() else { return };
    let Some(runner) = way.transcripts.view(thread).and_then(|view| view.runner()) else { return };
    if !nodes.says(&runner, pill_proto::wire::INTEGRATION_SUGGEST_ENTRY_FEATURE) {
        return;
    }
    let now = way.clock.now();
    let key = format!("integration_suggest:{now}.{}", SUGGEST_ENTRY_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    // Where the thread's runner takes no entries of the hub's, nothing is
    // sent: the call's answer is all there is.
    let _ = crate::consult::send_thread_entry(nodes, &way.record, &way.transcripts, thread, &key, false, entry);
}
