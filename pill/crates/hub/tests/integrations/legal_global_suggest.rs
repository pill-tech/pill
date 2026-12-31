//! `integration_suggest` for the eleven worldwide legal built-ins
//! (`dev.pill.gleif` ... `dev.pill.uruguay-impo`), ranked against the
//! bundled catalog exactly as the tool ranks them ([`rank`]). Each built-in
//! leads for the way people ask for it (demonyms and flagship laws
//! included); CourtListener keeps US courts; and what a built-in's note
//! says it is not for ("Not court decisions", "Never state law") is never
//! matched, so those tasks never offer it first.
//!
//! Kept apart from `integrations_suggest.rs` so the two files never
//! conflict. Run with `cargo test -p pill-hub --test integrations legal_global_suggest::`.

use std::path::{Path, PathBuf};

use pill_hub::integrations::{fits_when, not_for, rank, Catalog, FIT_LEAST, SUGGEST_MOST};

const LEGAL: [&str; 11] = ["gleif", "women-business-law", "eur-lex", "european-law", "uk-legislation", "canada-laws", "australia-legislation", "japan-laws", "korea-law", "taiwan-laws", "uruguay-impo"];

fn bundled() -> Catalog {
    let plugins: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let catalog = Catalog::load(&plugins);
    assert!(catalog.skipped().is_empty(), "every bundled integration reads: {:?}", catalog.skipped());
    for id in LEGAL {
        assert!(catalog.get(id).is_some(), "{id} is bundled");
    }
    catalog
}

fn ranked(catalog: &Catalog, task: &str) -> Vec<(String, usize)> {
    rank(catalog, task).into_iter().map(|(score, e)| (e.id.clone(), score)).collect()
}

/// A task, and the built-in that must rank first for it.
const GOLDEN: &[(&str, &str)] = &[
    ("look up a company's legal entity identifier", "gleif"),
    ("KYC check on a counterparty LEI", "gleif"),
    ("compare women's legal rights scores across economies", "women-business-law"),
    ("World Bank Women, Business and the Law parenthood score for Kenya", "women-business-law"),
    ("find the GDPR regulation by its CELEX number", "eur-lex"),
    ("EU directives on artificial intelligence", "eur-lex"),
    ("German Basic Law article 1", "european-law"),
    ("Spanish constitution", "european-law"),
    ("Austrian civil code ABGB", "european-law"),
    ("Polish Journal of Laws", "european-law"),
    ("Irish Act of 2024", "european-law"),
    ("Finnish constitution in Swedish", "european-law"),
    ("German law on data protection", "european-law"),
    ("Polish law on employment contracts", "european-law"),
    ("polish law on employment contracts", "european-law"),
    ("Spanish law on residential tenancies", "european-law"),
    ("read section 1 of the UK Equality Act 2010", "uk-legislation"),
    ("British statutory instruments on money laundering", "uk-legislation"),
    ("Northern Ireland legislation on abortion", "uk-legislation"),
    ("Canadian Criminal Code section 91", "canada-laws"),
    ("Australian Privacy Act 1988", "australia-legislation"),
    ("Japanese constitution article 9", "japan-laws"),
    ("Korean constitution article 1", "korea-law"),
    ("Taiwan personal data protection act", "taiwan-laws"),
    ("Uruguayan law 18331 article 1", "uruguay-impo"),
    // US courts stay CourtListener's.
    ("case law search for court opinions on fair use", "courtlistener"),
    ("search US court opinions and dockets", "courtlistener"),
    ("find US court records for a wrongful termination case", "courtlistener"),
    ("Norwegian law on inheritance", "european-law"),
    // "Find" and "read" say nothing of whose law it is, and "federal" with no
    // place named is the United States.
    ("find case law on fair use", "courtlistener"),
    ("find the text of public law 117-58", "govinfo"),
    ("read public law 117-58", "govinfo"),
    ("find the federal statute that governs my retirement plan", "govinfo"),
    ("find federal regulations on my small business", "govinfo"),
    ("federal statutes on wiretapping", "govinfo"),
    ("federal court opinions on qualified immunity", "courtlistener"),
    // Another country's federal law, named or by its own code, stays its.
    ("Australian federal statute on retirement plans", "australia-legislation"),
    ("Canadian federal regulations on small business", "canada-laws"),
    ("federal Criminal Code on wire fraud", "canada-laws"),
    ("German federal law on data protection", "european-law"),
    // "Polish" joined to a law of no place the table names.
    ("Polish and English contract law", "european-law"),
    ("compare Polish and English employment law", "european-law"),
    ("Polish and English statutes on data protection", "european-law"),
    ("Polish and international tax law", "european-law"),
    ("Polish and foreign statutes on inheritance", "european-law"),
    ("Polish or New York contract law", "european-law"),
    // A text of Polish law is of Poland.
    ("Polish law summary", "european-law"),
    ("Polish statute summary", "european-law"),
    ("Polish employment act summary", "european-law"),
    ("summarize the polish law report", "european-law"),
    ("polish statutes report", "european-law"),
    ("polish court opinion summary", "courtlistener"),
    ("polish and local copy in my case law summary", "courtlistener"),
    // "The polish pass" is no Poland's.
    ("do the polish pass on my case law summary", "courtlistener"),
    ("run the polish round on the court opinion brief", "courtlistener"),
    // "Research" and "legislation" are other countries' tags: they never put
    // five of them before US law, and it out of the cut.
    ("research legislation on tax rules", "govinfo"),
    ("research legislation on debt collection notices", "govinfo"),
    // "Search" and "read" count for US law, and for a place the task names.
    ("search US cases on fair use", "courtlistener"),
    ("search cases on qualified immunity", "courtlistener"),
    ("search for cases on wrongful termination in California", "courtlistener"),
    ("read the case Miranda v. Arizona", "courtlistener"),
    ("read filings in the Google antitrust case", "courtlistener"),
    ("read article 5 of the Polish constitution", "european-law"),
];

#[test]
fn each_legal_built_in_leads_for_how_people_ask_for_it() {
    let catalog = bundled();
    let mut missed = Vec::new();
    for (task, want) in GOLDEN {
        let ranked = ranked(&catalog, task);
        assert!(ranked.len() <= SUGGEST_MOST, "{task}: {} suggested", ranked.len());
        if ranked.first().map(|(id, _)| id.as_str()) != Some(*want) {
            missed.push(format!("{task:?}: want {want}, ranked {ranked:?}"));
        }
    }
    assert!(missed.is_empty(), "{} of {} legal golden tasks missed:\n{}", missed.len(), GOLDEN.len(), missed.join("\n"));
    // Every one of the eleven has a golden task of its own.
    for id in LEGAL {
        assert!(GOLDEN.iter().any(|(_, want)| *want == id), "{id} has a golden task");
    }
}

/// A task a built-in's note rules out ("Not court decisions"), and that
/// built-in: never offered first for it, and never weighing more than it
/// would on its plain shelf words.
const RULED_OUT: &[(&str, &str)] = &[
    ("check the court records", "gleif"),
    ("check the court records", "women-business-law"),
    ("local rules of the district court", "taiwan-laws"),
    ("Korean Supreme Court decisions on defamation", "korea-law"),
    ("Japanese court decisions on privacy", "japan-laws"),
    ("Taiwan case law on defamation", "taiwan-laws"),
    ("Ontario provincial law on residential tenancies", "canada-laws"),
    ("New South Wales state law on strata schemes", "australia-legislation"),
    ("crawl the site and download every page", "uruguay-impo"),
    ("search the site for broken links", "uruguay-impo"),
];

#[test]
fn what_a_legal_built_in_is_not_for_never_offers_it_first() {
    let catalog = bundled();
    let mut wrong = Vec::new();
    for (task, id) in RULED_OUT {
        let ranked = ranked(&catalog, task);
        if ranked.first().is_some_and(|(first, _)| first == id) {
            wrong.push(format!("{task:?}: {id} first, ranked {ranked:?}"));
        }
        // Where it is offered at all, it is on a bare shelf or tag word, never
        // on the words its note rules out.
        if let Some((_, score)) = ranked.iter().find(|(other, _)| other == id) {
            if *score > FIT_LEAST {
                wrong.push(format!("{task:?}: {id} weighs {score}, past {FIT_LEAST}, ranked {ranked:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each note's boundaries are clauses the hub reads as "not for": none of
/// their words is matched, and each names CourtListener for US courts.
#[test]
fn each_note_says_its_boundaries_in_clauses_the_hub_never_matches() {
    let catalog = bundled();
    for id in LEGAL {
        let entry = catalog.get(id).unwrap();
        let note = entry.manifest.agent_hints.recommend_when.as_deref().expect("recommend_when");
        let excluded: Vec<&str> = not_for(note).collect();
        assert!(excluded.iter().any(|clause| clause.contains("CourtListener")), "{id}: a Not/Never clause names CourtListener: {excluded:?}");
        for clause in fits_when(note) {
            let lower = format!(" {} ", clause.to_lowercase());
            assert!(!lower.contains("courtlistener"), "{id}: a matched clause names CourtListener: {clause:?}");
            for word in [" not ", " never ", " no "] {
                assert!(!lower.contains(word), "{id}: a matched clause rules something out ({word:?}): {clause:?}");
            }
        }
    }
}

/// Everyday tasks that say a nationality, a language or a common word one
/// of the eleven also carries ("polish", "Korean", "federal",
/// "constitution"): no legal built-in is offered for them. A demonym is a
/// phrase tag ("polish-law"), counted only whole.
const EVERYDAY: &[&str] = &[
    "polish this paragraph",
    "learn Korean vocabulary every day",
    "Canadian weather forecast for Toronto",
    "European football results this weekend",
    "Irish whiskey tasting notes",
    "British pound to euro exchange rate",
    "translate this email into Spanish",
    "German translation of the user manual",
    "Australian dollar exchange rate",
    "convert this Danish CSV export",
    "what does the US constitution say about free speech",
    "Hong Kong Basic Law article 23",
    // A demonym or language alone is no law, nor two of them.
    "translate the menu into Japanese",
    "translate this memo into Taiwanese Chinese",
    "translate this Polish text into German",
    "Japanese and Korean vocabulary flashcards",
    "Japan travel itinerary for two weeks",
];

#[test]
fn everyday_tasks_never_offer_a_legal_built_in() {
    let catalog = bundled();
    let mut wrong = Vec::new();
    for task in EVERYDAY {
        let ranked = ranked(&catalog, task);
        let legal: Vec<&(String, usize)> = ranked.iter().filter(|(id, _)| LEGAL.contains(&id.as_str())).collect();
        if !legal.is_empty() {
            wrong.push(format!("{task:?}: offers {legal:?}, ranked {ranked:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each law built-in of its own places reads them off its names, tags and
/// aliases, never its prose ("in Chinese" is a language); one of no one
/// place has none.
#[test]
fn each_law_built_in_knows_its_places() {
    let catalog = bundled();
    for (id, places) in [
        ("eur-lex", &["eu"][..]),
        ("european-law", &["at", "de", "dk", "es", "fi", "ie", "no", "pl", "se"][..]),
        ("uk-legislation", &["uk"][..]),
        ("canada-laws", &["ca"][..]),
        ("australia-legislation", &["au"][..]),
        ("japan-laws", &["jp"][..]),
        ("korea-law", &["kr"][..]),
        ("taiwan-laws", &["tw"][..]),
        ("uruguay-impo", &["uy"][..]),
        ("courtlistener", &["us"][..]),
        ("govinfo", &["us"][..]),
        ("gleif", &[][..]),
        ("women-business-law", &[][..]),
    ] {
        let known: Vec<&str> = catalog.words(id).unwrap_or_else(|| panic!("{id} is read")).places.iter().copied().collect();
        assert_eq!(known, places, "{id}");
    }
}

/// A law of other places than the task names is never offered: an
/// uncovered jurisdiction offers no other country's statutes nor US courts,
/// "US court records" no EU law, and a member state's law still offers EU
/// law (EUR-Lex) but never European National Law, which reads nine other
/// countries.
#[test]
fn a_law_of_other_places_is_never_offered() {
    let catalog = bundled();
    let national = |ranked: &[(String, usize)]| -> Vec<String> {
        ranked.iter().filter(|(id, _)| catalog.words(id).is_some_and(|words| !words.places.is_empty())).map(|(id, _)| id.clone()).collect()
    };
    for task in [
        "Singapore law article 5",
        "Brazilian law on data protection",
        "Indian Penal Code section 302",
        "Indian Contract Act section 10",
        "Indian Supreme Court judgments on privacy",
        "New Zealand privacy act",
        "New South Wales state law on strata schemes",
        // Places no law reads, named or not: only the words any law says.
        "Qatar law article 5",
        "Kazakhstan law article 5",
        "Serbian law article 5",
        "Lebanese law article 5",
        "Dubai labour law article 5",
        "Bangladesh labour law section 5",
        "employment law article 5",
        // North Korea is no South Korea.
        "North Korean criminal law",
    ] {
        let ranked = ranked(&catalog, task);
        assert!(national(&ranked).is_empty(), "{task:?}: offers {:?}, ranked {ranked:?}", national(&ranked));
    }
    let french = ranked(&catalog, "French law on data protection");
    assert_eq!(national(&french), ["eur-lex"], "{french:?}");
    let us = ranked(&catalog, "find US court records for a wrongful termination case");
    assert!(!us.iter().any(|(id, _)| id == "eur-lex"), "{us:?}");
    // "us" as a word is no place: EU law still fits.
    let help_us = ranked(&catalog, "help us find the GDPR regulation by its CELEX number");
    assert_eq!(help_us.first().map(|(id, _)| id.as_str()), Some("eur-lex"), "{help_us:?}");
    // Its own country's law, by demonym or name, still offers it first.
    for (task, want) in [("German law on data protection", "european-law"), ("Japanese constitution article 9", "japan-laws"), ("Taiwan personal data protection act", "taiwan-laws")] {
        let ranked = ranked(&catalog, task);
        assert_eq!(ranked.first().map(|(id, _)| id.as_str()), Some(want), "{task:?}: {ranked:?}");
        assert!(national(&ranked).iter().all(|id| id == want || id == "eur-lex"), "{task:?}: {ranked:?}");
    }
}

/// US law that says another place's word is still US law: federal Indian
/// law ("Indian Child Welfare Act", "Indian gaming", "Bureau of Indian
/// Affairs", "Indian Health Service") is never India's, New Mexico is a
/// state, and "polish" before "this", "it" or "the" is a verb, never
/// Poland, in any case. CourtListener (and GovInfo for a federal act or
/// rule) is still offered.
#[test]
fn us_law_that_says_another_place_still_offers_us_law() {
    let catalog = bundled();
    for task in [
        "find court opinions on the Indian Child Welfare Act",
        "Indian Gaming Regulatory Act court cases",
        "New Mexico court opinions on water rights",
        "polish this summary of court opinions on fair use",
        "Polish this summary of court opinions on fair use",
        "POLISH THIS SUMMARY OF COURT OPINIONS ON FAIR USE",
        "help me polish and shorten my summary of court opinions on fair use",
        "polish and tighten this summary of court opinions on fair use",
        "polish for clarity: summary of court opinions on fair use",
        "Indian Health Service court cases",
        "Indian Civil Rights Act court opinions",
    ] {
        let ranked = ranked(&catalog, task);
        assert!(ranked.iter().any(|(id, _)| id == "courtlistener"), "{task:?}: {ranked:?}");
    }
    // "polish" joined to another verb or a purpose, or before a noun of a
    // text, is still the verb: CourtListener first, GovInfo still offered.
    for task in [
        "help me polish and shorten my summary of court opinions on fair use",
        "polish and tighten this summary of court opinions on fair use",
        "polish for clarity: summary of court opinions on fair use",
        "polish legal brief citing court opinions on fair use",
        "Polish legal brief citing court opinions on fair use",
        "polish wording in my summary of court opinions on fair use",
    ] {
        let ranked = ranked(&catalog, task);
        assert_eq!(ranked.first().map(|(id, _)| id.as_str()), Some("courtlistener"), "{task:?}: {ranked:?}");
        assert!(ranked.iter().any(|(id, _)| id == "govinfo"), "{task:?}: {ranked:?}");
    }
    for task in ["Indian Gaming Regulatory Act court cases", "Bureau of Indian Affairs regulations in the CFR", "Indian Reorganization Act of 1934 public law"] {
        let ranked = ranked(&catalog, task);
        assert!(ranked.iter().any(|(id, _)| id == "govinfo"), "{task:?}: {ranked:?}");
    }
    // "Polish" before any other word is Poland, as written or not, and a
    // Polish text no law.
    for task in ["Polish law on employment contracts", "polish law on employment contracts", "polish constitution article 5", "Polish Journal of Laws", "Polish and German law on data protection"] {
        let ranked = ranked(&catalog, task);
        assert_eq!(ranked.first().map(|(id, _)| id.as_str()), Some("european-law"), "{task:?}: {ranked:?}");
    }
    let text = ranked(&catalog, "translate this Polish text into German");
    assert!(!text.iter().any(|(id, _)| LEGAL.contains(&id.as_str()) || id == "courtlistener" || id == "govinfo"), "{text:?}");
}

/// "Federal" alone puts US law first, and still offers another country's
/// federal law after it.
#[test]
fn federal_law_of_no_named_place_still_offers_other_countries_after_the_us() {
    let catalog = bundled();
    for (task, other) in [("find the federal statute that governs my retirement plan", "australia-legislation"), ("find federal regulations on my small business", "canada-laws")] {
        let ranked = ranked(&catalog, task);
        let at = |want: &str| ranked.iter().position(|(id, _)| id == want);
        assert!(at("govinfo").is_some() && at("govinfo") < at(other), "{task:?}: {ranked:?}");
    }
}

/// "Research the law on ..." names no place: US law is first and GovInfo
/// stays offered, never cut behind other countries' laws tagged "research".
/// Of the two US ones, CourtListener has more of its words as tags.
#[test]
fn researching_the_law_of_no_named_place_keeps_us_law_offered() {
    let catalog = bundled();
    for task in ["research the law on tenant notices", "research the law on my medical bill"] {
        let ranked = ranked(&catalog, task);
        assert_eq!(ranked.first().map(|(id, _)| id.as_str()), Some("courtlistener"), "{task:?}: {ranked:?}");
        assert!(ranked.iter().any(|(id, _)| id == "govinfo"), "{task:?}: {ranked:?}");
    }
}

/// "Northern Irish" is the UK, never Ireland: UK legislation first, and no
/// European National Law.
#[test]
fn northern_irish_law_is_the_uks() {
    let catalog = bundled();
    let ranked = ranked(&catalog, "Northern Irish law on abortion");
    assert_eq!(ranked.first().map(|(id, _)| id.as_str()), Some("uk-legislation"), "{ranked:?}");
    assert!(!ranked.iter().any(|(id, _)| id == "european-law"), "{ranked:?}");
}
