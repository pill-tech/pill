//! What the real web views are held to, the same on both systems: the app's own built script draws in them, and what goes
//! to and fro by the main thread holds nobody up. Run by `platform::real` on Linux and by `tests/offstage_macos.rs` on a Mac,
//! each with its own main thread and its way to go once round that thread's loop (`turn`).

use std::time::{Duration, Instant};

use super::*;

/// The longest the app may be held up by a file, however slow or large it is.
pub const HELD_MOST: Duration = Duration::from_millis(1_000);

/// `f`'s answer, had off this thread while this one goes round its loop, and the longest it was kept from that.
pub fn had<T: Send + 'static>(turn: fn(), f: impl AsyncFnOnce() -> T + Send + 'static) -> (T, Duration) {
    let asker = std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f()));
    let (start, mut last, mut held) = (Instant::now(), Instant::now(), Duration::ZERO);
    while !asker.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(60), "no answer");
        turn();
        held = held.max(last.elapsed());
        last = Instant::now();
    }
    (asker.join().unwrap(), held)
}

/// The app's script as its build made it (`pill/client/app/tools/offstage-frame.mjs`), in the file `PILL_TEST_OFFSTAGE_FRAME`
/// names. None where none is named: it takes the app's packages to build, which not every machine that runs these has.
fn apps_script() -> Option<String> {
    let path = std::env::var_os("PILL_TEST_OFFSTAGE_FRAME")?;
    Some(std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("PILL_TEST_OFFSTAGE_FRAME, {}: {e}", path.display())))
}

/// An SVG file of 200 by 100 with `words` of a page in it.
fn drawing(words: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100" width="200" height="100"><rect width="200" height="100" fill="#38c"/><foreignObject width="200" height="100"><p xmlns="http://www.w3.org/1999/xhtml">{words}</p></foreignObject></svg>"##
    )
}

fn open_of(code: &str, kind: &str, text: &str, side: f64) -> Open {
    Open { code: code.to_owned(), kind: kind.to_owned(), text: text.to_owned(), side, timeout_ms: Some(LONGEST.as_millis() as u64), session_id: None }
}
fn paint_of(id: &str, across: u32, down: u32) -> Paint {
    Paint { session_id: id.to_owned(), across, down, x: 0.0, y: 0.0, w: across.into(), h: down.into(), timeout_ms: Some(LONGEST.as_millis() as u64) }
}

/// The app's own script starts as the page starts it (`PROBE` in `nativeStage.ts`), and draws each kind of file there is.
pub fn the_apps_own_script_draws<V: View>(main: impl Main, turn: fn()) {
    let Some(code) = apps_script() else {
        eprintln!("skipped: no PILL_TEST_OFFSTAGE_FRAME, the app's own script");
        return;
    };
    let draw = |kind: &'static str, text: String, side: f64, (across, down): (u32, u32)| {
        let (main, code) = (main.clone(), code.clone());
        let (got, held) = had(turn, async move || {
            let opened = open::<V>(&main, MAIN, open_of(&code, kind, &text, side)).await?;
            let png = paint::<V>(&main, MAIN, paint_of(&opened.session_id, across, down)).await;
            Ok::<_, Fault>((opened, png))
        });
        assert!(held < HELD_MOST, "{kind}: the app was held up {held:?}");
        got.unwrap_or_else(|fault| panic!("{kind}: {fault:?}"))
    };

    // The very drawing the page starts a view with, read where it is written: one that does not paint it is never used.
    let stage = include_str!("../../../client/app/src/deliverables/library/nativeStage.ts");
    let between = |from: &str, to: &str| stage.split_once(from).unwrap().1.split_once(to).unwrap().0;
    let side: u32 = between("const PROBE_SIDE = ", ";").parse().unwrap();
    let probe = between("const PROBE = `", "`;").replace("${PROBE_SIDE}", &side.to_string());
    assert!(probe.contains("<foreignObject") && !probe.contains("${"), "{probe}");
    let (started, png) = draw("drawing", probe, side.into(), (side, side));
    assert!(started.drawn && png.is_ok(), "the view starts: {started:?} {png:?}");

    // Words of a page are painted, and not only what is round them.
    let [with, without] = ["Some words", ""].map(|words| {
        let (opened, png) = draw("drawing", drawing(words), 0.0, (200, 100));
        assert!(opened.drawn && opened.session_id == started.session_id, "{opened:?}");
        png.expect("the drawing is painted")
    });
    assert_ne!(with, without, "the words are left out");

    let (opened, png) = draw("slide", drawing("A slide"), 760.0, (760, 380));
    assert!(opened.drawn && png.is_ok(), "{opened:?} {png:?}");

    let page = "<!doctype html><title>A page</title><style>h1{color:#38c}</style><h1>Its heading</h1><p>Its words.</p><script>document.title = 'run'</script>";
    let (opened, png) = draw("site", page.to_owned(), 0.0, (760, 500));
    assert!(opened.drawn && opened.title == "A page" && opened.blurb.contains("Its words"), "{opened:?}");
    png.expect("the page is painted");

    // One that is no drawing says so, and the view is as it was.
    let (opened, png) = draw("drawing", "no drawing".to_owned(), 0.0, (200, 100));
    assert!(!opened.drawn, "{opened:?}");
    assert_eq!(png, Err(Fault::Failed));
    let (opened, png) = draw("drawing", drawing("Some words"), 0.0, (200, 100));
    assert_eq!((opened.session_id, png), (started.session_id, Ok(with)));
}

/// Takes any text, and paints noise, of which a PNG is as large as they get.
const NOISE: &str = r#"
  const say = (said) => offstageNative.say(JSON.stringify({ type: "pill-offstage-native", token: offstageToken, ...said }));
  offstageNative.hear((asked) => {
    const { n } = asked;
    if (asked.t === "open") return say({ n, t: "opened", drawn: true, title: String(asked.text.length) });
    const c = document.createElement("canvas");
    [c.width, c.height] = [asked.across, asked.down];
    const ctx = c.getContext("2d", { willReadFrequently: true });
    const points = ctx.createImageData(c.width, c.height);
    for (let at = 0; at < points.data.length; at += 65536) crypto.getRandomValues(points.data.subarray(at, at + 65536));
    for (let at = 3; at < points.data.length; at += 4) points.data[at] |= 128;
    ctx.putImageData(points, 0, 0);
    say({ n, t: "painted", png: c.toDataURL("image/png").split(",")[1] });
  });
  say({ n: 0, t: "ready" });
"#;

/// The longest text and the largest picture there may be, both of which pass through the main thread.
pub fn the_most_there_may_be_holds_nothing_up<V: View>(main: impl Main, turn: fn()) {
    let started = main.clone();
    had(turn, async move || open::<V>(&started, MAIN, open_of(NOISE, "site", "", 0.0)).await.map(|_| ())).0.expect("the view starts");
    let texts = [("words", "Some words, \"quoted\", and more.\n"), ("letters of two bytes", "Zwölf Boxkämpfer jagen Viktor über den Sylter Deich.\n")];
    for (what, one) in texts {
        let text = one.repeat(TEXT_MOST / one.len());
        let (bytes, units) = (text.len(), text.encode_utf16().count());
        let (main, from) = (main.clone(), Instant::now());
        let (got, held) = had(turn, async move || open::<V>(&main, MAIN, open_of(NOISE, "site", &text, 0.0)).await.map(|o| (o.title, o.session_id)));
        eprintln!("offstage: {bytes} bytes of {what}: {:?}, the app held up {held:?}", from.elapsed());
        assert_eq!(got.expect("it is taken").0, units.to_string(), "all of it is there");
        assert!(held < HELD_MOST, "{what}: the app was held up {held:?}");
    }
    let from = Instant::now();
    let (png, held) = had(turn, async move || {
        let id = open::<V>(&main, MAIN, open_of(NOISE, "site", "", 0.0)).await?.session_id;
        paint::<V>(&main, MAIN, paint_of(&id, 2_000, 2_000)).await
    });
    let bytes = png.expect("it is painted").len();
    eprintln!("offstage: a PNG of {bytes} bytes: {:?}, the app held up {held:?}", from.elapsed());
    assert!(bytes > 12_000_000, "{bytes} bytes are not the most there may be");
    assert!(held < HELD_MOST, "the app was held up {held:?}");
}
