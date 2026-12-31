//! An Android sandbox's phone: a container on a Linux sandbox, driven by the
//! `adb` its template comes with, its points the phone's own pixels.
//!
//! What `adb shell` runs passes two shells, the sandbox's and the phone's:
//! a line for the phone is quoted for it first, then whole for the sandbox,
//! so a text, address or name is never read as anything else by either.

use crate::screen::{not_done, picture, ran_answer, shell, Act, Chord, Does, Ran, Way};
use crate::*;
use pill_sandbox_sdk::protocol::ScreenActionAnswer;

/// The most characters one `input text` types; more go in several.
const TEXT_PIECE: usize = 400;
/// How long a finger is held for a `right_click`: a long press.
const LONG_PRESS_MS: u32 = 700;
const SWIPE_MS: u32 = 300;

/// Waits until the phone has booted (`sys.boot_completed`), or `deadline`
/// is near: whether it has.
pub fn booted_within(api: &Api, env: &Env, id: &str, deadline: &Deadline) -> Result<bool, Fail> {
    let line = format!("docker exec {ANDROID_CONTAINER} getprop sys.boot_completed");
    loop {
        let left = deadline.left();
        if left < Duration::from_secs(1) {
            return Ok(false);
        }
        let how = Asking { retry_for: Duration::ZERO, poll: env.poll, most: left, quiet: true };
        match command(api, id, &line, None, 10, how) {
            Ok(done) if done.get("stdout").and_then(Value::as_str).is_some_and(|out| out.lines().any(|l| l.trim() == "1")) => return Ok(true),
            // Its container is not up yet, or it has not booted.
            Ok(_) => {}
            // No key, no sandbox, no such right, or let go of: no wait mends it.
            Err(fail) if matches!(fail.code.as_str(), codes::UNAUTHORIZED | codes::NOT_FOUND | codes::PAYMENT_REQUIRED | codes::CANCELLED) => return Err(fail),
            Err(_) => {}
        }
        api.pause(env.poll.min(deadline.left()));
    }
}

/// One action on the phone.
pub(crate) fn action(api: &Api, env: &Env, id: &str, act: &Act, deadline: &Deadline) -> Result<ScreenActionAnswer, Fail> {
    let line = match line(act)? {
        Asked::Line(line) => line,
        Asked::Cannot(why) => return Ok(not_done(why)),
    };
    let ran = shell(api, env, id, &line, None, Does::of(act), deadline)?;
    if ran.exit == 127 {
        return Err(Fail::unsupported(format!("the sandbox has no Android to drive: {}", ran.why())));
    }
    Ok(answer(act, &ran))
}

/// What the phone printed as the action's answer. `am`, `monkey` and
/// `uiautomator` say a failure in words and still exit 0.
fn answer(act: &Act, ran: &Ran) -> ScreenActionAnswer {
    let said = |words: &[&str]| words.iter().any(|w| ran.stdout.contains(w) || ran.stderr.contains(w));
    match act {
        Act::Screenshot => picture(ran),
        Act::OpenUrl(_) if said(&["Error:", "Exception"]) => not_done(ran.why()),
        Act::LaunchApp(app) if said(&["monkey aborted", "No activities found"]) => not_done(format!("no app `{app}` that opens is on the phone")),
        Act::Tree { .. } => match hierarchy(&ran.stdout) {
            Some(xml) => ScreenActionAnswer { ok: true, text: Some(xml.to_owned()), ..ScreenActionAnswer::default() },
            None => not_done(format!("the phone's screen could not be read: {}", ran.why())),
        },
        // What the tools print of a tap or a launch says nothing.
        Act::ListWindows => ran_answer(ran),
        _ if ran.exit != 0 => not_done(ran.why()),
        _ => ScreenActionAnswer { ok: true, ..ScreenActionAnswer::default() },
    }
}

/// `uiautomator dump`'s XML alone: it says where it wrote it after.
fn hierarchy(out: &str) -> Option<&str> {
    const END: &str = "</hierarchy>";
    let from = out.find("<?xml").or_else(|| out.find("<hierarchy"))?;
    let to = out.rfind(END)? + END.len();
    (from < to).then(|| &out[from..to])
}

/// The line that does an action, or why none can.
#[derive(Debug, PartialEq)]
enum Asked {
    Line(String),
    Cannot(&'static str),
}

/// `argv` run on the phone, quoted for its shell.
fn on_phone(argv: &[&str]) -> String {
    shell_line(&argv.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

/// A script of the phone's own shell, quoted for the sandbox's.
fn adb_shell(script: &str) -> String {
    shell_line(&["adb".to_owned(), "shell".to_owned(), script.to_owned()])
}

/// The line that takes the phone's picture by way of `file`, only the
/// sandbox's user's to read: in a pipe, `base64` would exit 0 for an `adb`
/// that is missing or failed.
fn screenshot(file: &str) -> String {
    format!(
        "command -v adb >/dev/null || {{ echo 'adb is not in the sandbox' >&2; exit 127; }}; umask 077; adb exec-out screencap -p > {file}; x=$?; \
if [ $x -eq 0 ]; then base64 < {file}; x=$?; fi; rm -f {file}; exit $x"
    )
}

fn line(act: &Act) -> Result<Asked, Fail> {
    let swipe = |from: (i32, i32), to: (i32, i32), ms: u32| format!("input swipe {} {} {} {} {ms}", from.0, from.1, to.0, to.1);
    let script = match act {
        Act::Screenshot => return Ok(Asked::Line(screenshot(&scratch_file("phone")))),
        Act::Tree { .. } => return Ok(Asked::Line("adb exec-out uiautomator dump /dev/tty".into())),
        Act::Click { at: (x, y), button: "left", twice: false } => format!("input tap {x} {y}"),
        Act::Click { at: (x, y), button: "left", twice: true } => format!("input tap {x} {y} && input tap {x} {y}"),
        // A phone's menu for what is under a finger: held, not pressed.
        Act::Click { at, button: "right", .. } => swipe(*at, *at, LONG_PRESS_MS),
        Act::Click { .. } => return Ok(Asked::Cannot("a phone has no middle button")),
        Act::Move(_) => return Ok(Asked::Cannot("a phone has no pointer to move")),
        Act::Drag { from, to, ms, .. } => swipe(*from, *to, ms.unwrap_or(SWIPE_MS).max(1)),
        Act::Scroll { at, way, amount } => scroll(*at, *way, *amount),
        Act::Type(text) => match typed(text) {
            Some(script) => script,
            None => return Ok(Asked::Cannot("a phone is typed plain ASCII alone (`input text`): paste or enter other characters in the app itself")),
        },
        Act::Key(chord) => match keycode(chord) {
            Some(code) => format!("input keyevent {code}"),
            None => return Ok(Asked::Cannot("a phone takes one key at a time: back, home, recents, enter, backspace, tab, escape, a letter or digit, or a KEYCODE_ name")),
        },
        Act::OpenUrl(url) => on_phone(&["am", "start", "-a", "android.intent.action.VIEW", "-d", url]),
        Act::LaunchApp(app) => on_phone(&["monkey", "-p", package(app)?, "-c", "android.intent.category.LAUNCHER", "1"]),
        Act::ListWindows => "dumpsys window | grep -E 'mCurrentFocus|mFocusedApp'".to_owned(),
        Act::Tool { .. } => return Err(Fail::unsupported("an Android sandbox has no computer-use server: its actions are `adb`'s")),
    };
    Ok(Asked::Line(adb_shell(&script)))
}

/// An app's package name, as Android takes one: letters, digits, `_` and
/// `.`, beginning with a letter.
fn package(app: &str) -> Result<&str, Fail> {
    if app.len() <= 255 && app.starts_with(|c: char| c.is_ascii_alphabetic()) && app.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_')) {
        return Ok(app);
    }
    Err(Fail::invalid_input("`app` is an Android package's name (`com.android.settings`)"))
}

/// A swipe that turns the page `amount` notches, a tenth of the screen
/// each: about `at`, or the screen's middle, and never off its edge. Down
/// shows what is below, so the finger goes up.
fn scroll(at: Option<(i32, i32)>, way: Way, amount: u32) -> String {
    let (x, y) = at.map_or_else(|| ("$((w / 2))".to_owned(), "$((h / 2))".to_owned()), |(x, y)| (x.to_string(), y.to_string()));
    let (most, middle) = if matches!(way, Way::Up | Way::Down) { ("h", "y") } else { ("w", "x") };
    // `a` and `b`: the two ends of it, `a` nearer the top or the left.
    let ends = match way {
        Way::Up => "$x $a $x $b",
        Way::Down => "$x $b $x $a",
        Way::Left => "$a $y $b $y",
        Way::Right => "$b $y $a $y",
    };
    // `wm size` says the size it has, then the one it was set to.
    format!(
        "s=$(wm size | tail -n 1); s=${{s##* }}; w=${{s%x*}}; h=${{s#*x}}; x={x}; y={y}; d=$(({most} * {} / 20)); a=$(({middle} - d)); b=$(({middle} + d)); \
[ $a -ge 1 ] || a=1; [ $b -lt ${most} ] || b=$(({most} - 2)); input swipe {ends} {SWIPE_MS}",
        amount.min(8)
    )
}

/// `input text` for a text, a line break and a tab as their keys; none for
/// one it cannot type. It reads `%s` as a space, so a space is written so,
/// and a `%s` that is meant is typed in two.
fn typed(text: &str) -> Option<String> {
    let text = text.replace("\r\n", "\n");
    if !text.chars().all(|c| matches!(c, ' '..='~' | '\n' | '\t' | '\r')) {
        return None;
    }
    let mut steps: Vec<String> = Vec::new();
    let mut piece = String::new();
    let flush = |piece: &mut String, steps: &mut Vec<String>| {
        if !piece.is_empty() {
            steps.push(on_phone(&["input", "text", &std::mem::take(piece).replace(' ', "%s")]));
        }
    };
    for c in text.chars() {
        match c {
            '\n' | '\r' | '\t' => {
                flush(&mut piece, &mut steps);
                steps.push(format!("input keyevent {}", if c == '\t' { "KEYCODE_TAB" } else { "KEYCODE_ENTER" }));
            }
            c => {
                if piece.len() >= TEXT_PIECE || (c == 's' && piece.ends_with('%')) {
                    flush(&mut piece, &mut steps);
                }
                piece.push(c);
            }
        }
    }
    flush(&mut piece, &mut steps);
    Some(steps.join(" && "))
}

/// Android's name for a key; none for a chord or one it has none for.
fn keycode(chord: &Chord) -> Option<String> {
    if !chord.held.is_empty() {
        return None;
    }
    let key = chord.key.as_str();
    if let Some(name) = key.strip_prefix("KEYCODE_") {
        let known = !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        return known.then(|| key.to_owned());
    }
    let name = match key {
        "back" => "BACK",
        "home" => "HOME",
        "recents" | "overview" | "app_switch" => "APP_SWITCH",
        "enter" => "ENTER",
        "backspace" => "DEL",
        "delete" => "FORWARD_DEL",
        "tab" => "TAB",
        "escape" => "ESCAPE",
        "space" => "SPACE",
        "up" => "DPAD_UP",
        "down" => "DPAD_DOWN",
        "left" => "DPAD_LEFT",
        "right" => "DPAD_RIGHT",
        "pageup" => "PAGE_UP",
        "pagedown" => "PAGE_DOWN",
        "end" => "MOVE_END",
        "menu" => "MENU",
        "power" => "POWER",
        "volume_up" => "VOLUME_UP",
        "volume_down" => "VOLUME_DOWN",
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => return Some(format!("KEYCODE_{}", key.to_ascii_uppercase())),
        _ => return None,
    };
    Some(format!("KEYCODE_{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(key: &str) -> Chord {
        Chord { held: Vec::new(), key: key.into() }
    }

    /// Runs a line as the sandbox would, `adb shell` handing its script to a
    /// second shell as the phone's does, where `input`, `am` and `monkey` say
    /// each argument they were given.
    #[cfg(unix)]
    fn phone(act: &Act, wm: &str) -> String {
        let Asked::Line(line) = line(act).unwrap() else { panic!("{act:?} cannot be done") };
        let dir = std::env::temp_dir().join(format!("pill-instabox-phone-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = |name: &str, script: String| {
            use std::os::unix::fs::PermissionsExt;
            let file = dir.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        // As `adb shell` does: its arguments joined by spaces, for one shell.
        tool("adb", "shift; exec sh -c \"$*\"".into());
        for name in ["input", "am", "monkey"] {
            tool(name, format!("printf '{name}'; printf '[%s]' \"$@\"; echo"));
        }
        tool("wm", format!("printf '{wm}'"));
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let out = std::process::Command::new("sh").arg("-c").arg(line).env("PATH", path).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// A phone's picture is a whole one or none: an `adb` that is missing is
    /// `127` (the sandbox has no Android), and one that failed, or was cut
    /// off and still ended well, is never a picture. Nothing is left behind,
    /// and what was there meanwhile was the user's alone.
    #[cfg(unix)]
    #[test]
    fn a_phone_s_picture_is_whole_or_none() {
        use std::os::unix::fs::PermissionsExt;
        let whole = "\\211PNG\\r\\n\\032\\n\\000\\000\\000\\rIHDR\\000\\000\\002\\320\\000\\000\\005\\000 pixels ";
        let end = "\\000\\000\\000\\000IEND\\256B\\140\\202";
        let dir = std::env::temp_dir().join(format!("pill-instabox-picture-{}", std::process::id()));
        let file = dir.join("shot");
        let run = |adb: Option<String>| {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut path = dir.display().to_string();
            if let Some(script) = adb {
                std::fs::write(dir.join("adb"), format!("#!/bin/sh\n[ \"$*\" = 'exec-out screencap -p' ] || exit 9\nls -l {} | cut -c1-10 > {}\n{script}\n", file.display(), dir.join("mode").display())).unwrap();
                std::fs::set_permissions(dir.join("adb"), std::fs::Permissions::from_mode(0o755)).unwrap();
                path = format!("{path}:{}", std::env::var("PATH").unwrap());
            }
            let out = std::process::Command::new("/bin/sh").arg("-c").arg(screenshot(&file.display().to_string())).env("PATH", path).output().unwrap();
            assert!(!file.exists(), "nothing is left behind");
            let ran = Ran { stdout: String::from_utf8(out.stdout).unwrap(), stderr: String::from_utf8(out.stderr).unwrap(), exit: out.status.code().unwrap().into() };
            (ran.exit, answer(&Act::Screenshot, &ran))
        };
        let (exit, shot) = run(Some(format!("printf '{whole}{end}'")));
        assert_eq!((exit, shot.ok, shot.width, shot.height), (0, true, Some(720), Some(1280)), "{:?}", shot.text);
        assert_eq!(std::fs::read_to_string(dir.join("mode")).unwrap().trim(), "-rw-------");
        for (script, exit, why) in [
            (format!("printf '{whole}'"), 0, "cut short"),
            (format!("printf '{whole}{end}'; echo 'error: closed' >&2; exit 1"), 1, "error: closed"),
            ("echo 'error: no devices/emulators found' >&2; exit 1".to_owned(), 1, "no devices"),
        ] {
            let (ended, shot) = run(Some(script.clone()));
            assert_eq!((ended, shot.ok, shot.image_base64), (exit, false, None), "{script}");
            assert!(shot.text.as_ref().unwrap().contains(why), "{script}: {:?}", shot.text);
        }
        assert_eq!(run(None).0, 127, "no `adb`: `unsupported`");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn what_is_typed_reaches_the_phone_as_it_is_and_runs_nothing() {
        let typed = |text: &str| phone(&Act::Type(text.into()), "");
        assert_eq!(typed("hello world"), "input[text][hello%sworld]\n");
        let nasty = r#"a'b"c`id`$(id)$HOME;&|<>*?!\#~{}[]()"#;
        assert_eq!(typed(nasty), format!("input[text][{nasty}]\n"));
        assert_eq!(typed("one\ntwo\t"), "input[text][one]\ninput[keyevent][KEYCODE_ENTER]\ninput[text][two]\ninput[keyevent][KEYCODE_TAB]\n");
        assert_eq!(typed("a\r\nb"), "input[text][a]\ninput[keyevent][KEYCODE_ENTER]\ninput[text][b]\n");
        // `%s` meant as itself is never read as a space.
        assert_eq!(typed("5%s"), "input[text][5%]\ninput[text][s]\n");
        let long = "x".repeat(TEXT_PIECE + 1);
        assert_eq!(typed(&long).lines().count(), 2);
        assert_eq!(line(&Act::Type("h\u{e9}".into())).unwrap(), Asked::Cannot("a phone is typed plain ASCII alone (`input text`): paste or enter other characters in the app itself"));
    }

    #[cfg(unix)]
    #[test]
    fn taps_swipes_and_scrolls_are_the_phone_s_own_pixels() {
        let size = "Physical size: 1080x1920\\nOverride size: 720x1280\\n";
        let run = |act: Act| phone(&act, size);
        assert_eq!(run(Act::Click { at: (3, 4), button: "left", twice: false }), "input[tap][3][4]\n");
        assert_eq!(run(Act::Click { at: (3, 4), button: "left", twice: true }), "input[tap][3][4]\ninput[tap][3][4]\n");
        assert_eq!(run(Act::Click { at: (3, 4), button: "right", twice: false }), "input[swipe][3][4][3][4][700]\n", "a long press");
        assert_eq!(run(Act::Drag { from: (1, 2), to: (3, 4), button: "left", ms: Some(900) }), "input[swipe][1][2][3][4][900]\n");
        // Down shows what is below: the finger goes up, a tenth of 1280 a notch.
        assert_eq!(run(Act::Scroll { at: None, way: Way::Down, amount: 3 }), "input[swipe][360][832][360][448][300]\n");
        assert_eq!(run(Act::Scroll { at: None, way: Way::Up, amount: 3 }), "input[swipe][360][448][360][832][300]\n");
        assert_eq!(run(Act::Scroll { at: Some((100, 200)), way: Way::Right, amount: 2 }), "input[swipe][172][200][28][200][300]\n");
        assert_eq!(run(Act::Scroll { at: Some((100, 1270)), way: Way::Down, amount: 100 }), "input[swipe][100][1278][100][758][300]\n", "never off its edge");
    }

    #[cfg(unix)]
    #[test]
    fn an_address_or_an_app_is_one_argument() {
        let url = "https://example.com/?a=1&b='x'$(id)";
        assert_eq!(phone(&Act::OpenUrl(url.into()), ""), format!("am[start][-a][android.intent.action.VIEW][-d][{url}]\n"));
        assert_eq!(phone(&Act::LaunchApp("com.android.settings".into()), ""), "monkey[-p][com.android.settings][-c][android.intent.category.LAUNCHER][1]\n");
        for bad in ["com.a; reboot", "-p", ".a", "a b", "a/b", "$(id)", "1a"] {
            assert_eq!(line(&Act::LaunchApp(bad.into())).unwrap_err().code, "invalid_input", "{bad}");
        }
    }

    #[test]
    fn a_key_is_androids() {
        for (key, code) in [("back", "KEYCODE_BACK"), ("home", "KEYCODE_HOME"), ("recents", "KEYCODE_APP_SWITCH"), ("enter", "KEYCODE_ENTER"), ("backspace", "KEYCODE_DEL"), ("tab", "KEYCODE_TAB"), ("escape", "KEYCODE_ESCAPE"), ("a", "KEYCODE_A"), ("5", "KEYCODE_5"), ("KEYCODE_CAMERA", "KEYCODE_CAMERA")] {
            assert_eq!(keycode(&chord(key)).as_deref(), Some(code), "{key}");
        }
        for none in ["KEYCODE_", "KEYCODE_x;id", "f5", "/", "super"] {
            assert_eq!(keycode(&chord(none)), None, "{none}");
        }
        assert_eq!(keycode(&Chord { held: vec!["ctrl"], key: "a".into() }), None);
    }

    #[test]
    fn a_failure_said_in_words_is_a_failure() {
        let ran = |stdout: &str, stderr: &str| Ran { stdout: stdout.into(), stderr: stderr.into(), exit: 0 };
        let url = Act::OpenUrl("https://a".into());
        assert!(answer(&url, &ran("Starting: Intent", "")).ok && !answer(&url, &ran("Starting: Intent", "Error: Activity not started")).ok);
        let app = Act::LaunchApp("com.a".into());
        assert!(!answer(&app, &ran("** No activities found to run, monkey aborted.", "")).ok);
        let tree = Act::Tree { app: None, window: Map::new() };
        let read = answer(&tree, &ran("<?xml version='1.0'?><hierarchy rotation=\"0\"><node/></hierarchy>UI hierchary dumped to: /dev/tty\n", ""));
        assert_eq!(read.text.as_deref(), Some("<?xml version='1.0'?><hierarchy rotation=\"0\"><node/></hierarchy>"));
        assert!(!answer(&tree, &ran("ERROR: could not get idle state.", "")).ok);
        assert!(!answer(&Act::Screenshot, &ran("", "error: no devices/emulators found")).ok);
    }
}
