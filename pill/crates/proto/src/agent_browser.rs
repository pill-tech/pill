//! An Agent Browser command line, read as its own CLI reads it (v0.45.0,
//! the catalog's pin: `cli/src/flags.rs`), for the hub and the node alike:
//! which session a run is of decides whose browser is shown.
//!
//! Its global flags are read anywhere before a lone `--`, after the command
//! too, and the last one given wins: `open x --session two` is a run of
//! `two`.
//!
//! What a `batch` of it runs is read here too, and held to what the call
//! itself is ([`blocked_in_batch`]): by the hub before any machine is asked,
//! and by the node again.

use crate::integrations_exec::{IntegrationRunSpec, blocked_flag, blocked_flag_reason, blocked_prefix, blocked_subcommand_reason, normalized_blocked_flag, runs_subcommand, starts_with_flag};

/// The one integration whose words are read so.
pub const AGENT_BROWSER: &str = "agent-browser";

/// Its commands: what ends `--restore`'s optional value.
const COMMANDS: &[&str] = &[
    "open", "goto", "navigate", "back", "forward", "reload", "read", "click", "dblclick", "fill", "type", "hover", "focus", "check", "uncheck", "select", "drag", "upload", "download", "press", "key", "keydown", "keyup", "keyboard", "scroll",
    "scrollintoview", "scrollinto", "wait", "screenshot", "pdf", "snapshot", "eval", "close", "quit", "exit", "inspect", "auth", "confirm", "deny", "connect", "stream", "get", "is", "find", "mouse", "set", "network", "storage", "cookies", "tab",
    "window", "frame", "dialog", "trace", "profiler", "record", "console", "errors", "highlight", "clipboard", "state", "tap", "swipe", "device", "diff", "batch", "react", "vitals", "web-vitals", "a11y", "pushstate", "removeinitscript", "session",
    "mcp", "doctor", "install", "upgrade", "profiles", "skills", "dashboard", "plugin", "plugins", "chat", "webmcp", "flow",
];

/// Its global flags that take a value.
const VALUED: &[&str] = &[
    "--session",
    "--restore-save",
    "--restore-check-url",
    "--restore-check-text",
    "--restore-check-fn",
    "--namespace",
    "--headers",
    "--executable-path",
    "--cdp",
    "--cdp-headers",
    "--extension",
    "--init-script",
    "--enable",
    "--profile",
    "--state",
    "--proxy",
    "--proxy-bypass",
    "--args",
    "--user-agent",
    "-p",
    "--provider",
    "--device",
    "--session-name",
    "--color-scheme",
    "--download-path",
    "--max-output",
    "--allowed-domains",
    "--capture",
    "--action-policy",
    "--confirm-actions",
    "--config",
    "--engine",
    "--input-mode",
    "--screenshot-dir",
    "--screenshot-quality",
    "--screenshot-format",
    "--idle-timeout",
    "--ca-cert",
    "--model",
];

/// What an Agent Browser run is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgentBrowserCall<'a> {
    /// Its command (`open`): the first word that is no flag nor a flag's
    /// value.
    pub command: Option<&'a str>,
    pub session: Option<&'a str>,
    pub namespace: Option<&'a str>,
    /// `-p`, `--provider`: said here, it stands over the profile's.
    pub provider: Option<&'a str>,
    /// `--cdp`: a browser the caller names itself, no provider's.
    pub cdp: bool,
    /// `--debug`, as said. A command that says it otherwise than the
    /// session's daemon was started with restarts it, its browser lost.
    pub debug: Option<bool>,
    /// `--help` or `--version`: nothing is run.
    pub info: bool,
    /// Something in it may point it at a session not read here: a
    /// `--config` file, or a form of a flag its CLI does not take
    /// (`--session=x`).
    pub unsure: bool,
}

impl<'a> AgentBrowserCall<'a> {
    pub fn read(argv: &'a [String]) -> AgentBrowserCall<'a> {
        AgentBrowserCall::parted(argv).0
    }

    /// The words of `argv` that are its command's own: after it, and neither a
    /// global flag nor what one takes. Those of `batch` are command lines.
    /// Whatever is after a lone `--` is among them, and so is a word that
    /// starts as a flag does and has a space in it.
    pub fn said(argv: &'a [String]) -> Vec<&'a str> {
        AgentBrowserCall::parted(argv).1
    }

    fn parted(argv: &'a [String]) -> (AgentBrowserCall<'a>, Vec<&'a str>) {
        let mut said = Vec::new();
        let mut call = AgentBrowserCall::default();
        let mut words = argv.iter().map(String::as_str).peekable();
        while let Some(word) = words.next() {
            if word == "--" {
                said.extend(words);
                break;
            }
            // `wait --state visible` is the command's own.
            if word == "--state" && call.command == Some("wait") {
                continue;
            }
            if VALUED.contains(&word) {
                let value = words.next();
                match word {
                    "--session" => call.session = value.or(call.session),
                    "--namespace" => call.namespace = value.or(call.namespace),
                    "-p" | "--provider" => call.provider = value.or(call.provider),
                    "--cdp" => call.cdp = true,
                    "--config" => call.unsure = true,
                    _ => {}
                }
                continue;
            }
            if let Some(value) = word.strip_prefix("--provider=").or_else(|| word.strip_prefix("-p=")).or_else(|| word.strip_prefix("AGENT_BROWSER_PROVIDER=")) {
                (call.provider, call.unsure) = (Some(value), true);
                continue;
            }
            if let Some(value) = word.strip_prefix("--session=") {
                (call.session, call.unsure) = (Some(value), true);
                continue;
            }
            match word {
                "--restore" => {
                    if call.command.is_none() {
                        words.next_if(|next| !next.starts_with('-') && !COMMANDS.contains(next));
                    }
                }
                "--debug" => call.debug = Some(words.next_if(|next| matches!(*next, "true" | "false")) != Some("false")),
                "--help" | "-h" | "--version" | "-V" => call.info = true,
                _ if word.starts_with("--namespace=") || word.starts_with("--config=") || word.starts_with("--debug=") => call.unsure = true,
                _ if word.starts_with('-') && !word.contains(char::is_whitespace) => {}
                // The value of a switch (`--headed false`), never a command.
                "true" | "false" if call.command.is_none() => {}
                _ if call.command.is_some() => said.push(word),
                _ if word.starts_with('-') => {}
                _ => call.command = Some(word),
            }
        }
        (call, said)
    }

    /// Whether `argv` is sure to start neither a browser nor its service, nor
    /// to ask one that runs: help, its version, or the `skills` it prints from
    /// files. Its `main` ends each before it looks for a service
    /// (`cli/src/main.rs`, v0.45.0).
    ///
    /// Read more strictly than [`Self::read`] does, as what is let by here
    /// needs no browser held for it: every word is one known to be harmless
    /// where it is, and anything else says no. That is any flag but `--json`
    /// and those asked for here, in any other form or case too, a lone `--`,
    /// and `batch` whatever it runs: it hands even `skills` to its service.
    /// Not `session list`, `auth list` or `state list` either: they answer of
    /// the folders, or by the service, of the browser held.
    pub fn opens_no_browser(argv: &[String]) -> bool {
        // `--json` goes anywhere before a `--`, with its value if it has one.
        let mut words = Vec::new();
        let mut said = argv.iter().map(String::as_str).peekable();
        while let Some(word) = said.next() {
            if word == "--json" {
                said.next_if(|next| matches!(*next, "true" | "false"));
            } else {
                words.push(word);
            }
        }
        let (flags, plain): (Vec<&str>, Vec<&str>) = words.iter().copied().partition(|word| word.starts_with('-'));
        if !flags.is_empty() && flags.iter().all(|flag| matches!(*flag, "--help" | "-h" | "--version" | "-V")) {
            return plain.first().is_none_or(|command| *command != "batch" && COMMANDS.contains(command));
        }
        match words.as_slice() {
            ["skills"] | ["skills", "list"] => true,
            ["skills", "path", rest @ ..] => flags.is_empty() && rest.len() <= 1,
            ["skills", "get", rest @ ..] => {
                let mut rest = rest.iter();
                while let Some(word) = rest.next() {
                    let known = match *word {
                        "--full" | "--all" => true,
                        "--ref" => rest.next().is_some_and(|name| !name.starts_with('-')),
                        word => !word.starts_with('-'),
                    };
                    if !known {
                        return false;
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// The words that ask the same session's daemon for its browser's own
    /// address (`get cdp-url`), which never launches one; its CLI prints
    /// that address alone. None where it may be another session's.
    pub fn cdp_url_argv(&self) -> Option<Vec<String>> {
        if self.unsure {
            return None;
        }
        let debug = self.debug.map(|on| if on { "true" } else { "false" });
        let flags = [("--session", self.session), ("--namespace", self.namespace), ("--debug", debug), ("--json", Some("false"))];
        let said = flags.into_iter().filter_map(|(flag, value)| Some([flag, value?])).flatten();
        Some(said.chain(["get", "cdp-url"]).map(str::to_owned).collect())
    }
}

/// What a `batch` whose piped commands cannot be read is refused with.
const BATCH_UNREAD: &str = "`batch` reads its commands as a list of lists of words: [[\"open\", \"https://example.com\"], [\"snapshot\"]]";

/// The commands the `batch` in `argv` is given, each as its words: those in
/// its own words, each a command line, and the ones in `stdin`, a list of
/// lists of words. Both, whichever of the two it then runs. None where `argv`
/// is no `batch`, in any case; an error where something is piped that is no
/// such list, as what it would run cannot then be told.
pub fn batch_commands(argv: &[String], stdin: Option<&[u8]>) -> Result<Option<Vec<Vec<String>>>, String> {
    if !AgentBrowserCall::read(argv).command.is_some_and(|command| command.eq_ignore_ascii_case("batch")) {
        return Ok(None);
    }
    let mut commands: Vec<Vec<String>> = AgentBrowserCall::said(argv).into_iter().map(command_words).collect();
    if let Some(stdin) = stdin.filter(|stdin| !stdin.trim_ascii().is_empty()) {
        commands.extend(serde_json::from_slice::<Vec<Vec<String>>>(stdin).map_err(|_| BATCH_UNREAD)?);
    }
    Ok(Some(commands))
}

/// Why `words`, one of a `batch`'s own commands, is refused whoever runs it:
/// another `batch`, whose commands would go unread, or what `run`'s manifest
/// blocks of the call itself.
pub fn blocked_batch_command(run: &IntegrationRunSpec, words: &[String]) -> Option<String> {
    if runs_subcommand(words, &["batch"]) {
        return Some("`batch` is never one of a batch's own commands".into());
    }
    if let Some(prefix) = blocked_prefix(&run.blocked_subcommands, &[], &[], words) {
        return Some(blocked_subcommand_reason(prefix, "this integration", starts_with_flag(words)));
    }
    let normalized = || if run.normalize_blocked_flags { normalized_blocked_flag(&run.blocked_flags, &[], &[], words) } else { None };
    blocked_flag(&run.blocked_flags, &[], &[], words).or_else(normalized).map(|rule| blocked_flag_reason(rule, "this integration"))
}

/// Why `run`, a `batch` of Agent Browser's, is refused for one of the commands
/// it runs ([`blocked_batch_command`]), or for what is piped to it, if it is.
/// The rules every run is held to read a batch's command as one word and what
/// is piped not at all, so `connect 9222` in either would attach to the
/// member's own Chrome.
pub fn blocked_in_batch(run: &IntegrationRunSpec, stdin: Option<&[u8]>) -> Option<String> {
    if run.integration_id != AGENT_BROWSER {
        return None;
    }
    match batch_commands(&run.argv, stdin) {
        Ok(commands) => commands?.iter().find_map(|words| blocked_batch_command(run, words)).map(|why| format!("one of this `batch`'s commands: {why}")),
        Err(why) => Some(why),
    }
}

/// A command line's words, as a shell parts them: by spaces, but for those
/// quoted or after a backslash.
pub fn command_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => word.get_or_insert_default().extend(chars.next()),
            (None, _) if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn a_command_line_is_read_as_its_own_cli_reads_it() {
        let read = |line: &str, want: (Option<&str>, Option<&str>, Option<&str>, Option<&str>)| {
            let argv = words(line);
            let call = AgentBrowserCall::read(&argv);
            assert_eq!((call.command, call.session, call.namespace, call.provider), want, "{line}");
        };
        read("snapshot", (Some("snapshot"), None, None, None));
        read("-p browser-use --session one open https://example.com", (Some("open"), Some("one"), None, Some("browser-use")));
        // The last one wins, after the command too.
        read("--session one open https://example.com --session two -p local", (Some("open"), Some("two"), None, Some("local")));
        read("-p browser-use --provider local open x", (Some("open"), None, None, Some("local")));
        // A flag's value is never the command.
        read("--namespace close --session-name open --profile read snapshot", (Some("snapshot"), None, Some("close"), None));
        read("--headed false --json open x", (Some("open"), None, None, None));
        read("--restore login-state open x", (Some("open"), None, None, None));
        read("--restore open x", (Some("open"), None, None, None));
        read("--state /tmp/auth.json wait --state visible", (Some("wait"), None, None, None));
        // Nothing past `--` is a flag.
        read("eval -- --session two -p browser-use", (Some("eval"), None, None, None));
        read("", (None, None, None, None));
        // One with no value says nothing.
        read("open x --session", (Some("open"), None, None, None));

        let flags = |line: &str| {
            let argv = words(line);
            let call = AgentBrowserCall::read(&argv);
            (call.cdp, call.info, call.unsure)
        };
        assert_eq!(flags("--cdp 9222 open x"), (true, false, false));
        assert_eq!(flags("-p browser-use --version"), (false, true, false));
        assert_eq!(flags("open -h"), (false, true, false));
        assert_eq!(flags("--user-agent --help open x"), (false, false, false), "a value");
        for unsure in ["--config a.json open x", "open x --session=two", "--namespace=a open x", "--provider=browser-use open x", "--debug=true open x"] {
            assert_eq!(flags(unsure), (false, false, true), "{unsure}");
        }
    }

    /// A command's own words are told from the global flags among them, and
    /// from what those take.
    #[test]
    fn a_commands_own_words_are_no_flags_nor_what_one_takes() {
        let said = |argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|word| (*word).to_owned()).collect();
            AgentBrowserCall::said(&argv).join("|")
        };
        assert_eq!(said(&["--session", "batch", "batch", "open x", "--session", "two", "get url"]), "open x|get url");
        assert_eq!(said(&["batch", "--session", "two"]), "");
        assert_eq!(said(&["batch", "--bail", "--headers", "open x", "--json"]), "", "a value, whatever it looks like");
        assert_eq!(said(&["batch", "--bail open x", "-i"]), "--bail open x");
        assert_eq!(said(&["batch", "a", "--", "--session", "b"]), "a|--session|b");
        assert_eq!((said(&["open"]), said(&[]), said(&["--json"])), (String::new(), String::new(), String::new()));
    }

    /// A `batch` is held to what the call itself is, in its words or piped to
    /// it: nothing its manifest blocks, no other `batch`, and nothing unread.
    #[test]
    fn a_batch_runs_nothing_its_manifest_blocks_and_nothing_unread() {
        use crate::integrations_exec::BlockedFlagRule;
        let run = |argv: &[&str]| IntegrationRunSpec {
            integration_id: AGENT_BROWSER.into(),
            argv: argv.iter().map(|word| (*word).to_owned()).collect(),
            blocked_subcommands: vec![vec!["connect".into()]],
            blocked_flags: vec![BlockedFlagRule { subcommand: None, flag: "--auto-connect".into() }, BlockedFlagRule { subcommand: Some(vec!["install".into()]), flag: "-d".into() }],
            ..IntegrationRunSpec::default()
        };
        for (line, said) in [("connect 9222", "`connect`"), ("'con'nect 9222", "`connect`"), ("open x --AUTO-CONNECT", "`--auto-connect`"), ("install -d", "`-d`"), ("batch 'connect 9222'", "`batch`"), ("BATCH x", "`batch`"), ("--json batch x", "`batch`")] {
            for argv in [&["batch", "get url", line][..], &["BATCH", line], &["--session", "a", "Batch", "--bail", "--", line]] {
                let why = blocked_in_batch(&run(argv), None).unwrap_or_else(|| panic!("{argv:?} is let through"));
                assert!(why.starts_with("one of this `batch`'s commands: ") && why.contains(said), "{argv:?}: {why}");
            }
            let piped = serde_json::to_vec(&[command_words("get url"), command_words(line)]).unwrap();
            assert!(blocked_in_batch(&run(&["batch"]), Some(&piped)).is_some_and(|why| why.contains(said)), "{line}");
        }
        for unread in ["connect 9222", r#"["connect 9222"]"#, "[[1]]", "{}", "\u{feff}[]"] {
            assert_eq!(blocked_in_batch(&run(&["batch", "get url"]), Some(unread.as_bytes())).as_deref(), Some(BATCH_UNREAD), "{unread}");
        }
        // By another spelling, only where the manifest folds them.
        let folded = |normalize_blocked_flags: bool| IntegrationRunSpec { normalize_blocked_flags, ..run(&["batch", "open x --autoConnect"]) };
        assert!(blocked_in_batch(&folded(true), None).is_some_and(|why| why.contains("`--auto-connect`")));
        assert_eq!(blocked_in_batch(&folded(false), None), None);
        for (argv, stdin) in [(&["batch", "fill @e1 connect", "find text batch click", "install"][..], None), (&["batch"], Some(r#"[["open","https://example.com"],["fill","@e1","batch"],[]]"#)), (&["batch", "get url"], Some(" \n")), (&["eval", "--stdin"], Some("connect 9222")), (&["fill", "@e1", "batch", "connect 9222"], None)] {
            assert_eq!(blocked_in_batch(&run(argv), stdin.map(str::as_bytes)), None, "{argv:?} {stdin:?}");
        }
        let other = IntegrationRunSpec { integration_id: "example".into(), ..run(&["batch", "connect 9222"]) };
        assert_eq!(blocked_in_batch(&other, Some(b"x")), None, "Agent Browser's alone");
    }

    /// The first were run at v0.45.0 under `strace`: none started a process or
    /// opened a socket. The rest are refused, not all for what they do: some
    /// start its service or answer of one, some are not known, and some start
    /// nothing (`batch --help`, `--session a skills get core`) but are in no
    /// form that is sure to.
    #[test]
    fn only_what_is_sure_to_open_no_browser_is_said_to() {
        let opens_none = |argv: &[&str]| AgentBrowserCall::opens_no_browser(&argv.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>());
        for line in [
            "skills",
            "skills list",
            "skills get core",
            "skills get core --full",
            "skills get --all --json",
            "skills get core --ref commands",
            "skills path core",
            "--json skills get core",
            "--json true skills list",
            "skills --json false get core",
            "--help",
            "-h --json",
            "--version",
            "-V",
            "open --help",
            "--help open",
            "open https://example.com -h",
            "skills get --help",
        ] {
            assert!(opens_none(&line.split(' ').collect::<Vec<_>>()), "{line}");
        }
        for line in [
            // A browser's, or its service's.
            "open https://example.com",
            "get url",
            "snapshot",
            "read https://example.com",
            "close",
            "session list",
            "auth list",
            "state list",
            "doctor",
            "install",
            "connect 9222",
            "mcp",
            // `batch`, whatever is in it.
            "batch",
            "batch skills",
            "batch --help",
            "--version batch",
            "--json batch --version",
            // Not known.
            "nothing",
            "nothing --help",
            "SKILLS get core",
            "skills install x",
            "skills list more",
            "skills get core --other",
            "skills get core --ref",
            "skills get core --ref --full",
            "skills get core --ref=commands",
            "skills path a b",
            "skills path --full",
            // Not a command's help: a flag's value, or past a `--`.
            "open x --user-agent --help",
            "--session --version open x",
            "open -- --help",
            "-- skills get core",
            "skills get -- core",
            "skills -- --version",
            // Any other flag, before its command or after, in any form.
            "--session a skills get core",
            "--profile Default skills get core",
            "--cdp 9222 --version",
            "--executable-path /tmp/x skills",
            "--config a.json --help",
            "-p browser-use skills get core",
            "skills get core --auto-connect",
            "--restore skills open x",
            "--headed false skills",
            "--debug skills",
            "--json=true skills",
            "--HELP",
            "--help=open",
            "true skills get core",
        ] {
            assert!(!opens_none(&line.split(' ').collect::<Vec<_>>()), "{line}");
        }
        assert!(!opens_none(&[]), "nothing said");
        for argv in [&[""][..], &["", "--help"], &["skills get core"], &["open x", "--help"], &["open", "--help x"], &["batch", "skills get core"], &["skills", ""], &[" skills"]] {
            assert!(!opens_none(argv), "{argv:?}");
        }
    }

    #[test]
    fn a_sessions_browser_is_asked_for_by_the_flags_that_pick_its_daemon() {
        let asked = |line: &str| AgentBrowserCall::read(&words(line)).cdp_url_argv().map(|argv| argv.join(" "));
        assert_eq!(asked("-p browser-use open https://example.com").as_deref(), Some("--json false get cdp-url"), "neither its provider nor its command");
        assert_eq!(asked("--session one open x --namespace w --session two").as_deref(), Some("--session two --namespace w --json false get cdp-url"));
        // Said as the run said it, or its daemon would be started again.
        assert_eq!(asked("--debug open x").as_deref(), Some("--debug true --json false get cdp-url"));
        assert_eq!(asked("--debug open x --debug false").as_deref(), Some("--debug false --json false get cdp-url"));
        // A restore key picks no daemon.
        assert_eq!(asked("--session-name login open x").as_deref(), Some("--json false get cdp-url"));
        assert_eq!(asked("--config a.json open x"), None);
        assert_eq!(asked("open x --session=two"), None);
    }
}
