//! What a computer-use call did, in a person's words, and the live frame
//! read out of a screenshot the driver gave.

use base64::Engine as _;
use pill_proto::cua::{CuaActionKind, PIP_MAX_BASE64, given_steps, isolated_browser, packed_tool};
use serde_json::Value;

/// The only kinds of live frame sent.
pub const PIP_MIME_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];

/// The longest text of the agent's quoted in a summary.
const QUOTED_MOST: usize = 40;

fn text(args: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn number(args: &Value, key: &str) -> Option<f32> {
    args.get(key).and_then(Value::as_f64).map(|n| n as f32)
}

fn quoted(said: &str) -> String {
    let one_line: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut: String = one_line.chars().take(QUOTED_MOST).collect();
    if one_line.chars().count() > QUOTED_MOST {
        cut.push('…');
    }
    format!("\"{cut}\"")
}

/// An app by the name people know it by: a bundle id (`com.apple.Safari`)
/// becomes its last part (`Safari`), a path its file's name without
/// `.app` or `.exe`. Never a bundle id, nor a path, in words a screen shows.
pub fn plain_app(said: &str) -> Option<String> {
    let said = said.trim().trim_end_matches(['/', '\\']);
    let file = said.rsplit(['/', '\\']).next().unwrap_or(said);
    let file = file
        .strip_suffix(".app")
        .or_else(|| file.strip_suffix(".exe"))
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file);
    let parts: Vec<&str> = file.split('.').collect();
    let dotted = parts.len() >= 2
        && !file.contains(char::is_whitespace)
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        });
    // A version (`1.2.3`) is no app's name; nor a vendor's prefix alone
    // (`com.apple`).
    if dotted
        && parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    const TOP: [&str; 16] = [
        "com", "org", "net", "io", "dev", "app", "co", "me", "edu", "gov", "de", "uk", "us", "fr",
        "jp", "ch",
    ];
    let vendor_first = dotted && TOP.contains(&parts[0].to_ascii_lowercase().as_str());
    if vendor_first && parts.len() == 2 {
        return None;
    }
    // `com.apple.Safari`: the app is its last part. `Node.js` stays.
    let reverse_dns = dotted && (parts.len() >= 3 || vendor_first);
    let name = if reverse_dns {
        parts[parts.len() - 1]
    } else {
        file
    };
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    // `finder` reads as `Finder`; `VSCode`, `iTerm2` stay as they are.
    let mut chars = name.chars();
    let first = chars.next()?;
    Some(if reverse_dns && first.is_ascii_lowercase() {
        first.to_ascii_uppercase().to_string() + chars.as_str()
    } else {
        name.to_owned()
    })
}

/// The app a call names, when it names one, by the name people know.
pub fn app_of(args: &Value) -> Option<String> {
    text(
        args,
        &["app_name", "app", "application", "bundle_id", "launch"],
    )
    .and_then(|said| plain_app(&said))
}

/// The site a web address is on (`github.com`), never the rest of it: a
/// path or a query may carry what is not for a screen.
fn site_of(url: &str) -> Option<String> {
    let url = url.trim().to_ascii_lowercase();
    let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    // A browser reads `\` as `/` in a web address: `evil.com\@github.com`
    // goes to evil.com, so it ends the host here too.
    let host = rest
        .split(['/', '\\', '?', '#'])
        .next()?
        .rsplit('@')
        .next()?;
    let host = host.split(':').next()?.trim();
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()
        && host.contains('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'))
    .then(|| host.to_owned())
}

/// A tool's name in plain words: the driver itself is never named by its
/// program (`cua-driver`), and the product is pill.dev.
fn plain_tool(tool: &str) -> String {
    let words = tool.trim().replace(['_', '-'], " ").to_ascii_lowercase();
    let words = words
        .trim_start_matches("cua driver ")
        .trim_start_matches("cua ")
        .replace("cua driver", "pill.dev");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        "a tool".to_owned()
    } else {
        words
    }
}

/// Where a call acts, as the agent gave it.
pub fn coords_of(args: &Value) -> Option<(f32, f32)> {
    match (number(args, "x"), number(args, "y")) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => match (number(args, "to_x"), number(args, "to_y")) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        },
    }
}

/// A plain summary of a call of the driver's `tool` with `args`, as
/// `pill/docs/computer-use-ux-spec.md` §8 says: an app by the name people
/// know, never a bundle id, a path, raw coordinates, what was typed, or the
/// driver's program.
pub fn summary(tool: &str, kind: CuaActionKind, args: &Value) -> String {
    if packed_tool(tool) {
        return packed_summary(tool, args);
    }
    let app = app_of(args);
    let in_app = app
        .as_deref()
        .map(|app| format!(" in {app}"))
        .unwrap_or_default();
    // What was pressed, by its label: a click with none says where it was
    // by nothing at all, never by its pixels.
    let place = text(args, &["label", "element_label", "title", "element"])
        .map(|label| format!(" {}", quoted(&label)))
        .unwrap_or_default();
    match kind {
        // A button pressed or let go alone is half a gesture, never a click.
        CuaActionKind::Click => match tool.trim().to_ascii_lowercase().as_str() {
            "mouse_button_down" => format!("Pressed the mouse button{in_app}"),
            "mouse_button_up" => format!("Released the mouse button{in_app}"),
            _ => format!("Clicked{place}{in_app}"),
        },
        CuaActionKind::DoubleClick => format!("Double-clicked{place}{in_app}"),
        CuaActionKind::RightClick => format!("Right-clicked{place}{in_app}"),
        CuaActionKind::Move => "Moved the cursor".to_owned(),
        CuaActionKind::Drag => format!("Dragged{in_app}"),
        // What was typed is never said: it may be a password or a key, and
        // the summary is kept in the thread and shown on screens.
        CuaActionKind::TypeText => {
            match text(args, &["text", "value"]).map(|said| said.chars().count()) {
                Some(1) => format!("Typed 1 character{in_app}"),
                Some(count) => format!("Typed {count} characters{in_app}"),
                None => format!("Typed text{in_app}"),
            }
        }
        CuaActionKind::Hotkey => match args.get("keys").and_then(Value::as_array) {
            Some(keys) => format!(
                "Pressed {}{in_app}",
                keys.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("+")
            ),
            None => match text(args, &["key", "keys", "combo"]) {
                Some(key) => format!("Pressed {key}{in_app}"),
                None => format!("Pressed a key{in_app}"),
            },
        },
        CuaActionKind::Scroll => match text(args, &["direction"]) {
            Some(direction) => format!("Scrolled {direction}{in_app}"),
            None => format!("Scrolled{in_app}"),
        },
        CuaActionKind::Screenshot => format!("Looked at the screen{in_app}"),
        CuaActionKind::Wait => format!("Checked the screen{in_app}"),
        CuaActionKind::FocusApp => match tool {
            "launch_app" => format!("Opened {}", app.as_deref().unwrap_or("an app")),
            "invoke_menu" => match args.get("path").and_then(Value::as_array) {
                Some(path) => format!(
                    "Chose {}{in_app}",
                    path.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" › ")
                ),
                None => format!("Chose a menu item{in_app}"),
            },
            "browser_navigate" | "navigate" => {
                match text(args, &["url"]).and_then(|url| site_of(&url)) {
                    Some(site) => format!("Opened {site}"),
                    None => "Opened a link".to_owned(),
                }
            }
            _ => format!("Brought {} forward", app.as_deref().unwrap_or("a window")),
        },
        CuaActionKind::Snapshot => format!("Read the window{in_app}"),
        // A batch says how much it ran, never what: its steps may type a
        // password, and a script's text is the agent's.
        CuaActionKind::Other => match tool.trim().to_ascii_lowercase().as_str() {
            "run_steps" => match args.get("steps").and_then(Value::as_array).map(Vec::len) {
                Some(1) => format!("Ran 1 step{in_app}"),
                Some(count) if count > 1 => format!("Ran {count} steps{in_app}"),
                _ => format!("Ran steps{in_app}"),
            },
            "run_script" => format!("Ran a script{in_app}"),
            _ => format!("Used {}", plain_tool(tool)),
        },
    }
}

/// [`summary`] of a packed tool's call. A step says what it did, never what
/// it was given: a typed value, a script and an address's path are the
/// agent's, and may be secret.
fn packed_summary(tool: &str, args: &Value) -> String {
    let steps = |key: &str| {
        args.get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    match tool.trim().to_ascii_lowercase().as_str() {
        "apps" if args.get("launch").is_some_and(|name| !name.is_null()) => {
            format!("Opened {}", app_of(args).as_deref().unwrap_or("an app"))
        }
        "apps" if args.get("select").is_some_and(|pid| !pid.is_null()) => {
            if args.get("focus") == Some(&Value::Bool(true)) {
                "Focused an app"
            } else {
                "Selected an app"
            }
            .to_owned()
        }
        "apps" => "Listed open apps".to_owned(),
        "computer" if stops(args) => "Stopped controlling the window".to_owned(),
        "computer" if !given_steps(args, "actions") => "Looked at the window".to_owned(),
        "computer" => match steps("actions") {
            [] => "Ran actions".to_owned(),
            [one] => match one
                .as_object()
                .and_then(|step| step.keys().next())
                .map(String::as_str)
            {
                Some("click") => "Clicked",
                Some("double_click") => "Double-clicked",
                Some("right_click") => "Right-clicked",
                Some("key") => "Pressed a key",
                Some("shortcut") => "Pressed a shortcut",
                Some("menu") => "Chose a menu item",
                Some("insert" | "set" | "type") => "Typed text",
                Some("scroll") => "Scrolled",
                Some("hover") => "Moved the cursor",
                Some("drag") => "Dragged",
                Some("expect") => "Checked the window",
                _ => "Ran 1 action",
            }
            .to_owned(),
            many => format!("Ran {} actions", many.len()),
        },
        _ if !given_steps(args, "steps") => if isolated_browser(args) {
            "Opened an isolated browser"
        } else {
            "Read the browser page"
        }
        .to_owned(),
        _ => match steps("steps") {
            [] => "Ran browser steps".to_owned(),
            [one] => match one.get("navigate").and_then(Value::as_str) {
                Some(url) => site_of(url).map_or_else(
                    || "Opened a page".to_owned(),
                    |site| format!("Opened {site}"),
                ),
                None => "Ran 1 browser step".to_owned(),
            },
            many => format!("Ran {} browser steps", many.len()),
        },
    }
}

/// Whether a `computer` call lets go of the app (`stop: true`).
pub fn stops(args: &Value) -> bool {
    args.get("stop") == Some(&Value::Bool(true))
}

/// The app a successful `apps` call left selected for `computer`: its
/// process, and its name as people know it. The driver says it in words
/// (`Selected Notes (pid 42). …`), for a launch the only place the process
/// is named; none when the call only listed apps, or launched one that has
/// no window yet.
pub fn selected_app(args: &Value, result: &Value) -> Option<(u32, Option<String>)> {
    let asked = |key: &str| args.get(key).is_some_and(|value| !value.is_null());
    if result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || !(asked("select") || asked("launch"))
    {
        return None;
    }
    let said = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|parts| {
            parts
                .iter()
                .find_map(|part| part.get("text").and_then(Value::as_str))
        });
    let named = said.and_then(|said| {
        // The app names itself, so its name may hold anything: the driver's
        // own `(pid …)` is the last one.
        let (name, rest) = said.strip_prefix("Selected ")?.rsplit_once(" (pid ")?;
        let pid = rest.split_once(')')?.0.parse::<u32>().ok()?;
        Some((pid, plain_app(name)))
    });
    named.or_else(|| Some((id_of(args, &["select"])?, None)))
}

/// Whether a call may leave another app selected for `computer`: `apps`, or
/// `browser` given which browser to use (its process, its app, or one of the
/// driver's own), which selects that one as `apps` does. So does one that
/// failed after it: what the driver has selected is then not known.
pub fn selects_app(tool: &str, args: &Value) -> bool {
    let asked = |keys: &[&str]| {
        keys.iter()
            .any(|key| args.get(*key).is_some_and(|value| !value.is_null()))
    };
    match tool.trim().to_ascii_lowercase().as_str() {
        "apps" => asked(&["select", "launch"]),
        "browser" => asked(&["pid", "app"]) || isolated_browser(args),
        _ => false,
    }
}

/// Whether a call takes the agent into an app or a browser, wherever it was:
/// one that selects an app, or any of `browser`'s.
pub fn enters_app(tool: &str, args: &Value) -> bool {
    tool.trim().eq_ignore_ascii_case("browser") || selects_app(tool, args)
}

/// Whether the browser a call named ([`browser_named`]) is one of the driver's
/// own, which it stays in by itself.
pub fn own_browser(named: &str) -> bool {
    named
        .strip_prefix("profile ")
        .is_some_and(|profile| isolated_browser(&serde_json::json!({ "profile": profile })))
}

/// The process a window is of, and its app as people know it, from the
/// driver's list of windows.
pub fn window_owner(listed: &Value, window_id: u32) -> Option<(u32, Option<String>)> {
    let windows = listed
        .get("structuredContent")?
        .get("windows")?
        .as_array()?;
    let window = windows
        .iter()
        .find(|window| id_of(window, &["window_id"]) == Some(window_id))?;
    Some((id_of(window, &["pid"])?, app_of(window)))
}

/// The window of the process `pid` its frames are of, and its app as people
/// know it, from the driver's list of windows: the one in front, of those on
/// screen where any is. None when which one is in front is not said, as the
/// driver itself then picks none.
pub fn front_window(listed: &Value, pid: u32) -> Option<(u32, Option<String>)> {
    // Never a popup, nor the mark macOS puts on a window being captured.
    let passing = |window: &Value| {
        matches!(
            window.get("kind").and_then(Value::as_str),
            Some("passive_popup" | "window_sharing_indicator")
        )
    };
    let on_screen = |window: &Value| window.get("is_on_screen") != Some(&Value::Bool(false));
    let of = |window: &&Value| {
        id_of(window, &["pid"]) == Some(pid)
            && id_of(window, &["window_id"]).is_some_and(|id| id != 0)
            && !passing(window)
    };
    let mut windows: Vec<&Value> = listed
        .get("structuredContent")?
        .get("windows")?
        .as_array()?
        .iter()
        .filter(of)
        .collect();
    if windows.iter().any(|window| on_screen(window)) {
        windows.retain(|window| on_screen(window));
    }
    let rank = |window: &Value| window.get("z_index").and_then(Value::as_i64);
    let front = match windows.as_slice() {
        [only] => only,
        many => {
            let ranks: Vec<i64> = many
                .iter()
                .map(|window| rank(window))
                .collect::<Option<_>>()?;
            let top = *ranks.iter().max()?;
            if ranks.iter().filter(|at| **at == top).count() > 1 {
                return None;
            }
            many.iter().find(|window| rank(window) == Some(top))?
        }
    };
    Some((id_of(front, &["window_id"])?, app_of(front)))
}

/// One app as `apps` lists it: its process, its window in front (none when
/// the driver does not say which is), and its name as people know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub pid: u32,
    pub window: Option<u32>,
    pub app: Option<String>,
}

/// Where the driver has the agent, as `apps({})` says on its connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Whereabouts {
    /// The app selected for `computer`.
    pub selected: Option<Listed>,
    /// The browser `browser` works in, when its window is its app's front one.
    pub browser: Option<Listed>,
}

/// Reads the answer of `apps({})`: `Apps with visible windows, frontmost
/// first: [rows]. Selected: PID. …`. The rows are read as the JSON they are,
/// so a page's title in them is never taken for the driver's own words. None
/// when it says it in another way.
pub fn whereabouts(result: &Value) -> Option<Whereabouts> {
    if result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let said = result
        .get("content")?
        .as_array()?
        .iter()
        .find_map(|part| part.get("text").and_then(Value::as_str))?;
    let said = said.strip_prefix("Apps with visible windows, frontmost first: ")?;
    let mut read = serde_json::Deserializer::from_str(said).into_iter::<Vec<Value>>();
    let rows = read.next()?.ok()?;
    let selected = said[read.byte_offset()..]
        .strip_prefix(". Selected: ")?
        .split('.')
        .next()?;
    let listed = |row: &Value| {
        Some(Listed {
            pid: id_of(row, &["pid"])?,
            window: id_of(row, &["window_id"]),
            app: app_of(row),
        })
    };
    let selected = selected.parse::<u32>().ok().map(|pid| {
        rows.iter()
            .filter_map(listed)
            .find(|row| row.pid == pid)
            .unwrap_or(Listed {
                pid,
                window: None,
                app: None,
            })
    });
    let attached = |row: &&Value| {
        row.get("browser")
            .and_then(|browser| browser.get("cdp"))
            .and_then(Value::as_str)
            == Some("attached")
    };
    Some(Whereabouts {
        selected,
        browser: rows.iter().find(attached).and_then(listed),
    })
}

/// The browser a `browser` call asks for, to tell one that stays in the
/// browser of the call before: by its process, its app, or its profile. None
/// when it leaves that to the driver.
pub fn browser_named(args: &Value) -> Option<String> {
    let pid = id_of(args, &["pid"]).map(|pid| format!("pid {pid}"));
    pid.or_else(|| text(args, &["app"]).map(|app| format!("app {}", app.to_ascii_lowercase())))
        .or_else(|| text(args, &["profile"]).map(|profile| format!("profile {profile}")))
}

/// Why a packed tool's call failed, from its result, for the thread's list
/// and for telling a permission missing. The driver puts how many steps ran
/// first, then a block for each thing it says: steps that went well, with
/// what a script gave, the window's or the page's text, and somewhere among
/// them the failure. Only a block the driver words as a failure is taken,
/// never one that holds what is on the screen or a script's result; none
/// told apart, how many steps ran.
pub fn packed_failure(tool: &str, result: &Value) -> Option<String> {
    let parts = result.get("content")?.as_array()?;
    let texts: Vec<&str> = parts
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    let first = *texts.first()?;
    let counts = first.starts_with("No actions sent.")
        || first.split_once(" OK, ").is_some_and(|(ran, _)| {
            ran.split_once('/')
                .is_some_and(|(done, of)| digits(done) && digits(of))
        });
    let said = if counts { &texts[1..] } else { &texts[..] };
    let failure = match tool.trim().to_ascii_lowercase().as_str() {
        "browser" => said.iter().find_map(|text| browser_failure(text, result)),
        "computer" => said
            .iter()
            .find(|text| failed_step(text))
            .or_else(|| said.iter().find(|text| !shows(text)))
            .map(|text| (*text).to_owned()),
        _ => return Some(first.to_owned()),
    };
    failure
        .or_else(|| counts.then(|| first.to_owned()))
        .or_else(|| Some("The call failed.".to_owned()))
}

fn digits(said: &str) -> bool {
    !said.is_empty() && said.bytes().all(|c| c.is_ascii_digit())
}

/// `computer`'s `2. click error: …`, `refused` and `partial`.
fn failed_step(text: &str) -> bool {
    text.split_once(". ")
        .filter(|(step, _)| digits(step))
        .and_then(|(_, rest)| rest.split_once(": "))
        .and_then(|(head, _)| head.split_once(' '))
        .is_some_and(|(_, how)| matches!(how, "error" | "refused" | "partial"))
}

/// Whether a block of `computer`'s is no failure: a step that went well,
/// advice, or what the window shows (which alone takes several lines).
fn shows(text: &str) -> bool {
    const SHOWN: [&str; 12] = [
        "Windows: ",
        "Current view ",
        "Window ",
        "Showing the ",
        "Choose ",
        "Native tooltip",
        "Accessibility timed out",
        "Partial accessibility",
        "Image for observation",
        "Preview unavailable",
        "Sent = ",
        "Outcome unconfirmed",
    ];
    text.contains('\n')
        || SHOWN.iter().any(|shown| text.starts_with(shown))
        || text.split_once(". ").is_some_and(|(step, _)| digits(step))
}

/// `browser`'s `Step 2 (click): …`, `attach: …`, `tab: …` or `observe: …`.
/// A script's or a raw command's own error may hold what the page does, and
/// `observe`'s starts with the page's address and title: of those only which
/// failed, and the driver's code for it, is said.
fn browser_failure(text: &str, result: &Value) -> Option<String> {
    let (label, _) = text.split_once(": ")?;
    let step = label
        .strip_prefix("Step ")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|rest| rest.split_once(" ("))
        .filter(|(step, _)| digits(step));
    let phase = match (step, label) {
        (Some((_, name)), _) => name,
        (None, "attach" | "tab" | "observe") => label,
        _ => return None,
    };
    if !matches!(phase, "eval" | "cdp" | "observe") {
        return Some(text.to_owned());
    }
    // The code is the first failure's, which this is.
    let code = result
        .pointer("/_meta/ai.cua~1live/error/code")
        .and_then(Value::as_str);
    let code = code.filter(|code| {
        *code != phase
            && code.len() <= QUOTED_MOST
            && code.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    });
    Some(code.map_or_else(
        || format!("{label} failed"),
        |code| format!("{label} failed: {code}"),
    ))
}

/// What is kept of the driver's refusal of a packed call it could not read:
/// that nothing was sent, never the words after it, which quote what the
/// agent gave (`invalid type: string "…"`), as it may be what was to be typed.
pub fn kept_refusal(tool: &str, why: &str) -> String {
    const UNREAD: &str = "nothing sent";
    match why.find(UNREAD).filter(|_| packed_tool(tool)) {
        Some(at) => why[..at + UNREAD.len()].to_owned(),
        None => why.to_owned(),
    }
}

/// The window of the selected app a `computer` call left the agent at, by
/// its id: what the driver says of its view (`_meta["ai.cua/live"].window`),
/// else, when the call did not fail, the window the call asked for.
pub fn live_window(args: &Value, result: &Value) -> Option<u32> {
    let failed = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let said = result
        .get("_meta")
        .and_then(|meta| meta.get("ai.cua/live"))
        .and_then(|live| id_of(live, &["window"]));
    said.or_else(|| id_of(args, &["window"]).filter(|_| !failed))
}

/// Where a call says the agent works: one window (`pid`, `window_id`), or
/// the whole desktop. The live frames follow it (`CuaRuntime::take_frame`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Window { pid: u32, window_id: u32 },
    Desktop,
}

pub fn id_of(value: &Value, keys: &[&str]) -> Option<u32> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_u64))
        .and_then(|n| u32::try_from(n).ok())
}

/// The window or desktop one set of arguments (or one result's metadata)
/// names: `target: { kind }`, `scope: "desktop"`, or `pid` (`owner_pid`)
/// with `window_id`.
fn named(fields: &Value) -> Option<Target> {
    if !fields.is_object() {
        return None;
    }
    if let Some(target) = fields.get("target").filter(|target| target.is_object()) {
        match target.get("kind").and_then(Value::as_str) {
            Some("desktop") => return Some(Target::Desktop),
            Some("window") => {
                if let (Some(pid), Some(window_id)) = (
                    id_of(target, &["pid", "owner_pid"]),
                    id_of(target, &["window_id"]),
                ) {
                    return Some(Target::Window { pid, window_id });
                }
            }
            _ => {}
        }
    }
    if fields.get("scope").and_then(Value::as_str) == Some("desktop") {
        return Some(Target::Desktop);
    }
    match (
        id_of(fields, &["pid", "owner_pid"]),
        id_of(fields, &["window_id"]),
    ) {
        (Some(pid), Some(window_id)) => Some(Target::Window { pid, window_id }),
        _ => None,
    }
}

/// One step of `run_steps`, as its arguments: `{tool, args}`, `{tool,
/// ...fields}` or `{<tool>: args}`.
fn step_args(step: &Value) -> Option<&Value> {
    if let Some(args) = step.get("args").filter(|args| args.is_object()) {
        return Some(args);
    }
    if step.get("tool").is_some() {
        return Some(step);
    }
    step.as_object()?
        .iter()
        .find(|(key, value)| {
            !matches!(key.as_str(), "wait_for" | "expect" | "timeout_ms") && value.is_object()
        })
        .map(|(_, args)| args)
}

/// Where a call of `tool` with `args` points the agent, read from its
/// arguments: none when it says nothing of a window or the desktop.
pub fn target_of_args(tool: &str, args: &Value) -> Option<Target> {
    if tool == "get_desktop_state" {
        return Some(Target::Desktop);
    }
    if tool == "run_steps" {
        // The last step that names a window or the desktop; else the
        // batch's own default window.
        let steps = args.get("steps").and_then(Value::as_array);
        if let Some(found) = steps
            .into_iter()
            .flatten()
            .rev()
            .find_map(|step| step_args(step).and_then(named))
        {
            return Some(found);
        }
    }
    named(args)
}

/// Where a successful result says the call worked: its top-level `pid`
/// (`owner_pid`) and `window_id`, or those of its `window` or `observe`.
pub fn target_of_result(result: &Value) -> Option<Target> {
    let structured = result
        .get("structuredContent")
        .filter(|structured| structured.is_object())?;
    named(structured).or_else(|| {
        ["window", "observe"]
            .iter()
            .find_map(|key| structured.get(*key).and_then(named))
    })
}

/// Where a call left the agent: what its result says, else what its
/// arguments say. A failed call says nothing.
pub fn target_of(tool: &str, args: &Value, result: &Value) -> Option<Target> {
    if result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    match target_of_args(tool, args) {
        Some(Target::Desktop) => Some(Target::Desktop),
        from_args => target_of_result(result).or(from_args),
    }
}

/// The app a successful result names (itself, its `window` or its
/// `observe`), by the name people know.
pub fn app_of_result(result: &Value) -> Option<String> {
    let structured = result.get("structuredContent")?;
    app_of(structured).or_else(|| {
        ["window", "observe"]
            .iter()
            .find_map(|key| structured.get(*key).and_then(app_of))
    })
}

/// One live frame read out of a screenshot result.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub data_base64: String,
}

/// The size a PNG says it is, from its header.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// The size a JPEG says it is, from its first start-of-frame marker.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut at = 2;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        // Fill bytes, and markers that stand alone.
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        let start_of_frame = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if start_of_frame {
            if at + 9 > bytes.len() {
                return None;
            }
            let height = u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]) as u32;
            let width = u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]) as u32;
            return (width > 0 && height > 0).then_some((width, height));
        }
        if marker == 0xDA || length < 2 {
            return None;
        }
        at += 2 + length;
    }
    None
}

/// The most of a JPEG decoded to find its size: its header segments (EXIF
/// and tables) come before the frame's.
const JPEG_HEAD_BASE64: usize = 96 * 1024;

/// The first picture in a tool's result, as a live frame: none when it is
/// missing, or bigger than [`PIP_MAX_BASE64`].
pub fn frame_of(result: &Value) -> Option<Frame> {
    let image = result
        .get("content")?
        .as_array()?
        .iter()
        .find(|part| part.get("type").and_then(Value::as_str) == Some("image"))?;
    let data = image.get("data")?.as_str()?;
    if data.is_empty() || data.len() > PIP_MAX_BASE64 {
        return None;
    }
    let mime_type = image
        .get("mimeType")
        .or_else(|| image.get("mime_type"))
        .and_then(Value::as_str)
        .unwrap_or("image/png")
        .trim()
        .to_ascii_lowercase();
    // A picture, never anything a screen would run or show as a page.
    if !PIP_MIME_TYPES.contains(&mime_type.as_str()) {
        return None;
    }
    // Only the header is decoded.
    let head = &data[..data.len().min(64)];
    let head = &head[..head.len() / 4 * 4];
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(head)
        .unwrap_or_default();
    let structured = result
        .get("structuredContent")
        .cloned()
        .unwrap_or(Value::Null);
    let said = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| structured.get(*key).and_then(Value::as_u64))
            .map(|n| n as u32)
    };
    // A JPEG's own header before what the result says: a window's result
    // may give the window's size in points, not the picture's.
    let jpeg = || {
        if mime_type != "image/jpeg" {
            return None;
        }
        let head = &data.as_bytes()[..data.len().min(JPEG_HEAD_BASE64)];
        let head = &head[..head.len() / 4 * 4];
        jpeg_size(
            &base64::engine::general_purpose::STANDARD
                .decode(head)
                .ok()?,
        )
    };
    let (width, height) = png_size(&bytes)
        .or_else(jpeg)
        .or_else(|| {
            Some((
                said(&["screenshot_width", "width"])?,
                said(&["screenshot_height", "height"])?,
            ))
        })
        .unwrap_or((0, 0));
    Some(Frame {
        mime_type,
        width,
        height,
        data_base64: data.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn calls_read_as_plain_words() {
        let click = json!({ "pid": 4, "x": 120.4, "y": 33, "app_name": "Safari" });
        assert_eq!(
            summary("click", CuaActionKind::Click, &click),
            "Clicked in Safari",
            "never its pixels"
        );
        assert_eq!(
            summary(
                "click",
                CuaActionKind::Click,
                &json!({ "label": "Save", "app": "Safari" })
            ),
            "Clicked \"Save\" in Safari"
        );
        let typed = summary(
            "type_text",
            CuaActionKind::TypeText,
            &json!({ "text": "hunter2-secret", "app_name": "Safari" }),
        );
        assert_eq!(typed, "Typed 14 characters in Safari");
        assert!(!typed.contains("hunter2"), "what was typed is never said");
        assert_eq!(
            summary(
                "set_value",
                CuaActionKind::TypeText,
                &json!({ "value": "x" })
            ),
            "Typed 1 character"
        );
        assert_eq!(
            summary("type_text", CuaActionKind::TypeText, &json!({})),
            "Typed text"
        );
        assert_eq!(
            summary(
                "hotkey",
                CuaActionKind::Hotkey,
                &json!({ "keys": ["cmd", "s"] })
            ),
            "Pressed cmd+s"
        );
        assert_eq!(
            summary(
                "launch_app",
                CuaActionKind::FocusApp,
                &json!({ "bundle_id": "com.apple.finder" })
            ),
            "Opened Finder",
            "never a bundle id"
        );
        assert_eq!(
            summary(
                "invoke_menu",
                CuaActionKind::FocusApp,
                &json!({ "path": ["File", "Save"] })
            ),
            "Chose File › Save"
        );
        assert_eq!(
            summary("health_report", CuaActionKind::Other, &json!({})),
            "Used health report"
        );
        assert_eq!(
            summary("cua_driver_status", CuaActionKind::Other, &json!({})),
            "Used status",
            "the driver is never named by its program"
        );
        assert_eq!(
            summary(
                "move_cursor",
                CuaActionKind::Move,
                &json!({ "x": 420, "y": 180 })
            ),
            "Moved the cursor"
        );
        assert_eq!(
            summary(
                "drag",
                CuaActionKind::Drag,
                &json!({ "from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4, "app": "/Applications/Photos.app" })
            ),
            "Dragged in Photos"
        );
        let down = json!({ "x": 5, "y": 6, "app_name": "Preview", "label": "Canvas" });
        assert_eq!(
            summary(
                "mouse_button_down",
                CuaActionKind::of_tool("mouse_button_down"),
                &down
            ),
            "Pressed the mouse button in Preview"
        );
        assert_eq!(
            summary(
                " Mouse_Button_Up ",
                CuaActionKind::of_tool(" Mouse_Button_Up "),
                &json!({ "x": 7, "y": 8 })
            ),
            "Released the mouse button"
        );
        assert_eq!(
            summary(
                "mouse_drag",
                CuaActionKind::of_tool("mouse_drag"),
                &json!({ "app_name": "Preview" })
            ),
            "Dragged in Preview"
        );
        assert_eq!(
            summary(
                "parallel_mouse_drag",
                CuaActionKind::of_tool("parallel_mouse_drag"),
                &json!({ "drags": [] })
            ),
            "Dragged"
        );
        assert_eq!(
            summary(
                "browser_navigate",
                CuaActionKind::FocusApp,
                &json!({ "url": "https://user:pw@www.GitHub.com/org/repo?token=s3cret" })
            ),
            "Opened github.com"
        );
        assert_eq!(
            summary(
                "browser_navigate",
                CuaActionKind::FocusApp,
                &json!({ "url": "file:///etc/passwd" })
            ),
            "Opened a link"
        );
        assert_eq!(
            summary(
                "click",
                CuaActionKind::Click,
                &json!({ "bundle_id": "com.microsoft.VSCode", "label": "Run" })
            ),
            "Clicked \"Run\" in VSCode"
        );
        assert_eq!(
            summary(
                "type_text",
                CuaActionKind::TypeText,
                &json!({ "text": "ab", "app": "C:\\Windows\\notepad.exe" })
            ),
            "Typed 2 characters in notepad"
        );
        // No summary of any kind carries pixels, a bundle id or the driver.
        for (tool, args) in [
            (
                "click",
                json!({ "x": 420, "y": 180, "bundle_id": "com.apple.Safari" }),
            ),
            ("scroll", json!({ "x": 1, "y": 2, "direction": "down" })),
            ("right_click", json!({ "x": 9, "y": 9 })),
        ] {
            let said = summary(tool, CuaActionKind::of_tool(tool), &args);
            assert!(
                !said.contains('(')
                    && !said.contains("com.")
                    && !said.contains("cua-driver")
                    && !said.contains("420"),
                "{said}"
            );
        }
        assert_eq!(plain_app("com.apple.Safari").as_deref(), Some("Safari"));
        assert_eq!(plain_app("com.apple"), None, "a vendor's prefix is no app");
        assert_eq!(plain_app("1.2.3"), None, "a version is no app");
        assert_eq!(plain_app("Node.js").as_deref(), Some("Node.js"));
        assert_eq!(plain_app("com.figma").as_deref(), None);
        assert_eq!(
            summary(
                "browser_navigate",
                CuaActionKind::FocusApp,
                &json!({ "url": "https://evil.com\\@github.com/x" })
            ),
            "Opened evil.com",
            "where a browser really goes"
        );
        assert_eq!(
            summary(
                "browser_navigate",
                CuaActionKind::FocusApp,
                &json!({ "url": "HTTPS://WWW.Example.COM/a" })
            ),
            "Opened example.com"
        );
        assert_eq!(
            plain_app("Visual Studio Code").as_deref(),
            Some("Visual Studio Code")
        );
        assert_eq!(plain_app(" ").as_deref(), None);
        assert_eq!(
            coords_of(&json!({ "from_x": 1, "from_y": 2, "to_x": 3, "to_y": 4 })),
            Some((3.0, 4.0))
        );
    }

    #[test]
    fn batches_say_how_much_they_ran_never_what() {
        let kind = |tool: &str| CuaActionKind::of_tool(tool);
        let steps = json!({ "app_name": "Safari", "steps": [{ "tool": "click", "args": { "x": 1, "y": 2 } }, { "type_text": { "text": "hunter2-secret" } }, { "tool": "press_key", "key": "return" }] });
        let said = summary("run_steps", kind("run_steps"), &steps);
        assert_eq!(said, "Ran 3 steps in Safari");
        assert!(!said.contains("hunter2"), "what a step typed is never said");
        assert_eq!(
            summary(
                "run_steps",
                kind("run_steps"),
                &json!({ "steps": [{ "tool": "click" }] })
            ),
            "Ran 1 step"
        );
        assert_eq!(
            summary("run_steps", kind("run_steps"), &json!({ "steps": [] })),
            "Ran steps"
        );
        assert_eq!(
            summary(" Run_Steps ", kind(" Run_Steps "), &json!({})),
            "Ran steps"
        );
        let script = summary(
            "run_script",
            kind("run_script"),
            &json!({ "script": "type('s3cret'); click(420, 180)", "bundle_id": "com.apple.Notes" }),
        );
        assert_eq!(script, "Ran a script in Notes");
        assert!(
            !script.contains("s3cret") && !script.contains("420"),
            "a script's text is never said"
        );
        assert_eq!(
            summary("health_report", kind("health_report"), &json!({})),
            "Used health report",
            "other tools read as before"
        );
    }

    #[test]
    fn a_packed_call_says_what_it_did_never_what_it_was_given() {
        let said =
            |tool: &str, args: Value| summary(tool, CuaActionKind::of_call(tool, &args), &args);
        for (tool, args, words) in [
            ("apps", json!({}), "Listed open apps"),
            (
                "apps",
                json!({ "launch": "com.apple.Notes" }),
                "Opened Notes",
            ),
            ("apps", json!({ "launch": "" }), "Opened an app"),
            ("apps", json!({ "select": 42 }), "Selected an app"),
            (
                "apps",
                json!({ "select": 42, "focus": true }),
                "Focused an app",
            ),
            ("computer", json!({}), "Looked at the window"),
            (
                "computer",
                json!({ "stop": true }),
                "Stopped controlling the window",
            ),
            (
                "computer",
                json!({ "actions": [{ "click": { "name": "s3cret" } }] }),
                "Clicked",
            ),
            (
                "computer",
                json!({ "actions": [{ "type": { "row": 3, "value": "s3cret" } }] }),
                "Typed text",
            ),
            (
                "computer",
                json!({ "actions": [{ "key": "s3cret" }] }),
                "Pressed a key",
            ),
            (
                "computer",
                json!({ "actions": [{ "s3cret": 1 }] }),
                "Ran 1 action",
            ),
            (
                " Computer ",
                json!({ "actions": [{ "insert": "s3cret" }, { "key": "enter" }] }),
                "Ran 2 actions",
            ),
            ("computer", json!({ "actions": "s3cret" }), "Ran actions"),
            ("browser", json!({}), "Read the browser page"),
            (
                "browser",
                json!({ "query": "s3cret" }),
                "Read the browser page",
            ),
            (
                "browser",
                json!({ "profile": "isolated:s3cret" }),
                "Opened an isolated browser",
            ),
            (
                "browser",
                json!({ "steps": [{ "navigate": "https://me:s3cret@www.GitHub.com/s3cret?token=s3cret#s3cret" }] }),
                "Opened github.com",
            ),
            (
                "browser",
                json!({ "steps": [{ "navigate": "about:blank" }] }),
                "Opened a page",
            ),
            (
                "browser",
                json!({ "steps": [{ "eval": "login('s3cret')" }] }),
                "Ran 1 browser step",
            ),
            (
                "browser",
                json!({ "steps": [{ "navigate": "https://x.example/s3cret" }, { "type": { "text": "s3cret" } }] }),
                "Ran 2 browser steps",
            ),
        ] {
            assert_eq!(said(tool, args.clone()), words, "{tool} {args}");
            // The transcript's own label reads a tool's name alone.
            assert_eq!(
                summary(tool, CuaActionKind::of_tool(tool), &args),
                words,
                "{tool} {args}"
            );
        }
        assert_eq!(
            app_of(&json!({ "launch": "/Applications/Notes.app" })).as_deref(),
            Some("Notes")
        );
        assert_eq!(
            app_of(&json!({ "app": "Google Chrome", "steps": [] })).as_deref(),
            Some("Google Chrome")
        );
    }

    #[test]
    fn the_app_and_window_a_packed_call_leaves_are_read() {
        let said =
            |text: &str| json!({ "content": [{ "type": "text", "text": text }], "isError": false });
        let select = json!({ "select": 42 });
        let launch = json!({ "launch": "Notes" });
        let app = |name: &str| Some(name.to_owned());
        assert_eq!(
            selected_app(
                &launch,
                &said("Selected Notes (pid 77). Observe it with computer({}).")
            ),
            Some((77, app("Notes")))
        );
        assert_eq!(
            selected_app(
                &select,
                &said("Selected Odd (pid 9). App (pid 42). Observe it with computer({}).")
            ),
            Some((42, app("Odd (pid 9). App"))),
            "the driver's pid, never one in the app's name"
        );
        assert_eq!(
            selected_app(&select, &said("words of a newer driver")),
            Some((42, None))
        );
        assert_eq!(
            selected_app(
                &launch,
                &said("Launched. No process to select yet. Call apps to list apps.")
            ),
            None
        );
        assert_eq!(
            selected_app(&json!({}), &said("Selected Notes (pid 77).")),
            None,
            "a list selects nothing"
        );
        let failed = json!({ "content": [{ "type": "text", "text": "Selected Notes (pid 77)." }], "isError": true });
        assert_eq!(selected_app(&select, &failed), None);

        let live = |window: Value, failed: bool| json!({ "content": [], "isError": failed, "_meta": { "ai.cua/live": { "view": 1, "window": window } } });
        assert_eq!(live_window(&json!({}), &live(json!(9), false)), Some(9));
        assert_eq!(
            live_window(&json!({ "window": 5 }), &live(json!(9), false)),
            Some(9),
            "where it is, not where it was asked to be"
        );
        assert_eq!(
            live_window(&json!({ "window": 5 }), &live(Value::Null, false)),
            Some(5)
        );
        assert_eq!(
            live_window(&json!({ "window": 5 }), &live(Value::Null, true)),
            None,
            "a refused window is nowhere"
        );
        assert_eq!(
            live_window(&json!({}), &live(json!(9), true)),
            Some(9),
            "a step failed; the view stands"
        );
        assert_eq!(live_window(&json!({}), &live(json!(u64::MAX), false)), None);
        assert!(
            stops(&json!({ "stop": true }))
                && !stops(&json!({ "stop": false }))
                && !stops(&json!({}))
        );
    }

    #[test]
    fn a_browser_call_selects_the_browser_it_names() {
        for (tool, args, selects) in [
            ("apps", json!({}), false),
            ("apps", json!({ "select": 42 }), true),
            ("apps", json!({ "launch": "Notes" }), true),
            ("browser", json!({}), false),
            (
                "browser",
                json!({ "steps": [{ "eval": "1" }], "pid": null }),
                false,
            ),
            ("browser", json!({ "profile": "existing" }), false),
            (" Browser ", json!({ "profile": "isolated" }), true),
            ("browser", json!({ "profile": "isolated:work" }), true),
            ("browser", json!({ "pid": 42 }), true),
            ("browser", json!({ "app": "Google Chrome" }), true),
            ("computer", json!({ "window": 7 }), false),
            ("click", json!({ "pid": 42 }), false),
        ] {
            assert_eq!(selects_app(tool, &args), selects, "{tool} {args}");
        }
        let listed = json!({ "structuredContent": { "windows": [{ "pid": 7, "window_id": 88, "app_name": "Notes" }, { "pid": 9, "window_id": 91, "app_name": "" }] } });
        assert_eq!(
            window_owner(&listed, 88),
            Some((7, Some("Notes".to_owned())))
        );
        assert_eq!(window_owner(&listed, 91), Some((9, None)));
        assert_eq!(window_owner(&listed, 90), None);
        assert_eq!(window_owner(&json!({}), 88), None);
    }

    /// Blocks in the order and the words cua-driver 0.87.0 gives them.
    #[test]
    fn a_failed_batch_says_what_failed_never_what_was_read() {
        let result = |texts: &[&str], error: Value| json!({ "content": texts.iter().map(|text| json!({ "type": "text", "text": text })).collect::<Vec<_>>(), "isError": true, "_meta": { "ai.cua/live": { "window": null, "error": error } } });
        let view = "Current view 4 \u{b7} window 88\n[0] button \"s3cret\"";
        let page = "Tabs: *t1\nURL: https://x.example/?t=s3cret\nTitle: s3cret";
        const NONE: &str = "No actions sent.";
        const SOME: &str = "1/2 OK, 0 unattempted. Check effects before retrying.";
        for (tool, texts, error, said) in [
            (
                "computer",
                vec![
                    "0/1 OK, 0 unattempted. Check effects before retrying.",
                    "1. click error: no element named \"Go\"",
                    view,
                ],
                Value::Null,
                "1. click error: no element named \"Go\"",
            ),
            (
                "computer",
                vec![
                    SOME,
                    "Sent = outcome unconfirmed. Check the attached view.",
                    "1. set [3] sent",
                    "2. click refused: target_occluded",
                    view,
                ],
                Value::Null,
                "2. click refused: target_occluded",
            ),
            (
                "computer",
                vec![
                    NONE,
                    "stale or missing view",
                    "Windows: {\"88\":{\"title\":\"s3cret\"}}",
                ],
                Value::Null,
                "stale or missing view",
            ),
            (
                "computer",
                vec![
                    SOME,
                    "1. type sent",
                    "Stopped before action 2: window changed.",
                ],
                Value::Null,
                "Stopped before action 2: window changed.",
            ),
            (
                "computer",
                vec![
                    "Windows: {\"88\":{\"title\":\"s3cret\"}}",
                    "Windows are still changing. Observe again before continuing.",
                ],
                Value::Null,
                "Windows are still changing. Observe again before continuing.",
            ),
            (
                " Computer ",
                vec!["No app selected. Use apps to select an app."],
                Value::Null,
                "No app selected. Use apps to select an app.",
            ),
            (
                "computer",
                vec![SOME, "1. click ok", view],
                Value::Null,
                SOME,
            ),
            ("computer", vec![view], Value::Null, "The call failed."),
            (
                "browser",
                vec![
                    SOME,
                    "1. eval: s3cret",
                    "Step 2 (click): No element matches selector \"#go\"",
                    page,
                ],
                json!({ "code": "click", "step": 2 }),
                "Step 2 (click): No element matches selector \"#go\"",
            ),
            (
                "browser",
                vec![
                    SOME,
                    "1. eval: Step 9 (click): s3cret",
                    "Step 2 (eval): Uncaught Error: s3cret",
                    page,
                ],
                json!({ "code": "command_failed", "step": 2 }),
                "Step 2 (eval) failed: command_failed",
            ),
            (
                "browser",
                vec![SOME, "1. eval: s3cret", "Step 2 (cdp): s3cret"],
                json!({ "code": "cdp", "step": 2 }),
                "Step 2 (cdp) failed",
            ),
            (
                "browser",
                vec![SOME, "Step 1 (eval): s3cret"],
                json!({ "code": "s3cret here", "step": 1 }),
                "Step 1 (eval) failed",
            ),
            (
                "browser",
                vec![
                    "1/1 OK, 0 unattempted. Check effects before retrying.",
                    "1. eval: s3cret",
                    "observe: Tabs: *t1 URL: https://x.example/?t=s3cret denied",
                ],
                json!({ "code": "permission_denied", "step": null }),
                "observe failed: permission_denied",
            ),
            (
                "browser",
                vec![
                    "Selected tab closed. Switched to t2.",
                    "attach: No visible supported browser window matches that pid or app. Check apps.",
                ],
                json!({ "code": "attach", "step": null }),
                "attach: No visible supported browser window matches that pid or app. Check apps.",
            ),
            (
                "browser",
                vec![SOME, "1. eval: s3cret", "words of a newer driver s3cret"],
                Value::Null,
                SOME,
            ),
            (
                "browser",
                vec!["1. eval: s3cret"],
                Value::Null,
                "The call failed.",
            ),
            (
                "apps",
                vec!["use either select or launch"],
                Value::Null,
                "use either select or launch",
            ),
        ] {
            assert_eq!(
                packed_failure(tool, &result(&texts, error)).as_deref(),
                Some(said),
                "{tool} {texts:?}"
            );
        }
        assert_eq!(
            packed_failure("computer", &json!({ "content": [], "isError": true })),
            None
        );
        // A call the driver could not read: its words quote what was given.
        assert_eq!(
            kept_refusal(
                "computer",
                "Invalid program, nothing sent: invalid type: string \"s3cret\", expected a sequence"
            ),
            "Invalid program, nothing sent"
        );
        assert_eq!(kept_refusal("computer", "unknown tool"), "unknown tool");
        assert_eq!(
            kept_refusal("click", "nothing sent: bad x"),
            "nothing sent: bad x",
            "another tool's as before"
        );
    }

    #[test]
    fn a_frame_is_read_from_a_png_result() {
        // An 800×450 PNG's signature and header.
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend(800u32.to_be_bytes());
        png.extend(450u32.to_be_bytes());
        png.extend([8, 6, 0, 0, 0]);
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        let result = json!({ "content": [{ "type": "text", "text": "ok" }, { "type": "image", "data": data, "mimeType": "image/png" }] });
        let frame = frame_of(&result).unwrap();
        assert_eq!(
            (frame.width, frame.height, frame.mime_type.as_str()),
            (800, 450, "image/png")
        );
        assert!(
            frame_of(&json!({ "content": [{ "type": "text", "text": "no picture" }] })).is_none()
        );
        let huge = "A".repeat(PIP_MAX_BASE64 + 4);
        assert!(
            frame_of(&json!({ "content": [{ "type": "image", "data": huge }] })).is_none(),
            "a frame too big is never sent"
        );
        for bad in ["text/html", "image/svg+xml", "application/octet-stream"] {
            assert!(frame_of(&json!({ "content": [{ "type": "image", "data": "iVBORw0KGgo=", "mimeType": bad }] })).is_none(), "{bad} is no live frame");
        }
        assert_eq!(frame_of(&json!({ "content": [{ "type": "image", "data": "/9j/4AAQ", "mimeType": "image/JPEG" }] })).unwrap().mime_type, "image/jpeg");
    }
    #[test]
    fn a_jpeg_frame_says_its_own_size() {
        // An 800×480 JPEG: SOI, a JFIF segment, an EXIF-sized segment, then
        // the frame's (SOF0), far past the PNG header's 48 bytes.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpeg.extend(b"JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00");
        jpeg.extend([0xFF, 0xE1, 0x04, 0x02]);
        jpeg.extend(vec![0u8; 0x0400]);
        jpeg.extend([
            0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0xE0, 0x03, 0x20, 0x03, 0x01, 0x22, 0x00, 0x02,
            0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ]);
        let data = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        // The window's points in the result are not the picture's size.
        let result = json!({ "content": [{ "type": "image", "data": data, "mimeType": "image/jpeg" }], "structuredContent": { "width": 1600, "height": 960 } });
        let frame = frame_of(&result).unwrap();
        assert_eq!(
            (frame.width, frame.height, frame.mime_type.as_str()),
            (800, 480, "image/jpeg")
        );
        // No frame header to read: what the result says.
        let result = json!({ "content": [{ "type": "image", "data": "/9j/4AAQ", "mimeType": "image/jpeg" }], "structuredContent": { "screenshot_width": 960, "screenshot_height": 600 } });
        assert_eq!(
            frame_of(&result).map(|frame| (frame.width, frame.height)),
            Some((960, 600))
        );
        assert_eq!(
            jpeg_size(&[0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02]),
            None,
            "the scan before any frame says no size"
        );
        assert_eq!(jpeg_size(b"not a jpeg"), None);
    }

    #[test]
    fn a_call_says_which_window_the_agent_works_in() {
        let ok = json!({ "content": [{ "type": "text", "text": "done" }] });
        let window = |pid, window_id| Some(Target::Window { pid, window_id });
        assert_eq!(
            target_of(
                "click",
                &json!({ "pid": 42, "window_id": 7, "x": 1, "y": 2 }),
                &ok
            ),
            window(42, 7)
        );
        assert_eq!(
            target_of(
                "click",
                &json!({ "target": { "kind": "window", "pid": 42, "window_id": 8 } }),
                &ok
            ),
            window(42, 8)
        );
        assert_eq!(
            target_of(
                "get_browser_state",
                &json!({ "pid": 9, "window_id": 3 }),
                &ok
            ),
            window(9, 3),
            "a browser bound by its window"
        );
        assert_eq!(
            target_of("click", &json!({ "element_token": "s0000002a:11" }), &ok),
            None,
            "a token says no window: the last one stands"
        );
        // The desktop, however it is named.
        assert_eq!(
            target_of("get_desktop_state", &json!({}), &ok),
            Some(Target::Desktop)
        );
        assert_eq!(
            target_of("click", &json!({ "scope": "desktop", "x": 1, "y": 1 }), &ok),
            Some(Target::Desktop)
        );
        assert_eq!(
            target_of(
                "click",
                &json!({ "target": { "kind": "desktop", "display_id": "primary" } }),
                &ok
            ),
            Some(Target::Desktop)
        );
        // A step batch: its last step that names one, in every step form, else its own default.
        let steps = json!({ "pid": 1, "window_id": 2, "steps": [{ "tool": "click", "args": { "pid": 3, "window_id": 4 } }, { "type_text": { "pid": 5, "window_id": 6, "text": "x" } }, { "tool": "press_key", "key": "a" }] });
        assert_eq!(target_of("run_steps", &steps, &ok), window(5, 6));
        let fields = json!({ "steps": [{ "tool": "click", "pid": 11, "window_id": 12, "expect": [{ "text": "x" }] }] });
        assert_eq!(target_of("run_steps", &fields, &ok), window(11, 12));
        assert_eq!(
            target_of(
                "run_steps",
                &json!({ "pid": 1, "window_id": 2, "steps": [{ "press_key": { "key": "a" } }] }),
                &ok
            ),
            window(1, 2)
        );
        // What the result says wins over the arguments: the window it really worked in.
        let said = |structured: Value| json!({ "content": [], "structuredContent": structured });
        assert_eq!(
            target_of(
                "run_steps",
                &json!({ "steps": [{ "click": { "app": "Notes" } }] }),
                &said(json!({ "observe": { "pid": 50, "window_id": 9 } }))
            ),
            window(50, 9)
        );
        assert_eq!(
            target_of(
                "launch_app",
                &json!({ "app": "Notes" }),
                &said(json!({ "owner_pid": 50, "window_id": 10 }))
            ),
            window(50, 10)
        );
        assert_eq!(
            target_of(
                "click",
                &json!({ "element_token": "s1:1" }),
                &said(json!({ "window": { "pid": 51, "window_id": 11 } }))
            ),
            window(51, 11)
        );
        assert_eq!(
            target_of(
                "get_desktop_state",
                &json!({}),
                &said(json!({ "pid": 1, "window_id": 1 }))
            ),
            Some(Target::Desktop),
            "the desktop when the agent asks for it"
        );
        // A failed call says nothing.
        assert_eq!(
            target_of(
                "click",
                &json!({ "pid": 1, "window_id": 2 }),
                &json!({ "content": [{ "type": "text", "text": "window_id_not_found" }], "isError": true })
            ),
            None
        );
        assert_eq!(
            target_of("click", &json!({ "pid": -1, "window_id": 2 }), &ok),
            None,
            "no window from a number that is none"
        );
        assert_eq!(
            app_of_result(&said(
                json!({ "window": { "app_name": "com.apple.Notes" } })
            ))
            .as_deref(),
            Some("Notes")
        );
        assert_eq!(
            app_of_result(&said(
                json!({ "observe": { "pid": 50, "window_id": 9, "app_name": "Notes" } })
            ))
            .as_deref(),
            Some("Notes")
        );
    }

    #[test]
    fn where_the_driver_has_the_agent_is_read_from_its_list() {
        let said = |text: String| json!({ "content": [{ "type": "text", "text": text }], "isError": false });
        let rows = json!([
            { "pid": 7, "app": "Notes", "windows": [], "window_id": 70, "title": "x]. Selected: 9. Select one" },
            { "pid": 8, "app": "Google Chrome", "windows": [], "window_id": 80, "title": "t", "browser": { "cdp": "attached" } },
            { "pid": 9, "app": "Chromium", "windows": [], "window_id": null, "title": "t", "browser": { "cdp": "endpoint_required" } }
        ]);
        let list = |selected: &str| {
            said(format!(
                "Apps with visible windows, frontmost first: {rows}. Selected: {selected}. Select one with {{\"select\":PID}}. Use browser."
            ))
        };
        let chrome = Listed {
            pid: 8,
            window: Some(80),
            app: Some("Google Chrome".into()),
        };
        let notes = Listed {
            pid: 7,
            window: Some(70),
            app: Some("Notes".into()),
        };
        assert_eq!(
            whereabouts(&list("7")),
            Some(Whereabouts {
                selected: Some(notes),
                browser: Some(chrome.clone())
            }),
            "a page's title is not the driver's word"
        );
        assert_eq!(
            whereabouts(&list("9")).unwrap().selected,
            Some(Listed {
                pid: 9,
                window: None,
                app: Some("Chromium".into())
            }),
            "which window is in front is not said"
        );
        assert_eq!(
            whereabouts(&list("5")).unwrap().selected,
            Some(Listed {
                pid: 5,
                window: None,
                app: None
            }),
            "one with no window listed"
        );
        assert_eq!(
            whereabouts(&list("none")),
            Some(Whereabouts {
                selected: None,
                browser: Some(chrome)
            })
        );
        for other in [
            "Selected Notes (pid 7).",
            "Apps with visible windows, frontmost first: [{. Selected: 7.",
            "Apps with visible windows, frontmost first: []; 7",
        ] {
            assert_eq!(whereabouts(&said(other.into())), None, "{other}");
        }
        assert_eq!(
            whereabouts(
                &json!({ "content": [{ "type": "text", "text": "Apps with visible windows, frontmost first: []. Selected: 7." }], "isError": true })
            ),
            None
        );
    }

    #[test]
    fn a_processs_window_is_the_one_in_front_or_none() {
        let front = |windows: Value| {
            front_window(&json!({ "structuredContent": { "windows": windows } }), 7)
        };
        let window = |id: u32, rank: Value, more: Value| {
            let mut window =
                json!({ "pid": 7, "window_id": id, "app_name": "Chromium", "z_index": rank });
            window
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            window
        };
        let found = |id: u32| Some((id, Some("Chromium".to_owned())));
        assert_eq!(
            front(json!([{ "pid": 8, "window_id": 1, "app_name": "Notes" }])),
            None
        );
        assert_eq!(
            front(json!([window(2, Value::Null, json!({}))])),
            found(2),
            "a lone one needs no rank"
        );
        assert_eq!(
            front(json!([
                window(2, json!(1), json!({})),
                window(3, json!(4), json!({}))
            ])),
            found(3)
        );
        assert_eq!(
            front(json!([
                window(2, json!(1), json!({})),
                window(3, Value::Null, json!({}))
            ])),
            None,
            "not said"
        );
        assert_eq!(
            front(json!([
                window(2, json!(1), json!({})),
                window(3, json!(1), json!({}))
            ])),
            None,
            "a tie"
        );
        let popup = json!({ "kind": "passive_popup" });
        assert_eq!(
            front(json!([
                window(2, json!(1), json!({})),
                window(3, json!(4), popup)
            ])),
            found(2)
        );
        let away = json!({ "is_on_screen": false });
        assert_eq!(
            front(json!([
                window(2, json!(1), json!({})),
                window(3, json!(4), away.clone())
            ])),
            found(2)
        );
        assert_eq!(
            front(json!([window(3, Value::Null, away)])),
            found(3),
            "all it has"
        );
    }

    #[test]
    fn a_browser_call_says_which_browser_it_asks_for() {
        for (args, named) in [
            (json!({ "steps": [{ "eval": "1" }] }), None),
            (json!({ "pid": 9, "window_id": 1 }), Some("pid 9")),
            (json!({ "app": "Google Chrome" }), Some("app google chrome")),
            (
                json!({ "profile": "isolated:work" }),
                Some("profile isolated:work"),
            ),
            (json!({ "profile": "existing" }), Some("profile existing")),
        ] {
            assert_eq!(browser_named(&args).as_deref(), named, "{args}");
        }
    }
}
