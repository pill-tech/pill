//! A member's edits of a built-in View, carried to a newer version of it:
//! three pages compared line by line (the stock version it was made of, the
//! member's, the new stock one) and their Data Contract slots by name.
//!
//! What one side alone changed is taken from it, and what both changed alike
//! is taken once. Anything both changed otherwise, or right beside each other,
//! is a clash, told with each side's text: never a guess. That two changes fit
//! does not make the result a View that runs; whoever publishes it has it
//! linted and run first.
//!
//! Pure: nothing here reads the disk or the record.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use pill_proto::view_offers::{StockViewClash, StockViewEdit, StockViewPart, STOCK_VIEW_CHECK_MOST, STOCK_VIEW_TEXT_MOST};
use pill_proto::{sidebar_page_cut, ViewContractSlot};

/// How long one comparison of two pages may take. Past it, what is not
/// matched yet counts as changed: more clashes, never a wrong line.
const DIFF_WITHIN: Duration = Duration::from_secs(2);

/// One of the three.
#[derive(Clone, Copy)]
pub struct Side<'a> {
    pub html: &'a str,
    pub slots: &'a [ViewContractSlot],
}

/// How two sides' changes came together.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged {
    /// The page and its slots with both sides' changes, where none clash.
    pub result: Option<(String, Vec<ViewContractSlot>)>,
    pub clashes: Vec<StockViewClash>,
    /// What the member changed, clashing or not.
    pub edits: Vec<StockViewEdit>,
}

/// Lines `old` of one text that are lines `new` of another.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hunk {
    old: Range<usize>,
    new: Range<usize>,
}

/// Merges `yours` and `theirs`, each made of `base`.
pub fn merge(base: Side<'_>, yours: Side<'_>, theirs: Side<'_>) -> Merged {
    let lines = [base.html, yours.html, theirs.html].map(|html| html.split_inclusive('\n').collect::<Vec<&str>>());
    let [was, mine, new] = &lines;
    let (ours, others) = (hunks(was, mine), hunks(was, new));
    let (in_was, in_mine) = (Sections::of(was), Sections::of(mine));
    let named = |at: usize, line: usize| in_was.at(at).or_else(|| in_mine.at(line)).map(str::to_owned);

    let mut edits: Vec<StockViewEdit> = ours
        .iter()
        .map(|hunk| StockViewEdit { part: StockViewPart::Page, name: named(hunk.old.start, hunk.new.start), line: Some(line_no(hunk.new.start)), was: was[hunk.old.clone()].concat(), now: mine[hunk.new.clone()].concat() })
        .collect();
    let mut clashes = Vec::new();
    let mut html = String::with_capacity(yours.html.len().max(theirs.html.len()));

    // Both sides' changes in the order of the lines they change. Those that
    // overlap or touch are weighed as one.
    let (mut a, mut b, mut at) = (0, 0, 0);
    while a < ours.len() || b < others.len() {
        let start = ours.get(a).into_iter().chain(others.get(b)).map(|hunk| hunk.old.start).min().unwrap_or(at);
        let (from_a, from_b, mut end) = (a, b, start);
        loop {
            if let Some(hunk) = ours.get(a).filter(|hunk| hunk.old.start <= end) {
                end = end.max(hunk.old.end);
                a += 1;
            } else if let Some(hunk) = others.get(b).filter(|hunk| hunk.old.start <= end) {
                end = end.max(hunk.old.end);
                b += 1;
            } else {
                break;
            }
        }
        let span = start..end;
        let (my_span, new_span) = (across(&ours[from_a..a], &span), across(&others[from_b..b], &span));
        html.extend(was[at..start].iter().copied());
        let text = match (my_span, new_span) {
            (Some(my), Some(their)) if mine[my.clone()] != new[their.clone()] => {
                clashes.push(StockViewClash {
                    part: StockViewPart::Page,
                    name: named(start, my.start),
                    line: Some(line_no(my.start)),
                    base: was[span].concat(),
                    yours: mine[my.clone()].concat(),
                    theirs: new[their].concat(),
                });
                &mine[my]
            }
            (Some(my), _) => &mine[my],
            (None, Some(their)) => &new[their],
            (None, None) => &was[span],
        };
        html.extend(text.iter().copied());
        at = end;
    }
    html.extend(was[at..].iter().copied());

    let mut slots = Vec::new();
    for name in slot_names(&[theirs.slots, yours.slots, base.slots]) {
        let [b, y, t] = [base.slots, yours.slots, theirs.slots].map(|slots| slots.iter().find(|slot| slot.slot == name));
        let part = StockViewPart::Slot;
        if b != y {
            edits.push(StockViewEdit { part, name: Some(name.to_owned()), line: None, was: slot_said(b), now: slot_said(y) });
        }
        if b != y && b != t && y != t {
            clashes.push(StockViewClash { part, name: Some(name.to_owned()), line: None, base: slot_said(b), yours: slot_said(y), theirs: slot_said(t) });
            continue;
        }
        slots.extend(if b == y { t } else { y }.cloned());
    }
    Merged { result: clashes.is_empty().then_some((html, slots)), clashes, edits }
}

/// The changes that make `new` of `old`, in order, a line at least that is
/// the same between any two.
fn hunks<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Hunk> {
    let mut ids: HashMap<&'a str, u32> = HashMap::new();
    let mut numbered = |lines: &[&'a str]| -> Vec<u32> {
        lines
            .iter()
            .map(|line| {
                let next = ids.len() as u32;
                *ids.entry(line).or_insert(next)
            })
            .collect()
    };
    // Each line by a number, alike ones by the same: compared often, read once.
    let (was, now) = (numbered(old), numbered(new));
    let ops = similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &was, &now, Some(Instant::now() + DIFF_WITHIN));
    let mut out: Vec<Hunk> = Vec::new();
    for op in ops.iter().filter(|op| op.tag() != similar::DiffTag::Equal) {
        let (old, new) = (op.old_range(), op.new_range());
        match out.last_mut() {
            Some(last) if last.old.end == old.start && last.new.end == new.start => (last.old.end, last.new.end) = (old.end, new.end),
            _ => out.push(Hunk { old, new }),
        }
    }
    out
}

/// The lines one side has where the base has `span`: what its `hunks`, all
/// within it, made of it. None where it changed nothing there.
fn across(hunks: &[Hunk], span: &Range<usize>) -> Option<Range<usize>> {
    let (first, last) = (hunks.first()?, hunks.last()?);
    Some(first.new.start - (first.old.start - span.start)..last.new.end + (span.end - last.old.end))
}

fn line_no(at: usize) -> u32 {
    u32::try_from(at + 1).unwrap_or(u32::MAX)
}

/// The marked sections of a page: the innermost each line is in, between
/// `/*logic:begin*/` and `/*logic:end*/`, or the same in `<!-- -->`.
///
/// Worked out once, in one pass, however many marks and changes a page has:
/// anyone who may publish to a View writes both.
struct Sections<'a>(Vec<(usize, Option<&'a str>)>);

impl<'a> Sections<'a> {
    fn of(lines: &[&'a str]) -> Sections<'a> {
        // From which line on which section holds, one entry a mark.
        let mut holds = Vec::new();
        // Every section begun, and whether it has ended; those begun and not
        // ended, in order, with any that ended out of turn left in until they
        // are the last; and the same by name.
        let mut ended: Vec<bool> = Vec::new();
        let mut open: Vec<(usize, &'a str)> = Vec::new();
        let mut named: HashMap<&'a str, Vec<usize>> = HashMap::new();
        for (at, line) in lines.iter().enumerate() {
            let Some((name, begins)) = mark(line) else { continue };
            if begins {
                named.entry(name).or_default().push(ended.len());
                open.push((ended.len(), name));
                ended.push(false);
            } else if let Some(last) = named.get_mut(name).and_then(Vec::pop) {
                ended[last] = true;
                while open.last().is_some_and(|(begun, _)| ended[*begun]) {
                    open.pop();
                }
            }
            holds.push((at + 1, open.last().map(|(_, name)| *name)));
        }
        Sections(holds)
    }

    /// The section line `at` is in, by the marks before it.
    fn at(&self, at: usize) -> Option<&'a str> {
        let before = self.0.partition_point(|(from, _)| *from <= at);
        self.0[..before].last().and_then(|(_, name)| *name)
    }
}

/// The section a line begins (true) or ends.
fn mark(line: &str) -> Option<(&str, bool)> {
    let line = line.trim();
    let inner = line.strip_prefix("/*").and_then(|line| line.strip_suffix("*/")).or_else(|| line.strip_prefix("<!--").and_then(|line| line.strip_suffix("-->")))?;
    let (name, what) = inner.split_once(':')?;
    let fine = name.len() <= 32 && name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    match what {
        "begin" if fine => Some((name, true)),
        "end" if fine => Some((name, false)),
        _ => None,
    }
}

/// Every slot's name, once, in the order first met.
fn slot_names<'a>(sides: &[&'a [ViewContractSlot]]) -> Vec<&'a str> {
    let mut names: Vec<&str> = Vec::new();
    for slot in sides.iter().copied().flatten() {
        if !names.contains(&slot.slot.as_str()) {
            names.push(&slot.slot);
        }
    }
    names
}

fn slot_said(slot: Option<&ViewContractSlot>) -> String {
    slot.and_then(|slot| serde_json::to_string(slot).ok()).unwrap_or_default()
}

/// Clashes and edits held to what an agent is given of them: clashes first,
/// each text cut to [`STOCK_VIEW_TEXT_MOST`], and all of them to
/// [`STOCK_VIEW_CHECK_MOST`] as they are sent, names, keys and escapes
/// counted. True where something was left out.
pub fn held(clashes: &mut Vec<StockViewClash>, edits: &mut Vec<StockViewEdit>) -> bool {
    let (mut left, mut cut) = (STOCK_VIEW_CHECK_MOST, false);
    let mut shorten = |text: &mut String| {
        if text.len() > STOCK_VIEW_TEXT_MOST {
            *text = sidebar_page_cut(text, STOCK_VIEW_TEXT_MOST);
            cut = true;
        }
    };
    clashes.iter_mut().flat_map(|clash| [&mut clash.base, &mut clash.yours, &mut clash.theirs]).for_each(&mut shorten);
    edits.iter_mut().flat_map(|edit| [&mut edit.was, &mut edit.now]).for_each(&mut shorten);
    let mut fits = |takes: usize| {
        let fits = takes <= left;
        left -= if fits { takes } else { 0 };
        cut |= !fits;
        fits
    };
    clashes.retain(|clash| fits(sent(clash)));
    edits.retain(|edit| fits(sent(edit)));
    cut
}

/// The bytes one of a list takes as JSON, its comma too.
fn sent(entry: &impl serde::Serialize) -> usize {
    serde_json::to_string(entry).map_or(usize::MAX, |json| json.len() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::ViewContractMode;

    fn slot(name: &str, contract: &str) -> ViewContractSlot {
        ViewContractSlot { slot: name.into(), contract: contract.into(), mode: ViewContractMode::ReadOnly, optional: false, fallback: None }
    }

    fn texts(base: &str, yours: &str, theirs: &str) -> Merged {
        let side = |html| Side { html, slots: &[] };
        merge(side(base), side(yours), side(theirs))
    }

    fn page(merged: &Merged) -> &str {
        merged.result.as_ref().map(|(html, _)| html.as_str()).unwrap_or_else(|| panic!("{:?}", merged.clashes))
    }

    const BASE: &str = "a\nb\nc\nd\ne\nf\n";

    #[test]
    fn changes_apart_are_both_taken() {
        let merged = texts(BASE, "a\nB\nc\nd\ne\nf\n", "zero\na\nb\nc\nd\nE\nE2\nf\n");
        assert_eq!(page(&merged), "zero\na\nB\nc\nd\nE\nE2\nf\n");
        assert_eq!(merged.edits, [StockViewEdit { part: StockViewPart::Page, name: None, line: Some(2), was: "b\n".into(), now: "B\n".into() }]);
        // Lines taken out, and put at the end.
        assert_eq!(page(&texts(BASE, "a\nc\nd\ne\nf\n", "a\nb\nc\nd\ne\nf\ng\n")), "a\nc\nd\ne\nf\ng\n");
        // One side alone, or neither.
        assert_eq!(page(&texts(BASE, BASE, "x\n")), "x\n");
        assert_eq!(page(&texts(BASE, "x\n", BASE)), "x\n");
        assert_eq!(texts(BASE, BASE, BASE), Merged { result: Some((BASE.into(), Vec::new())), clashes: Vec::new(), edits: Vec::new() });
        assert_eq!(page(&texts("", "", "x")), "x");
    }

    #[test]
    fn what_both_changed_alike_is_taken_once() {
        let merged = texts(BASE, "a\nB\nc\nd\ne\nf\n", "a\nB\nc\nd\nE\nf\n");
        assert_eq!(page(&merged), "a\nB\nc\nd\nE\nf\n");
        assert_eq!(merged.edits.len(), 1, "still the member's edit");
        assert_eq!(page(&texts(BASE, "a\nf\n", "a\nf\n")), "a\nf\n");
        assert_eq!(page(&texts(BASE, "", "")), "");
    }

    #[test]
    fn what_both_changed_otherwise_or_side_by_side_is_a_clash() {
        let clash = |line: u32, base: &str, yours: &str, theirs: &str| StockViewClash { part: StockViewPart::Page, name: None, line: Some(line), base: base.into(), yours: yours.into(), theirs: theirs.into() };
        for (yours, theirs, clashes) in [
            ("a\nB\nc\nd\ne\nf\n", "a\nX\nc\nd\ne\nf\n", vec![clash(2, "b\n", "B\n", "X\n")]),
            // Right beside each other.
            ("a\nB\nc\nd\ne\nf\n", "a\nb\nC\nd\ne\nf\n", vec![clash(2, "b\nc\n", "B\nc\n", "b\nC\n")]),
            // Both put lines in at one place.
            ("a\nb\n1\nc\nd\ne\nf\n", "a\nb\n2\nc\nd\ne\nf\n", vec![clash(3, "", "1\n", "2\n")]),
            // Taken out by one, changed by the other.
            ("a\nd\ne\nf\n", "a\nb\nC\nd\ne\nf\n", vec![clash(2, "b\nc\n", "", "b\nC\n")]),
            // One change of theirs over two of the member's, a line kept between.
            ("a\nB\nc\nD\ne\nf\n", "a\nx\nf\n", vec![clash(2, "b\nc\nd\ne\n", "B\nc\nD\ne\n", "x\n")]),
        ] {
            let merged = texts(BASE, yours, theirs);
            assert_eq!((merged.result, merged.clashes), (None, clashes), "{yours:?} {theirs:?}");
        }
        // One that clashes and one that does not: nothing is made of it.
        let merged = texts(BASE, "a\nB\nc\nd\ne\nF\n", "a\nX\nc\nd\ne\nf\n");
        assert_eq!((merged.result, merged.clashes.len(), merged.edits.len()), (None, 1, 2));
    }

    /// Whatever the two did, a merge that is made holds each one's own lines,
    /// and does not depend on which is called whose.
    #[test]
    fn a_merge_is_the_same_whichever_side_is_whose() {
        // A small fixed generator: every case is the same on every run.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        let (mut clean, mut clashing) = (0, 0);
        for _ in 0..4_000 {
            let base: Vec<String> = (0..next(12) + 1).map(|_| format!("{}\n", next(6))).collect();
            let mut edited = |tag: &str| {
                let mut lines = base.clone();
                for n in 0..next(3) {
                    let at = next(lines.len() as u64 + 1) as usize;
                    match next(3) {
                        0 => lines.insert(at, format!("{tag}{n}\n")),
                        1 if at < lines.len() => drop(lines.remove(at)),
                        _ if at < lines.len() => lines[at] = format!("{tag}{n}\n"),
                        _ => {}
                    }
                }
                lines.concat()
            };
            let (yours, theirs) = (edited("y"), edited("t"));
            let base = base.concat();
            let (one, other) = (texts(&base, &yours, &theirs), texts(&base, &theirs, &yours));
            assert_eq!(one.result, other.result, "{base:?} {yours:?} {theirs:?}");
            assert_eq!(one.clashes.len(), other.clashes.len());
            let Some((html, _)) = &one.result else {
                clashing += 1;
                continue;
            };
            clean += 1;
            for line in yours.lines().filter(|line| line.starts_with('y')).chain(theirs.lines().filter(|line| line.starts_with('t'))) {
                assert!(html.lines().any(|had| had == line), "{line}: {base:?} {yours:?} {theirs:?} -> {html:?}");
            }
        }
        assert!(clean > 500 && clashing > 500, "{clean} clean, {clashing} clashing");
    }

    #[test]
    fn slots_merge_by_name_and_one_changed_on_both_sides_is_a_clash() {
        let (ledger, wider, limits, goals) = (slot("ledger", "finance.transactions@1"), slot("ledger", "finance.transactions@2"), slot("limits", "finance.budgets@1"), slot("goals", "finance.goals@1"));
        let of = |base: &[ViewContractSlot], yours: &[ViewContractSlot], theirs: &[ViewContractSlot]| {
            let side = |slots| Side { html: "", slots };
            let base = [base, yours, theirs].map(<[_]>::to_vec);
            merge(side(&base[0]), side(&base[1]), side(&base[2]))
        };
        let slots = |merged: Merged| merged.result.map(|(_, slots)| slots);
        let one = |slot: &ViewContractSlot| vec![slot.clone()];
        // Each side's own, theirs first.
        let both = of(&one(&ledger), &[ledger.clone(), goals.clone()], &[limits.clone(), wider.clone()]);
        assert_eq!(both.edits, [StockViewEdit { part: StockViewPart::Slot, name: Some("goals".into()), line: None, was: String::new(), now: serde_json::to_string(&goals).unwrap() }]);
        assert_eq!(slots(both), Some(vec![limits.clone(), wider.clone(), goals.clone()]));
        // Let go of by one, untouched by the other; changed alike by both.
        assert_eq!(slots(of(&[ledger.clone(), limits.clone()], &one(&ledger), &[ledger.clone(), limits.clone()])), Some(one(&ledger)));
        assert_eq!(slots(of(&one(&ledger), &one(&wider), &one(&wider))), Some(one(&wider)));
        // Changed by both, or changed by one and let go of by the other.
        let writes = ViewContractSlot { mode: ViewContractMode::ReadWrite, ..ledger.clone() };
        for (yours, theirs) in [(one(&writes), one(&wider)), (Vec::new(), one(&wider)), (one(&writes), Vec::new())] {
            let merged = of(&one(&ledger), &yours, &theirs);
            assert_eq!(merged.result, None);
            assert_eq!(merged.clashes.iter().map(|clash| (clash.part, clash.name.as_deref())).collect::<Vec<_>>(), [(StockViewPart::Slot, Some("ledger"))]);
        }
        // Added by both, otherwise.
        assert_eq!(of(&[], &one(&ledger), &one(&wider)).clashes.len(), 1);
    }

    #[test]
    fn a_change_says_the_marked_section_it_is_in() {
        let base = "<!--markup:begin-->\n<p>x</p>\n<!--markup:end-->\n<script>\n/*sample:begin*/\nvar s = 1;\n/*sample:end*/\n/*logic:begin*/\nvar t = 1;\n/*logic:end*/\nvar u = 1;\n</script>\n";
        let merged = texts(base, &base.replace("x</p>", "y</p>").replace("t = 1", "t = 2").replace("u = 1", "u = 2"), &base.replace("t = 1", "t = 3"));
        assert_eq!(merged.edits.iter().map(|edit| (edit.name.as_deref(), edit.line)).collect::<Vec<_>>(), [(Some("markup"), Some(2)), (Some("logic"), Some(9)), (None, Some(11))]);
        assert_eq!(merged.clashes.iter().map(|clash| clash.name.as_deref()).collect::<Vec<_>>(), [Some("logic")]);
        for line in ["/*Logic:begin*/", "/*logic:start*/", "/* logic:begin */", "var a; /*logic:begin*/", "/*:begin*/"] {
            assert_eq!(mark(line), None, "{line}");
        }
    }

    /// The section a line is in, read back from it: slow, and plain to see.
    fn section<'a>(lines: &[&'a str], at: usize) -> Option<&'a str> {
        let mut ended: Vec<&str> = Vec::new();
        for line in lines[..at].iter().rev() {
            match mark(line) {
                Some((name, false)) => ended.push(name),
                Some((name, true)) => match ended.iter().position(|had| *had == name) {
                    Some(had) => drop(ended.remove(had)),
                    None => return Some(name),
                },
                None => {}
            }
        }
        None
    }

    #[test]
    fn the_section_of_every_line_is_found_in_one_pass() {
        // Every order of marks, ended out of turn, twice, or never begun.
        const LINES: [&str; 7] = ["/*a:begin*/\n", "/*a:end*/\n", "/*b:begin*/\n", "/*b:end*/\n", "<!--c:begin-->\n", "<!--c:end-->\n", "x\n"];
        for mut case in 0..LINES.len().pow(6) {
            let lines: Vec<&str> = (0..6)
                .map(|_| {
                    let line = LINES[case % LINES.len()];
                    case /= LINES.len();
                    line
                })
                .collect();
            let sections = Sections::of(&lines);
            for at in 0..=lines.len() {
                assert_eq!(sections.at(at), section(&lines, at), "{at}: {lines:?}");
            }
        }
    }

    /// A page made to be slow, as whoever publishes to a View may make one:
    /// thousands of sections left open or ended in turn, and hundreds of
    /// changes under them. Reading back from each took over a minute.
    #[test]
    fn a_page_of_thousands_of_marks_is_merged_in_no_time() {
        const PAIRS: usize = 20_000;
        let names: Vec<String> = (0..PAIRS).map(|n| format!("s{n}")).collect();
        let made = |changed: &str| {
            let mut html = String::from("<!--all:begin-->\n");
            names.iter().for_each(|name| html.push_str(&format!("/*{name}:begin*/\n")));
            names.iter().for_each(|name| html.push_str(&format!("/*{name}:end*/\n")));
            (0..600).for_each(|n| html.push_str(&format!("{changed} {n}\nkept {n}\n")));
            html
        };
        let (base, yours) = (made("was"), made("now"));
        let started = Instant::now();
        let merged = texts(&base, &yours, &base);
        // Two comparisons are bounded at 2 s each, on the slowest machine.
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
        assert_eq!((page(&merged), merged.edits.len()), (yours.as_str(), 600));
        assert!(merged.edits.iter().all(|edit| edit.name.as_deref() == Some("all")));
    }

    #[test]
    fn many_small_changes_are_held_to_the_same_room_as_few_long_ones() {
        let clash = |n: u32| StockViewClash { part: StockViewPart::Page, name: Some("a-section-with-a-rather-long-name".into()), line: Some(n), base: "\n".into(), yours: "\"\n".into(), theirs: "\u{1}\n".into() };
        let edit = |n: u32| StockViewEdit { part: StockViewPart::Page, name: None, line: Some(n), was: String::new(), now: "x\n".into() };
        let (mut clashes, mut edits) = ((0..100).map(clash).collect::<Vec<_>>(), (0..5_000).map(edit).collect::<Vec<_>>());
        assert!(held(&mut clashes, &mut edits), "left out");
        assert_eq!(clashes.len(), 100, "clashes first");
        let sent = serde_json::to_string(&clashes).unwrap().len() + serde_json::to_string(&edits).unwrap().len();
        // The brackets of the two lists besides.
        assert!((STOCK_VIEW_CHECK_MOST - 200..=STOCK_VIEW_CHECK_MOST + 4).contains(&sent), "{sent}");
        assert_eq!(edits, (0..edits.len() as u32).map(edit).collect::<Vec<_>>(), "the first of them");
    }

    #[test]
    fn an_agent_is_given_no_whole_page() {
        let long = |c: &str| c.repeat(STOCK_VIEW_TEXT_MOST + 1);
        let clash = |yours: String| StockViewClash { part: StockViewPart::Page, name: None, line: Some(1), base: "b".into(), yours, theirs: "t".into() };
        let edit = |now: String| StockViewEdit { part: StockViewPart::Page, name: None, line: Some(1), was: String::new(), now };
        let (mut clashes, mut edits) = (vec![clash("y".into())], vec![edit("n".into())]);
        assert!(!held(&mut clashes, &mut edits));
        assert_eq!((clashes, edits), (vec![clash("y".into())], vec![edit("n".into())]));
        let (mut clashes, mut edits) = (vec![clash(long("é"))], vec![edit("n".into())]);
        assert!(held(&mut clashes, &mut edits), "cut short");
        assert!(clashes[0].yours.len() <= STOCK_VIEW_TEXT_MOST && edits.len() == 1);
        let (mut clashes, mut edits) = (vec![clash(long("y")); 40], vec![edit(long("n")); 40]);
        assert!(held(&mut clashes, &mut edits), "left out");
        let all: usize = clashes.iter().map(|clash| clash.base.len() + clash.yours.len() + clash.theirs.len()).chain(edits.iter().map(|edit| edit.now.len())).sum();
        assert!(!clashes.is_empty() && all <= STOCK_VIEW_CHECK_MOST, "{all}");
    }
}
