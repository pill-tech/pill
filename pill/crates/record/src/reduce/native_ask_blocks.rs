//! The record's own asks shown to be read (Asks v2, slice 3c): what a
//! pinned wiki page's change does to it, what an integration, a routine,
//! a rule or a role would be, a command word for word, a message as it
//! goes out, as review blocks on the ask's part (`ReviewBlock`), beside the
//! words the ask always had (`before`, `after`, `does`), which channels and
//! clients from before still read.
//!
//! Every builder here gives blocks that pass `check_ask_blocks`: each one
//! right, no more than a part shows, and within the bytes an ask holds.
//! Text too long is cut, saying so ("… (truncated)"), so a large page or
//! script never stops the ask being raised (`fit`).

use pill_proto::command::*;
use pill_proto::*;

/// Said where text was cut to fit.
pub(crate) const TRUNCATED: &str = "… (truncated)";
/// The most characters of one block's text kept before fitting.
const TEXT_MOST: usize = 64 * 1024;
/// The most characters of one fact's value.
const VALUE_MOST: usize = 600;
/// A value read as text, not a fact: on several lines, or this long.
const LONG: usize = 240;

/// The text cut to at most `most` characters (on a character's edge),
/// saying so when it is.
pub(crate) fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most).collect();
    if kept.contains('\n') {
        format!("{}\n{TRUNCATED}", kept.trim_end())
    } else {
        format!("{} {TRUNCATED}", kept.trim_end())
    }
}

/// Facts, one to a row, each with a note: rows with no value are left
/// out; none at all, no block.
pub(crate) fn facts(title: &str, rows: Vec<(String, String, String)>) -> Option<ReviewBlock> {
    let items: Vec<ReviewMetaItem> = rows
        .into_iter()
        .filter(|(label, value, _)| !label.trim().is_empty() && !value.trim().is_empty())
        .take(META_ITEMS_MOST)
        .map(|(label, value, note)| ReviewMetaItem { label: clip(label.trim(), 80), value: clip(value.trim(), VALUE_MOST), note: clip(note.trim(), VALUE_MOST) })
        .collect();
    (!items.is_empty()).then(|| ReviewBlock::Meta(ReviewMeta { title: title.to_owned(), items }))
}

/// Facts without notes.
pub(crate) fn meta(title: &str, rows: Vec<(&str, String)>) -> Option<ReviewBlock> {
    facts(title, rows.into_iter().map(|(label, value)| (label.to_owned(), value, String::new())).collect())
}

/// A change from one text to another, line by line; none when both are
/// empty or they are the same.
pub(crate) fn diff(title: &str, path: &str, before: &str, after: &str) -> Option<ReviewBlock> {
    if (before.trim().is_empty() && after.trim().is_empty()) || before == after {
        return None;
    }
    Some(ReviewBlock::Diff(ReviewDiff { title: title.to_owned(), path: path.to_owned(), before: clip(before, TEXT_MOST), after: clip(after, TEXT_MOST), ..Default::default() }))
}

/// Code or a command, as it is.
pub(crate) fn code(title: &str, path: &str, text: &str) -> Option<ReviewBlock> {
    (!text.trim().is_empty()).then(|| ReviewBlock::Code(ReviewCode { title: title.to_owned(), path: path.to_owned(), text: clip(text, TEXT_MOST), caption: String::new() }))
}

/// Words as they are said, with a line under them.
pub(crate) fn quote(title: &str, text: &str, caption: &str) -> Option<ReviewBlock> {
    (!text.trim().is_empty()).then(|| ReviewBlock::Quote(ReviewQuote { title: title.to_owned(), text: clip(text, TEXT_MOST), caption: clip(caption, VALUE_MOST), ..Default::default() }))
}

fn long(value: &str) -> bool {
    value.contains('\n') || value.chars().count() > LONG
}

/// What a setting's ask says, as the record built it: its fields kept apart
/// (a label and its value each, never words a thread wrote parsed back), or,
/// for a setting said in a line of its own, what it is now and would be.
pub(crate) enum Shown {
    Rows { before: Vec<(String, String)>, after: Vec<(String, String)> },
    Text { before: String, after: String },
}

/// Fields before and after, paired by label and by place: the second field
/// of a label with the second before it, so no field stands for another.
/// Each a fact with what it was; one long enough to be read as text, a diff
/// of its own.
pub(crate) fn change_rows(before: &[(String, String)], after: &[(String, String)]) -> Vec<ReviewBlock> {
    let nth = |rows: &[(String, String)], label: &str, n: usize| rows.iter().filter(|(l, _)| l == label).nth(n).map(|(_, v)| v.clone());
    let mut seen: Vec<(String, usize)> = Vec::new();
    let mut count = |label: &str| -> usize {
        match seen.iter_mut().find(|(l, _)| l == label) {
            Some((_, n)) => {
                *n += 1;
                *n - 1
            }
            None => {
                seen.push((label.to_owned(), 1));
                0
            }
        }
    };
    let mut items = Vec::new();
    let mut texts = Vec::new();
    let mut paired: Vec<(String, usize)> = Vec::new();
    for (label, now) in after {
        let n = count(label);
        paired.push((label.clone(), n));
        let then = nth(before, label, n);
        let shown = if label.is_empty() { "Change".to_owned() } else { label.clone() };
        // Long and said though it stays as it is: its text, as two that are
        // the same make no diff.
        if long(now) && then.as_ref() == Some(now) {
            texts.extend(quote(&shown, now, ""));
            continue;
        }
        if long(now) || then.as_deref().is_some_and(long) {
            texts.extend(diff(&shown, "", then.as_deref().unwrap_or(""), now));
            continue;
        }
        let note = match &then {
            Some(then) if then != now && !then.trim().is_empty() => format!("Was: {then}"),
            _ => String::new(),
        };
        items.push((shown, now.clone(), note));
    }
    // Fields it had that it would not: said as removed.
    let mut had: Vec<(String, usize)> = Vec::new();
    for (label, then) in before {
        let n = had.iter().filter(|(l, _)| l == label).count();
        had.push((label.clone(), n));
        if paired.iter().any(|(l, m)| l == label && *m == n) {
            continue;
        }
        let shown = if label.is_empty() { "Now".to_owned() } else { label.clone() };
        if long(then) && label.is_empty() {
            // What it is now, not a field that goes: its text, never a diff
            // that takes every word away.
            texts.extend(quote(&shown, then, ""));
        } else if long(then) {
            texts.extend(diff(&shown, "", then, ""));
        } else {
            items.push((shown, if label.is_empty() { then.clone() } else { "Removed".to_owned() }, if label.is_empty() { String::new() } else { format!("Was: {then}") }));
        }
    }
    facts("", items).into_iter().chain(texts).collect()
}

/// What a setting said in a line is now and would be: two facts, or a diff
/// when either is long.
pub(crate) fn change_text(before: &str, after: &str) -> Vec<ReviewBlock> {
    if long(before) || long(after) {
        return diff("The change", "", before, after).into_iter().collect();
    }
    meta("", vec![("Now", before.to_owned()), (if before.trim().is_empty() { "Would be" } else { "Then" }, after.to_owned())]).into_iter().collect()
}

/// Blocks fitted to what one part shows (`fit_to`, at most
/// `PART_BLOCKS_MOST`).
pub(crate) fn fit(blocks: impl IntoIterator<Item = ReviewBlock>) -> Vec<ReviewBlock> {
    fit_to(blocks, PART_BLOCKS_MOST)
}

/// Blocks fitted to what an option of a choice shows.
pub(crate) fn fit_option(blocks: impl IntoIterator<Item = ReviewBlock>) -> Vec<ReviewBlock> {
    fit_to(blocks, OPTION_BLOCKS_MOST)
}

/// Each block right, at most `most` of them, and all of them within the
/// bytes an ask holds: the longest text is cut, saying so, until they fit;
/// a block that cannot be is left out. Never a set of blocks the ask's own
/// check refuses.
fn fit_to(blocks: impl IntoIterator<Item = ReviewBlock>, most: usize) -> Vec<ReviewBlock> {
    let mut blocks: Vec<ReviewBlock> = blocks.into_iter().filter(|b| b.check().is_ok()).collect();
    // All of them or none: blocks with one left out would stand for words
    // they do not hold (the part's own words are drawn instead).
    if blocks.len() > most {
        return Vec::new();
    }
    for _ in 0..64 {
        let placed = [(blocks.as_slice(), Vec::new())];
        if check_ask_blocks(&[], &placed).is_ok() {
            return blocks;
        }
        if !shrink_longest(&mut blocks) {
            break;
        }
    }
    Vec::new()
}

/// A choice's options' blocks fitted together, as one ask holds them (its
/// count, bytes and media in all): the last options' blocks are left out
/// until they fit. An option with none says what it is in its label alone.
pub(crate) fn fit_options(options: &mut [ChoiceOption]) {
    loop {
        let placed: Vec<(&[ReviewBlock], Vec<&[ReviewBlock]>)> = vec![(&[], options.iter().map(|o| o.blocks.as_slice()).collect())];
        if check_ask_blocks(&[], &placed).is_ok() {
            return;
        }
        match options.iter_mut().rev().find(|o| !o.blocks.is_empty()) {
            Some(option) => option.blocks.clear(),
            None => return,
        }
    }
}

/// Halves the longest text among the blocks, saying it was cut. False when
/// nothing is long enough to cut.
fn shrink_longest(blocks: &mut [ReviewBlock]) -> bool {
    let mut longest: Option<(usize, usize)> = None;
    let len = |text: &str| text.chars().count();
    let mut see = |i: usize, n: usize| {
        if n > 512 && longest.is_none_or(|(_, m)| n > m) {
            longest = Some((i, n));
        }
    };
    for (i, block) in blocks.iter().enumerate() {
        match block {
            ReviewBlock::Diff(d) => see(i, len(&d.before).max(len(&d.after)).max(len(&d.patch))),
            ReviewBlock::Code(c) => see(i, len(&c.text)),
            ReviewBlock::Quote(q) => see(i, len(&q.text)),
            // A plugin's alone: any other fact is cut to `VALUE_MOST` as it
            // is made ([`facts`]).
            ReviewBlock::Meta(m) => see(i, m.items.iter().map(|item| len(&item.value)).filter(|n| *n > VALUE_MOST).max().unwrap_or(0)),
            _ => {}
        }
    }
    let Some((i, n)) = longest else { return false };
    let half = n / 2;
    let cut = |text: &mut String| {
        if len(text) > half {
            *text = clip(text, half);
        }
    };
    match &mut blocks[i] {
        ReviewBlock::Diff(d) => {
            cut(&mut d.before);
            cut(&mut d.after);
            cut(&mut d.patch);
        }
        ReviewBlock::Code(c) => cut(&mut c.text),
        ReviewBlock::Quote(q) => cut(&mut q.text),
        ReviewBlock::Meta(m) => m.items.iter_mut().for_each(|item| cut(&mut item.value)),
        _ => {}
    }
    true
}

// --------------------------------------------------------- each ask

/// A thread's write of a pinned wiki page: what changes about the page, and
/// its text, line by line.
pub(crate) fn wiki_write(page: &WikiPage, a: &WikiWrite) -> Vec<ReviewBlock> {
    let new = page.version == 0;
    let mut rows = vec![
        ("Doc".to_owned(), page.title.clone(), String::new()),
        ("Slug".to_owned(), page.slug.clone(), String::new()),
        ("Change".to_owned(), if new { "New pinned doc".to_owned() } else { format!("Update v{} → v{}", page.version, page.version + 1) }, String::new()),
    ];
    // A contact's wiki, named as such: never a project's page.
    if page.contact.is_some() {
        rows.insert(0, ("Wiki".to_owned(), "Contact wiki".to_owned(), String::new()));
    }
    if let Some(title) = a.title.as_deref().map(str::trim).filter(|t| !t.is_empty() && *t != page.title.trim()) {
        rows.push(("Title".to_owned(), title.to_owned(), format!("Was: {}", page.title)));
    }
    if let Some(paths) = &a.watch_paths {
        if *paths != page.watch_paths {
            let added: Vec<&str> = paths.iter().filter(|p| !page.watch_paths.contains(p)).map(String::as_str).collect();
            let removed: Vec<&str> = page.watch_paths.iter().filter(|p| !paths.contains(p)).map(String::as_str).collect();
            let mut note = Vec::new();
            if !added.is_empty() {
                note.push(format!("Added: {}", added.join(", ")));
            }
            if !removed.is_empty() {
                note.push(format!("Removed: {}", removed.join(", ")));
            }
            let now = if paths.is_empty() { "None".to_owned() } else { paths.join(", ") };
            rows.push(("Watch paths".to_owned(), now, note.join("; ")));
        }
    } else if !page.watch_paths.is_empty() {
        rows.push(("Watch paths".to_owned(), page.watch_paths.join(", "), String::new()));
    }
    let summary = a.summary.as_deref().unwrap_or_default().trim();
    if summary != page.summary.trim() && !summary.is_empty() {
        rows.push(("Summary".to_owned(), summary.to_owned(), if page.summary.trim().is_empty() { String::new() } else { format!("Was: {}", page.summary.trim()) }));
    }
    if !a.change_summary.trim().is_empty() {
        rows.push(("Why".to_owned(), a.change_summary.trim().to_owned(), String::new()));
    }
    let body = diff(if new { "The doc" } else { "What changes" }, &format!("wiki/{}.md", page.slug), &page.body, &a.body);
    fit(facts("", rows).into_iter().chain(body))
}

/// A reason as a sentence of its own: its first letter a capital, no full
/// stop, as a fact's value reads.
fn sentence(why: &str) -> String {
    let why = why.trim().trim_end_matches('.');
    let mut chars = why.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// A command a thread runs, word for word, why it is asked (`why`, where
/// the record says), where (the machine a remote command runs on, by name)
/// and in which folder.
pub(crate) fn job(command: &str, sandbox: &[String], place: Option<&str>, folder: Option<&str>, why: Option<&str>) -> Vec<ReviewBlock> {
    let mut rows = Vec::new();
    if let Some(why) = why {
        rows.push(("Why", sentence(why)));
    }
    if !sandbox.iter().any(|line| line.starts_with("Runs in")) {
        rows.push(("Where", place.map_or_else(|| "Where this thread runs".to_owned(), str::to_owned)));
    }
    if let Some(folder) = folder {
        rows.push(("Folder", folder.to_owned()));
    }
    for line in sandbox {
        let label = if line.starts_with("Given kept secrets") {
            "Secrets"
        } else if line.starts_with("Runs in") {
            "Where"
        } else if line.starts_with("Sends") {
            "Files"
        } else if line.starts_with("Keeps") || line.starts_with("Destroys") {
            "Afterwards"
        } else if line.starts_with("Stops after") {
            "Time limit"
        } else {
            "Also"
        };
        rows.push((label, line.clone()));
    }
    fit(code("The command", "command.sh", command.trim()).into_iter().chain(meta("", rows)))
}

/// The code a connection runs, as it is: a CLI's probe, or its reader.
pub(crate) fn connection_code(command: &Command) -> Vec<ReviewBlock> {
    let (backend, reader, kept_text) = match command {
        Command::ConnectionMake(a) => (Some(&a.backend), a.reader.as_str(), a.reader_text.as_deref()),
        Command::ConnectionUpdate(a) => (a.backend.as_ref(), a.reader.as_str(), a.reader_text.as_deref()),
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    if let Some(ConnectionBackend::Cli { health_cmd, .. }) = backend {
        if !health_cmd.is_empty() {
            let argv: Vec<String> = health_cmd.iter().map(|arg| super::setting::shell_word(arg)).collect();
            out.extend(code("The probe it runs", "probe.sh", &argv.join(" ")));
        }
    }
    // A reader the hub keeps by its hash: its text, as the hub handed it
    // on (checked against the hash before the ask is raised).
    match kept_text {
        Some(text) => out.extend(code("The reader it runs", "reader", text)),
        None if reader.contains('\n') => out.extend(code("The reader it runs", "reader", reader)),
        None => {}
    }
    out
}

/// A setting a thread asks to change: its fields as facts with what each
/// was, long text as a diff; the code a connection runs, and a command
/// with why it is asked (`job_why`), as they are.
pub(crate) fn setting(command: &Command, shown: &Shown, sandbox: &[String], place: Option<&str>, folder: Option<&str>, job_why: Option<&str>) -> Vec<ReviewBlock> {
    let fields = match shown {
        Shown::Rows { before, after } => change_rows(before, after),
        Shown::Text { before, after } => change_text(before, after),
    };
    match command {
        Command::JobStart(a) => job(&a.command, sandbox, place, folder, job_why),
        Command::ConnectionMake(_) | Command::ConnectionUpdate(_) => fit(connection_code(command).into_iter().chain(fields)),
        _ => fit(fields),
    }
}

/// A plugin a thread asks to add or approve ([`super::plain::plugin_facts`]):
/// the few facts that decide it, then its technical details, a block for each
/// group under the group's name, which the ask folds away
/// (`asks/PluginAsk.tsx`). Never more blocks than a part shows, however much
/// a manifest holds: one for each [`PluginGroup`](super::plain::PluginGroup),
/// each of fewer facts than a block holds. A value is whole, however long,
/// unless the ask could not hold it (`fit`).
pub(crate) fn plugin_ask(said: &[super::plain::PluginFact]) -> Vec<ReviewBlock> {
    fit(super::plain::PluginGroup::ALL.into_iter().filter_map(|group| {
        let held = said.iter().filter(|fact| fact.group == group);
        let items: Vec<ReviewMetaItem> = held.map(|fact| ReviewMetaItem { label: fact.label.to_owned(), value: fact.value(), note: fact.note.to_owned() }).collect();
        (!items.is_empty()).then(|| ReviewBlock::Meta(ReviewMeta { title: group.title().to_owned(), items }))
    }))
}

/// Whether any fact of `blocks` was cut to fit.
pub(crate) fn facts_cut(blocks: &[ReviewBlock]) -> bool {
    blocks.iter().any(|block| matches!(block, ReviewBlock::Meta(m) if m.items.iter().any(|item| item.value.ends_with(TRUNCATED))))
}

/// An outcome Hive proposes: where, what, and what it says it is.
pub(crate) fn outcome(project: &str, title: &str, statement: &str, discussion: &str) -> Vec<ReviewBlock> {
    let facts = meta("", vec![("Project", project.to_owned()), ("Outcome", title.to_owned()), ("From", discussion.to_owned())]);
    fit(facts.into_iter().chain(quote("What it is", statement, "")))
}

/// A routine an agent proposes: its fields, and what each run is asked.
pub(crate) fn routine(fields: &[(String, String)], prompt: Option<&str>) -> Vec<ReviewBlock> {
    fit(change_rows(&[], fields).into_iter().chain(prompt.and_then(|p| quote("What each run is asked", p, ""))))
}

/// A routine held past its project's silence: what it is and what it waits on.
pub(crate) fn held_routine(name: &str, waits_on: &[String], held_for: &str) -> Vec<ReviewBlock> {
    fit(meta("", vec![("Routine", name.to_owned()), ("Waits on", waits_on.join(", ")), ("Held for", held_for.to_owned())]))
}

/// A project's memory switched.
pub(crate) fn memory(project: &str, on: bool, from_start: bool, threads: u32, after: &str) -> Vec<ReviewBlock> {
    let mut rows = vec![("Project", project.to_owned()), ("Memory", if on { "Turns on" } else { "Turns off" }.to_owned()), ("Threads", threads.to_string())];
    if on {
        rows.push(("From the start", if from_start { "Yes: what its threads did so far is remembered too" } else { "No: from now on" }.to_owned()));
    }
    rows.push(("What happens", after.to_owned()));
    fit(meta("", rows))
}

/// A message, an edit or a reaction for someone outside: to whom, where,
/// and the words as they go.
pub(crate) fn outside(channel: &str, to: &str, words: &str, extra: &str, undo: &str, target: Option<&str>) -> Vec<ReviewBlock> {
    let facts = meta("", vec![("To", to.to_owned()), ("Channel", channel.to_owned()), ("Message", target.unwrap_or("").to_owned()), ("Note", undo.to_owned())]);
    fit(facts.into_iter().chain(quote("As it goes", words, extra)))
}

/// An item past its step's runs.
pub(crate) fn item_limit(item: &str, runs: u32, most: u32, outcome: &str) -> Vec<ReviewBlock> {
    fit(meta("", vec![("Item", item.to_owned()), ("Runs so far", runs.to_string()), ("Its step allows", most.to_string()), ("Outcome", outcome.to_owned())]))
}

/// An account to sign in to again, or whose key was refused.
pub(crate) fn account(name: &str, kind: AccountKind) -> Vec<ReviewBlock> {
    let (kind, status) = match kind {
        AccountKind::SignIn => ("Sign-in", "Signed out"),
        AccountKind::Key => ("Key", "Key refused"),
    };
    fit(meta("", vec![("Account", name.to_owned()), ("Kind", kind.to_owned()), ("Status", status.to_owned())]))
}

/// One integration offered in a choice: what it is and when to use it.
pub(crate) fn integration_option(kind: &str, backend: &str, use_when: &str, summary: &str) -> Vec<ReviewBlock> {
    fit_option(meta("", vec![("Kind", kind.to_owned()), ("Works through", backend.to_owned()), ("When to use", use_when.to_owned()), ("What it is", summary.to_owned())]))
}

/// A connection's backend in words.
pub(crate) fn backend_words(backend: &ConnectionBackend) -> String {
    match backend {
        ConnectionBackend::Reader => "A reader script".to_owned(),
        ConnectionBackend::Cli { program, .. } => format!("The {} command line", program.trim()),
        ConnectionBackend::Mcp { server, .. } => format!("The MCP server {}", server.trim()),
    }
}

/// Said where a proposed project hands its setup discussion what the agent
/// learned: that there is some, never what it holds.
pub(crate) const SETUP_CONTEXT: (&str, &str) = ("Setup context", "Included");

/// A proposed project's setup, in words ready to show
/// (`project::setup_shown`): the project and its team.
pub(crate) struct SetupShown {
    pub name: String,
    /// The icon's glyph, or "A picture"; empty for none.
    pub icon: String,
    /// Each member of the team: its name, its model in words, and a note
    /// (how many at once, and why).
    pub team: Vec<(String, String, String)>,
    /// Whether it hands its setup discussion anything.
    pub context: bool,
    /// Said when it was proposed from a sealed side: it is made open.
    pub open_note: Option<String>,
}

/// A proposed project: what it is, then its team, in plain labels.
pub(crate) fn project_setup(shown: &SetupShown) -> Vec<ReviewBlock> {
    let mut project = vec![("Name".to_owned(), shown.name.clone(), String::new())];
    if !shown.icon.is_empty() {
        project.push(("Icon".to_owned(), shown.icon.clone(), String::new()));
    }
    if shown.context {
        project.push((SETUP_CONTEXT.0.to_owned(), SETUP_CONTEXT.1.to_owned(), String::new()));
    }
    if let Some(open) = &shown.open_note {
        project.push(("Where".to_owned(), open.clone(), String::new()));
    }
    fit(facts("Project", project).into_iter().chain(facts("Team", shown.team.clone())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str, value: &str) -> (String, String) {
        (label.to_owned(), value.to_owned())
    }

    #[test]
    fn fields_pair_by_label_and_place_and_long_text_is_a_diff() {
        let blocks = change_rows(&[row("Name", "Old"), row("Text", "short")], &[row("Name", "New"), row("Text", &"line\n".repeat(3))]);
        let ReviewBlock::Meta(m) = &blocks[0] else { panic!("{blocks:?}") };
        assert_eq!((m.items[0].label.as_str(), m.items[0].value.as_str(), m.items[0].note.as_str()), ("Name", "New", "Was: Old"));
        assert!(matches!(&blocks[1], ReviewBlock::Diff(d) if d.title == "Text"));
        // Two fields of one label: each its own, by place, never the first twice.
        let both = change_rows(&[], &[row("When", "once, tomorrow at 9"), row("When", "every 5 minutes")]);
        let ReviewBlock::Meta(m) = &both[0] else { panic!() };
        assert_eq!(m.items.iter().map(|i| i.value.as_str()).collect::<Vec<_>>(), vec!["once, tomorrow at 9", "every 5 minutes"]);
        // Long and the same on both sides: said as its text, never dropped.
        let long = "quick in codex, ".repeat(20);
        let kept = change_rows(&[row("Fallbacks", &long)], &[row("Fallbacks", &long)]);
        assert!(matches!(kept.as_slice(), [ReviewBlock::Quote(q)] if q.title == "Fallbacks" && q.text == long), "{kept:?}");
        // What it is now, with no field of its own, the same; a field that
        // goes is still a diff that takes it away.
        let now = change_rows(&[row("", &long)], &[row("Private", "on")]);
        assert!(matches!(now.as_slice(), [ReviewBlock::Meta(_), ReviewBlock::Quote(q)] if q.title == "Now" && q.text == long), "{now:?}");
        let taken = change_rows(&[row("Text", &long)], &[row("Private", "on")]);
        assert!(matches!(taken.as_slice(), [ReviewBlock::Meta(_), ReviewBlock::Diff(d)] if d.title == "Text" && d.after.is_empty()), "{taken:?}");
        let gone = change_rows(&[row("Name", "A"), row("Kind", "mail")], &[row("Name", "A")]);
        let ReviewBlock::Meta(m) = &gone[0] else { panic!() };
        assert_eq!((m.items[1].label.as_str(), m.items[1].value.as_str()), ("Kind", "Removed"));
        let plain = change_text("Off", "On");
        let ReviewBlock::Meta(m) = &plain[0] else { panic!() };
        assert_eq!(m.items.iter().map(|i| (i.label.as_str(), i.value.as_str())).collect::<Vec<_>>(), vec![("Now", "Off"), ("Then", "On")]);
    }

    #[test]
    fn too_much_is_cut_saying_so_and_always_fits() {
        let huge = "word ".repeat(200_000);
        let blocks = fit(diff("The page", "wiki/x.md", &huge, &format!("{huge}more")).into_iter().chain(code("c", "a.sh", &huge)));
        assert!(!blocks.is_empty());
        assert!(check_ask_blocks(&[], &[(blocks.as_slice(), Vec::new())]).is_ok());
        let ReviewBlock::Diff(d) = &blocks[0] else { panic!() };
        assert!(d.after.ends_with(TRUNCATED), "{}", &d.after[d.after.len() - 40..]);
        assert_eq!(clip("abc", 5), "abc");
        assert_eq!(clip("abcdef", 3), format!("abc {TRUNCATED}"));
        // Nine blocks: a part shows eight, so it shows none, never some.
        let many: Vec<ReviewBlock> = (0..9).filter_map(|n| meta("", vec![("N", n.to_string())])).collect();
        assert!(fit(many).is_empty());
        assert!(fit(vec![ReviewBlock::Quote(ReviewQuote::default())]).is_empty(), "a block that is wrong is left out");
    }

    #[test]
    fn a_pinned_wiki_write_names_a_doc_new_or_changed() {
        let mut page = WikiPage { retention_sources: Default::default(),
            id: WikiPageId::parse("wk_01JD0000000000000000000011").unwrap(),
            project: Some(ProjectId::parse("prj_01JD0000000000000000000011").unwrap()),
            contact: None,
            slug: "decisions".into(),
            title: "Decisions".into(),
            summary: "What we agreed".into(),
            body: String::new(),
            version: 0,
            pinned: true,
            watch_paths: vec![],
            source_threads: vec![],
            source_commits: vec![],
            created_at: 0,
            updated_at: 0,
            verified_at: 0,
            stale_reason: None,
            stale_at: None,
            needs_review: false,
            review_paths: vec![],
            review_commits: vec![],
            review_paths_cut: false,
            archived: false,
            updated_by: Actor::Hub,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let write = WikiWrite { slug: "decisions".into(), body: "Postgres, not Mongo.".into(), ..Default::default() };
        let labels = |blocks: &[ReviewBlock]| match &blocks[0] {
            ReviewBlock::Meta(m) => m.items.iter().map(|i| (i.label.clone(), i.value.clone())).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        let made = wiki_write(&page, &write);
        let pair = |label: &str, value: &str| (label.to_owned(), value.to_owned());
        assert_eq!(labels(&made)[..3].to_vec(), vec![pair("Doc", "Decisions"), pair("Slug", "decisions"), pair("Change", "New pinned doc")]);
        assert!(matches!(&made[1], ReviewBlock::Diff(d) if d.title == "The doc"), "{made:?}");
        page.version = 2;
        page.body = "Mongo.".into();
        let changed = wiki_write(&page, &write);
        assert_eq!(labels(&changed)[2], pair("Change", "Update v2 → v3"));
        assert!(matches!(&changed[1], ReviewBlock::Diff(d) if d.title == "What changes"), "{changed:?}");
        assert!(!labels(&changed).iter().any(|(label, value)| label.contains("Page") || value.contains("page")), "{changed:?}");
    }

    #[test]
    fn each_of_the_records_asks_says_what_it_is_in_facts() {
        let rows = |blocks: Vec<ReviewBlock>| match &blocks[0] {
            ReviewBlock::Meta(m) => m.items.iter().map(|i| (i.label.clone(), i.value.clone())).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(rows(held_routine("Morning sweep", &["The team chat".into()], "3 hours")), vec![("Routine".into(), "Morning sweep".into()), ("Waits on".into(), "The team chat".into()), ("Held for".into(), "3 hours".into())]);
        assert_eq!(rows(account("the main account", AccountKind::Key)), vec![("Account".into(), "the main account".into()), ("Kind".into(), "Key".into()), ("Status".into(), "Key refused".into())]);
        let sent = outside("iMessage", "Maya", "Hello", "Attachments: plan.pdf", "A message that has gone out cannot be taken back.", None);
        assert!(matches!(&sent[1], ReviewBlock::Quote(q) if q.text == "Hello" && q.caption == "Attachments: plan.pdf"));
        // An edit or a reaction names the message it is about.
        let edit = outside("iMessage", "Maya", "See you at 6", "", "Its old words were seen already; the new ones replace them.", Some("msg-41"));
        assert!(matches!(&edit[0], ReviewBlock::Meta(m) if m.items.iter().any(|i| i.label == "Message" && i.value == "msg-41")));
        assert_eq!(backend_words(&ConnectionBackend::Cli { program: "gh".into(), health_cmd: Vec::new(), skill: None }), "The gh command line");
        let job_blocks = job("ls", &[], Some("The studio machine"), None, None);
        assert!(matches!(&job_blocks[0], ReviewBlock::Code(c) if c.text == "ls"));
        assert!(matches!(&job_blocks[1], ReviewBlock::Meta(m) if m.items[0].value == "The studio machine" && m.items.len() == 1));
        // A remote command: its machine by name, and its folder.
        let remote = job("git status", &[], Some("MacBook Pro"), Some("~/code/web"), None);
        assert!(matches!(&remote[1], ReviewBlock::Meta(m) if m.items.iter().map(|i| (i.label.as_str(), i.value.as_str())).eq([("Where", "MacBook Pro"), ("Folder", "~/code/web")])));
        // Asked first: why, as a sentence, before where it runs.
        let asked = job("git status", &[], Some("MacBook Pro"), Some("~/code/web"), Some("this command is given secrets, so each run requires approval."));
        assert!(matches!(&asked[0], ReviewBlock::Code(c) if c.title == "The command" && c.path == "command.sh" && c.text == "git status"));
        assert!(matches!(&asked[1], ReviewBlock::Meta(m) if m.items.iter().map(|i| (i.label.as_str(), i.value.as_str())).eq([("Why", "This command is given secrets, so each run requires approval"), ("Where", "MacBook Pro"), ("Folder", "~/code/web")])));
    }

    /// A proposed project shows itself and its team, and nothing else: its
    /// icon, its setup context and that it is open only where there is one,
    /// the context never by what it holds.
    #[test]
    fn a_project_setup_shows_the_project_and_its_team() {
        let mut shown = SetupShown {
            name: "Books".into(),
            icon: String::new(),
            team: vec![("Hive".into(), "The workspace's default model".into(), "No limit".into()), ("Workhorse".into(), "The workspace's default model".into(), "3 at once".into())],
            context: false,
            open_note: None,
        };
        let rows = |blocks: &[ReviewBlock]| -> Vec<(String, Vec<String>)> {
            blocks
                .iter()
                .map(|b| match b {
                    ReviewBlock::Meta(m) => (m.title.clone(), m.items.iter().map(|i| i.label.clone()).collect()),
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        let labels = |list: &[&str]| list.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        let team = ("Team".to_owned(), labels(&["Hive", "Workhorse"]));
        assert_eq!(rows(&project_setup(&shown)), vec![("Project".to_owned(), labels(&["Name"])), team.clone()]);
        shown.icon = "book".into();
        shown.context = true;
        shown.open_note = Some("Open".into());
        let every = project_setup(&shown);
        assert_eq!(rows(&every), vec![("Project".to_owned(), labels(&["Name", "Icon", "Setup context", "Where"])), team]);
        assert!(check_ask_blocks(&[], &[(every.as_slice(), Vec::new())]).is_ok());
        let ReviewBlock::Meta(project) = &every[0] else { panic!() };
        assert_eq!(project.items[2].value, "Included");
    }
}
