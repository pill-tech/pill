//! `pptx_replace_text_range` on a shape's lines: split, joined, added and
//! taken away, what new words look like, and what is refused.

mod common;

use common::*;
use pill_office::{apply_patches, inspect_pptx, OfficePatch, PatchError};
use serde_json::json;

const SLIDE: &str = "ppt/slides/slide1.xml";
const WELCOME: &str = r#"<a:p><a:pPr algn="l"/><a:r><a:rPr lang="en-US" sz="2400" b="1"/><a:t>Welcome</a:t></a:r><a:endParaRPr lang="en-US"/></a:p>"#;

const B: &str = r#"<a:rPr b="1"/>"#;
const I: &str = r#"<a:rPr i="1"/>"#;
const L: &str = r#"<a:rPr u="sng"><a:hlinkClick r:id="rId9"/></a:rPr>"#;

fn r(look: &str, text: &str) -> String {
    format!("<a:r>{look}<a:t>{text}</a:t></a:r>")
}

fn p(inside: &str) -> String {
    format!("<a:p>{inside}</a:p>")
}

/// A mark (`a:endParaRPr`) with these attributes.
fn end(attrs: &str) -> String {
    format!("<a:endParaRPr{attrs}/>")
}

/// The fixture deck with its title holding these paragraphs.
fn deck(body: &str) -> Vec<u8> {
    zip_of(&edit(pptx_parts(), SLIDE, |s| s.replacen(WELCOME, body, 1)))
}

fn body_of(bytes: &[u8]) -> String {
    let xml = entry_text(bytes, SLIDE);
    let start = xml.find("<a:lstStyle/>").unwrap() + "<a:lstStyle/>".len();
    xml[start..xml.find("</p:txBody>").unwrap()].to_string()
}

type Place = (usize, usize);

fn apply(
    bytes: &[u8],
    from: Place,
    to: Place,
    old: &str,
    new: &str,
) -> Result<Vec<u8>, PatchError> {
    let op: OfficePatch = serde_json::from_value(json!({
        "op": "pptx_replace_text_range", "slide_index": 0, "shape": { "id": 2 },
        "paragraph_index": from.0, "end_paragraph_index": to.0, "start": from.1, "end": to.1,
        "expect_text": old, "new_text": new,
    }))
    .unwrap();
    let out = apply_patches(bytes, &[op])?;
    assert!(out.preservation.ok, "{:?}", out.preservation.issues);
    Ok(out.bytes)
}

#[track_caller]
fn gives(body: &str, from: Place, to: Place, old: &str, new: &str, want: &str) {
    let out = apply(&deck(body), from, to, old, new).unwrap();
    assert_eq!(body_of(&out), want);
}

fn refused(body: &str, from: Place, to: Place, old: &str, new: &str) -> String {
    match apply(&deck(body), from, to, old, new).unwrap_err() {
        PatchError::Unsupported { reason, .. }
        | PatchError::PreconditionFailed { reason, .. }
        | PatchError::InvalidPatch { reason, .. } => reason,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_line_split_or_added_takes_the_properties_of_the_one_it_comes_from() {
    let one = format!(
        "<a:pPr lvl=\"1\"/>{}{}{}",
        r(B, "Revenue"),
        r("", " by region"),
        end(" sz=\"900\"")
    );
    // Enter in the middle of a run.
    gives(
        &p(&one),
        (0, 10),
        (0, 11),
        " ",
        "\n",
        &format!(
            "{}{}",
            p(&format!(
                "<a:pPr lvl=\"1\"/>{}{}{}",
                r(B, "Revenue"),
                r("", " by"),
                end(" sz=\"900\"")
            )),
            p(&format!(
                "<a:pPr lvl=\"1\"/>{}{}",
                r("", "region"),
                end(" sz=\"900\"")
            )),
        ),
    );
    // Two lines after it, one with no words: it holds their look.
    gives(
        &p(&one),
        (0, 17),
        (0, 17),
        "",
        "\n\nB",
        &format!(
            "{}{}{}",
            p(&one),
            p("<a:pPr lvl=\"1\"/><a:endParaRPr/>"),
            p(&format!(
                "<a:pPr lvl=\"1\"/>{}{}",
                r("", "B"),
                end(" sz=\"900\"")
            )),
        ),
    );
    // Enter at its start: a line with the look of the words it stood before.
    gives(
        &p(&r(B, "Plan")),
        (0, 0),
        (0, 0),
        "",
        "\n",
        &format!("{}{}", p(&end(" b=\"1\"")), p(&r(B, "Plan"))),
    );
}

#[test]
fn a_line_taken_away_leaves_the_others_as_they_were() {
    let [a, b, c] = [
        p(&format!(
            "<a:pPr lvl=\"1\"/>{}{}",
            r(B, "A"),
            end(" b=\"1\"")
        )),
        p(&format!("<a:pPr lvl=\"2\"/>{}", r(I, "Bee"))),
        p(&format!(
            "<a:pPr lvl=\"3\"/>{}{}",
            r("", "C"),
            end(" i=\"1\"")
        )),
    ];
    let all = format!("{a}{b}{c}");
    gives(&all, (0, 1), (1, 3), "\nBee", "", &format!("{a}{c}"));
    gives(&all, (1, 0), (2, 0), "Bee\n", "", &format!("{a}{c}"));
    gives(&all, (0, 0), (1, 0), "A\n", "", &format!("{b}{c}"));
    gives(&all, (0, 0), (2, 0), "A\nBee\n", "", &c);
    gives(&all, (0, 1), (2, 1), "\nBee\nC", "", &a);
    // A blank line stays as it was, above or below the one taken away.
    let blank = p(&end(" sz=\"800\""));
    gives(&format!("{blank}{b}"), (0, 0), (1, 3), "\nBee", "", &blank);
    gives(&format!("{b}{blank}"), (0, 0), (1, 0), "Bee\n", "", &blank);
}

#[test]
fn lines_joined_keep_their_runs_and_the_first_ones_properties() {
    let body = format!(
        "{}{}",
        p(&format!("<a:pPr lvl=\"1\"/>{}", r(B, "Revenue"))),
        p(&format!(
            "<a:pPr lvl=\"2\"/>{}{}{}",
            r("", "by "),
            r(I, "region"),
            end(" sz=\"900\"")
        )),
    );
    gives(
        &body,
        (0, 7),
        (1, 0),
        "\n",
        " ",
        &p(&format!(
            "<a:pPr lvl=\"1\"/>{}{}{}{}",
            r(B, "Revenue "),
            r("", "by "),
            r(I, "region"),
            end(" sz=\"900\""),
        )),
    );
    // Across both: new words look like the first replaced, each line keeps its own properties.
    gives(
        &body,
        (0, 3),
        (1, 3),
        "enue\nby ",
        "\u{b}x\ny",
        &format!(
            "{}{}",
            p(&format!(
                "<a:pPr lvl=\"1\"/>{}<a:br>{B}</a:br>{}",
                r(B, "Rev"),
                r(B, "x")
            )),
            p(&format!(
                "<a:pPr lvl=\"2\"/>{}{}{}",
                r(B, "y"),
                r(I, "region"),
                end(" sz=\"900\"")
            )),
        ),
    );
}

#[test]
fn lines_joined_keep_the_firsts_attributes_and_the_names_the_last_ones_words_need() {
    const X: &str = r#" xmlns:x="urn:x""#;
    const Y: &str = r#" xmlns:x="urn:y""#;
    const MC: &str = r#" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:x="urn:x""#;
    let own = r#"<a:rPr i="1"><a:extLst><a:ext uri="{1}"><x:own/></a:ext></a:extLst></a:rPr>"#;
    let line = |attrs: &str, inside: &str| format!("<a:p{attrs}>{inside}</a:p>");
    let two = |one: &str, other: &str, look: &str| {
        format!("{}{}", line(one, &r(B, "A")), line(other, &r(look, "b")))
    };
    for (one, other, look, want) in [
        ("", X, own, X),
        (X, X, own, X),
        (X, "", I, X),
        // Each stands for the one it is read by: the first's own stay.
        (
            r#" x:n="1" xmlns:x="urn:x""#,
            r#" xmlns:x="urn:x" x:n="2""#,
            own,
            r#" x:n="1" xmlns:x="urn:x""#,
        ),
        // The slide's own names said again are said once.
        (
            "",
            r#" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
            L,
            "",
        ),
    ] {
        gives(
            &two(one, other, look),
            (0, 1),
            (1, 0),
            "\n",
            " ",
            &line(want, &format!("{}{}", r(B, "A "), r(look, "b"))),
        );
    }
    // One name for two things, or one that only the last says may be passed over: refused.
    let skips = format!("{MC} mc:Ignorable=\"x\"");
    for (one, other) in [(X, Y), ("", r#" xmlns:r="urn:r""#), (MC, &skips)] {
        let said = refused(&two(one, other, own), (0, 1), (1, 0), "\n", " ");
        assert!(said.contains("cannot be joined"), "{one} {other}: {said}");
    }
}

#[test]
fn a_plain_line_emptied_under_a_bold_one_stays_plain_and_keeps_its_language() {
    const LANG: &str = r#" lang="fr-FR" dirty="0""#;
    let bold = p(&r(B, "Head"));
    let quiet = format!("<a:rPr{LANG}/>");
    let left = format!("<a:endParaRPr{LANG} ></a:endParaRPr>");
    let under = |inside: &str| format!("{bold}{}", p(inside));
    for (line, emptied) in [
        (r(&quiet, "x"), &left),
        // Its own mark said as little, or the language was the mark's alone.
        (
            format!("{}{}", r(&quiet, "x"), end(" lang=\"en-US\"")),
            &left,
        ),
        (format!("{}{}", r("", "x"), end(LANG)), &left),
        // A link's words: the link goes, what is under it was plain.
        (
            r(
                &format!("<a:rPr{LANG}><a:hlinkClick r:id=\"rId9\"/></a:rPr>"),
                "x",
            ),
            &left,
        ),
    ] {
        gives(&under(&line), (1, 0), (1, 1), "x", "", &under(emptied));
    }
    // The next words are plain, in its language; so are those of a line added there first.
    gives(
        &under(&left),
        (1, 0),
        (1, 0),
        "",
        "y",
        &under(&format!("{}{left}", r(&quiet, "y"))),
    );
    gives(
        &under(&left),
        (1, 0),
        (1, 0),
        "",
        "\n",
        &format!("{}{}", under(&left), p(&left)),
    );
    // Emptied again, the same mark: saves do not pile up.
    gives(
        &under(&format!("{}{left}", r(&quiet, "y"))),
        (1, 0),
        (1, 1),
        "y",
        "",
        &under(&left),
    );
    // A blank line's own, in one tag, still says nothing: the heading's look.
    let blank = end(LANG);
    gives(
        &under(&blank),
        (1, 0),
        (1, 0),
        "",
        "y",
        &under(&format!("{}{blank}", r(B, "y"))),
    );
    // A break taken from a shape with no words says nothing of them either.
    gives(
        &p(&format!("<a:br>{quiet}</a:br>")),
        (0, 0),
        (0, 1),
        "\u{b}",
        "",
        &p(&blank),
    );
}

/// A mark whose link is taken out is a blank line's as any other: written by
/// `pptx_replace_text` in two tags (bytes kept proposals are held to), or by
/// another program.
#[test]
fn a_blank_bold_line_whose_mark_lost_its_link_stays_bold() {
    const LINK: &str = r#"<a:hlinkClick r:id="rId9"/>"#;
    let bold = |text: &str| r(r#"<a:rPr lang="en-US" b="1"/>"#, text);
    for lang in [r#" lang="en-US""#, ""] {
        let linked = format!("<a:endParaRPr{lang}>{LINK}</a:endParaRPr>");
        let dropped = format!("<a:endParaRPr{lang}></a:endParaRPr>");
        let ops: Vec<OfficePatch> = serde_json::from_value(json!([{
            "op": "pptx_replace_text", "slide_index": 0, "shape_index": 0,
            "expect_text": "Plan", "new_text": "Plan\n",
        }]))
        .unwrap();
        let body = p(&format!("{}{linked}", bold("Plan")));
        let out = apply_patches(&deck(&body), &ops).unwrap().bytes;
        let first = p(&format!("{}{dropped}", bold("Plan")));
        assert_eq!(body_of(&out), format!("{first}{}", p(&dropped)));
        let typed = apply(&out, (1, 0), (1, 0), "", "x").unwrap();
        let want = format!("{first}{}", p(&format!("{}{dropped}", bold("x"))));
        assert_eq!(body_of(&typed), want);

        // A line added before one whose mark still has its link.
        let under = |mark: &str| format!("{}{}", p(&bold("Plan")), p(mark));
        let split = apply(&deck(&under(&linked)), (1, 0), (1, 0), "", "\n").unwrap();
        let typed = apply(&split, (1, 0), (1, 0), "", "x").unwrap();
        let said = body_of(&typed);
        assert!(
            said.starts_with(&format!("{}<a:p>{}", p(&bold("Plan")), bold("x"))),
            "{said}"
        );
    }
}

#[test]
fn an_edit_within_one_paragraph_is_written_without_its_last_one() {
    let op = |last: Option<usize>| OfficePatch::PptxReplaceTextRange {
        slide_index: 0,
        slide_id: None,
        shape: serde_json::from_value(json!({ "id": 2 })).unwrap(),
        paragraph_index: 0,
        end_paragraph_index: last,
        start: 0,
        end: 1,
        expect_text: "a".into(),
        new_text: "b".into(),
        expected_hash: None,
    };
    let one = serde_json::to_value(op(None)).unwrap();
    assert!(one.get("end_paragraph_index").is_none(), "{one}");
    assert_eq!(
        serde_json::to_value(op(Some(1))).unwrap()["end_paragraph_index"],
        1
    );
    serde_json::from_value::<OfficePatch>(one).unwrap();
}

#[test]
fn a_line_emptied_keeps_its_words_look_for_the_next_ones() {
    let rich = r#"<a:rPr lang="en-US" sz="2400" strike="sngStrike"><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></a:rPr>"#;
    let mark = rich.replace("a:rPr", "a:endParaRPr");
    let bold = p(&r(B, "A"));
    let body = format!(
        "{bold}{}",
        p(&format!(
            "{}{}{}",
            r(rich, "Plan"),
            r(I, " x"),
            end(" lang=\"en-US\"")
        ))
    );
    gives(
        &body,
        (1, 0),
        (1, 6),
        "Plan x",
        "",
        &format!("{bold}{}", p(&mark)),
    );
    gives(
        &format!("{bold}{}", p(&mark)),
        (1, 0),
        (1, 0),
        "",
        "New",
        &format!("{bold}{}", p(&format!("{}{mark}", r(rich, "New")))),
    );
    // All of it gone: one line, in the first words' look.
    gives(&body, (0, 0), (1, 6), "A\nPlan x", "", &p(&end(" b=\"1\"")));
    // A link is its words' alone.
    gives(
        &p(&r(L, "site")),
        (0, 0),
        (0, 4),
        "site",
        "",
        &p(&end(" u=\"sng\"")),
    );
    // Plain words leave a plain mark, never the bold line's beside it.
    gives(
        &format!("{bold}{}", p(&r("", "x"))),
        (1, 0),
        (1, 1),
        "x",
        "",
        &format!("{bold}{}", p("<a:endParaRPr/>")),
    );
    gives(
        &format!("{bold}{}", p("<a:endParaRPr/>")),
        (1, 0),
        (1, 0),
        "",
        "y",
        &format!(
            "{bold}{}",
            p(&format!("<a:r><a:rPr/><a:t>y</a:t></a:r>{}", end("")))
        ),
    );
}

#[test]
fn first_words_of_a_line_that_says_nothing_look_like_the_nearest_lines() {
    let body = format!(
        "{}<a:p/>{}",
        p(&format!("{}{}", r(I, "a"), r(B, "b"))),
        p(&r("", "c"))
    );
    gives(
        &body,
        (1, 0),
        (1, 0),
        "",
        "x",
        &body.replace("<a:p/>", &p(&r(B, "x"))),
    );
    gives(
        &format!("<a:p/>{}", p(&r(I, "c"))),
        (0, 0),
        (0, 0),
        "",
        "x",
        &format!("{}{}", p(&r(I, "x")), p(&r(I, "c"))),
    );
    gives(
        "<a:p/>",
        (0, 0),
        (0, 0),
        "",
        "x\ny",
        &format!("{}{}", p(&r("", "x")), p(&r("", "y"))),
    );
    // Beside soft breaks alone: the nearest run's look, else the break's own.
    let br = format!("<a:br>{I}</a:br>");
    gives(
        &p(&format!("{}{br}", r(B, "Plan"))),
        (0, 5),
        (0, 5),
        "",
        "x",
        &p(&format!("{}{br}{}", r(B, "Plan"), r(B, "x"))),
    );
    gives(
        &p(&format!("{br}{br}")),
        (0, 1),
        (0, 1),
        "",
        "x",
        &p(&format!("{br}{}{br}", r(I, "x"))),
    );
}

#[test]
fn a_blank_line_that_says_its_language_alone_gives_its_first_words_the_nearest_lines_look() {
    const QUIET: &str = r#" lang="en-US" dirty="0""#;
    let bold = |text: &str| r(r#"<a:rPr lang="en-US" b="1"/>"#, text);
    let typed = |line: &str, at: usize, want: &str| {
        let whole = |middle: &str| format!("{}{}{}", p(&bold("One")), p(middle), p(&bold("Two")));
        gives(&whole(line), (1, at), (1, at), "", "x", &whole(want));
    };
    let mark = end(QUIET);
    typed(&mark, 0, &format!("{}{mark}", bold("x")));
    // A soft break's own says as little.
    let br = format!("<a:br><a:rPr{QUIET}/></a:br>");
    typed(
        &format!("{br}{mark}"),
        1,
        &format!("{br}{}{mark}", bold("x")),
    );
    // One that says a look is taken, a plain field's words too.
    let small = end(" lang=\"en-US\" sz=\"900\"");
    typed(
        &small,
        0,
        &format!("{}{small}", r(r#"<a:rPr lang="en-US" sz="900"/>"#, "x")),
    );
    let fld = r#"<a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr lang="en-US"/><a:t>12</a:t></a:fld>"#;
    typed(
        fld,
        2,
        &format!("{fld}{}", r(r#"<a:rPr lang="en-US"/>"#, "x")),
    );
    // The line below where there is none above; its link stays its own.
    let link = r(
        r#"<a:rPr u="sng"><a:hlinkClick r:id="rId9"/></a:rPr>"#,
        "site",
    );
    gives(
        &format!("{}{}", p(&mark), p(&link)),
        (0, 0),
        (0, 0),
        "",
        "x",
        &format!(
            "{}{}",
            p(&format!("{}{mark}", r(r#"<a:rPr u="sng"/>"#, "x"))),
            p(&link)
        ),
    );
    // No words anywhere: the line's language is kept.
    gives(
        &p(&mark),
        (0, 0),
        (0, 0),
        "",
        "x",
        &p(&format!("{}{mark}", r(&format!("<a:rPr{QUIET}/>"), "x"))),
    );
}

#[test]
fn runs_that_look_the_same_do_not_pile_up() {
    let mut bytes = deck(&p(&r(B, "Plan")));
    for n in 4..16 {
        bytes = apply(&bytes, (0, n), (0, n), "", "x").unwrap();
    }
    assert_eq!(body_of(&bytes), p(&r(B, "Planxxxxxxxxxxxx")));
    // Runs piled up before are one again where the edit touches them; the rest stay.
    let piled = format!(
        "{}{}{}{}{}",
        r(I, "a"),
        r(I, "b"),
        r(B, "c"),
        r(B, "d"),
        r("", "e")
    );
    gives(
        &p(&piled),
        (0, 4),
        (0, 4),
        "",
        "x",
        &p(&format!(
            "{}{}{}{}",
            r(I, "a"),
            r(I, "b"),
            r(B, "cdx"),
            r("", "e")
        )),
    );
    // The word between them taken away.
    gives(
        &p(&format!("{}{}{}", r("", "a "), r(B, "b"), r("", " c"))),
        (0, 2),
        (0, 3),
        "b",
        "",
        &p(&r("", "a  c")),
    );
}

#[test]
fn words_typed_at_a_links_edge_stay_out_of_it() {
    const PLAIN: &str = r#"<a:rPr u="sng"/>"#;
    let site = r(L, "site");
    gives(
        &p(&site),
        (0, 4),
        (0, 4),
        "",
        " now",
        &p(&format!("{site}{}", r(PLAIN, " now"))),
    );
    gives(
        &p(&site),
        (0, 0),
        (0, 0),
        "",
        "Our ",
        &p(&format!("{}{site}", r(PLAIN, "Our "))),
    );
    gives(
        &p(&site),
        (0, 4),
        (0, 4),
        "",
        "\nNext",
        &format!("{}{}", p(&site), p(&r(PLAIN, "Next"))),
    );
    // Letters that carry its last word on are its own, as are words put inside it.
    gives(
        &p(&site),
        (0, 4),
        (0, 4),
        "",
        "s now",
        &p(&format!("{}{}", r(L, "sites"), r(PLAIN, " now"))),
    );
    gives(&p(&site), (0, 2), (0, 2), "", " ", &p(&r(L, "si te")));
    let two = format!("{}{}", r(L, "my "), r(&L.replace("sng", "dbl"), "site"));
    gives(
        &p(&two),
        (0, 3),
        (0, 3),
        "",
        "- ",
        &p(&two.replace("my ", "my - ")),
    );
    gives(&p(&site), (0, 0), (0, 4), "site", "page", &p(&r(L, "page")));
}

#[test]
fn words_go_beside_a_field_and_never_into_one() {
    let fld = r#"<a:fld id="{B6F15528-21DE-4FAA-801E-634DDDAF4B2B}" type="slidenum"><a:rPr b="1"/><a:t>12</a:t></a:fld>"#;
    gives(
        &p(fld),
        (0, 2),
        (0, 2),
        "",
        " of 9",
        &p(&format!("{fld}{}", r(B, " of 9"))),
    );
    gives(
        &p(fld),
        (0, 0),
        (0, 0),
        "",
        "Page ",
        &p(&format!("{}{fld}", r(B, "Page "))),
    );
    gives(
        &p(fld),
        (0, 2),
        (0, 2),
        "",
        "\nx",
        &format!("{}{}", p(fld), p(&r(B, "x"))),
    );
    let two = format!("{}{}", p(&r(I, "a")), p(fld));
    for (from, to, old, new) in [
        ((1, 1), (1, 1), "", "x"),
        ((1, 0), (1, 2), "12", "x"),
        ((0, 1), (1, 2), "\n12", ""),
        ((0, 1), (1, 1), "\n1", ""),
    ] {
        assert_eq!(
            refused(&two, from, to, old, new),
            "the text holds a field there; edit it in the full editor"
        );
    }
    // Up to one, the lines join round it.
    gives(
        &two,
        (0, 1),
        (1, 0),
        "\n",
        "",
        &p(&format!("{}{fld}", r(I, "a"))),
    );
}

#[test]
fn a_range_that_does_not_read_as_expected_is_refused() {
    let body = format!("{}{}", p(&r(B, "one")), p(&r(I, "two")));
    for (from, to, old, why) in [
        ((0, 1), (1, 1), "ne t", "expected"),
        ((0, 1), (2, 0), "ne\n", "has no paragraph 2"),
        ((1, 0), (0, 3), "", "runs backwards"),
        ((0, 2), (0, 1), "", "runs backwards"),
        ((0, 4), (1, 0), "", "outside paragraph 0's 3 characters"),
        ((0, 1), (1, 4), "", "outside paragraph 1's 3 characters"),
    ] {
        let said = refused(&body, from, to, old, "x");
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn a_style_on_lines_with_no_words_waits_on_their_end_mark() {
    let style = |body: &str, style: serde_json::Value| {
        let op = json!([{ "op": "pptx_set_shape_style", "slide_index": 0, "shape": { "id": 2 }, "style": style }]);
        let ops: Vec<OfficePatch> = serde_json::from_value(op).unwrap();
        apply_patches(&deck(body), &ops).unwrap().bytes
    };
    let text = json!({ "text": { "bold": true, "size_pt": 24 } });
    let mark = end(" b=\"1\" sz=\"2400\"");
    let out = style("<a:p></a:p><a:p/>", text.clone());
    assert_eq!(body_of(&out), format!("{0}{0}", p(&mark)));
    let out = apply(&out, (1, 0), (1, 0), "", "Two").unwrap();
    assert!(body_of(&out).contains(r#"<a:r><a:rPr b="1" sz="2400"/><a:t>Two</a:t></a:r>"#));
    let shape = &inspect_pptx(&out).unwrap().slides[0].shapes[0];
    assert_eq!(
        (shape.text.as_str(), shape.bold, shape.font_size_pt),
        ("\nTwo", Some(true), Some(24.0))
    );
    // With the alignment beside it, in their order.
    let both = json!({ "alignment": "center", "text": { "bold": true, "size_pt": 24 } });
    assert_eq!(
        body_of(&style("<a:p></a:p><a:p/>", both)),
        format!("{0}{0}", p(&format!("<a:pPr algn=\"ctr\"/>{mark}")))
    );
}

#[test]
fn a_blank_line_written_whole_holds_the_texts_look() {
    let op = json!([{ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": { "id": 2 }, "expect_text": "Plan", "new_text": "Plan\n" }]);
    let ops: Vec<OfficePatch> = serde_json::from_value(op).unwrap();
    let body = p(&format!("{}{}", r(B, "Plan"), end(" lang=\"en-US\"")));
    let out = apply_patches(&deck(&body), &ops).unwrap().bytes;
    assert_eq!(body_of(&out), format!("{body}{}", p(&end(" b=\"1\""))));
}
