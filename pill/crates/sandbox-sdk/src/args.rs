//! A command's arguments as the spec has them, checked before anything is
//! asked: the sandbox's id after a `--` barrier, `--name value` options each
//! known and given once, bare flags, and values in range.
//!
//! Option names the spec uses: `--image`, `--thread`, `--project`, `--ttl`,
//! `--from`, `--inbound`, `--isolated`, `--size`, `--vcpu`, `--ram-gb`,
//! `--gpu`, `--os`, `--job`, `--ephemeral`, `--port`, `--public`,
//! `--cursor`, `--name`, `--id`, `--to`; v1.6 `--width`, `--height`,
//! `--view-only`, `--mode`; v1.7 `--endpoint-port`.

use crate::fail::Fail;
use std::io::{IsTerminal, Read};

/// Whether a sandbox id may hold `c`: a plain space, or a character that
/// shows on its own. No control character or line separator, no blank, and
/// nothing that turns text round, joins it or hides it (bidi marks,
/// zero-width characters, variation selectors, fillers, tags). The same set
/// as the hub's (`pill_proto::places::sandbox_id_takes`), written out here so
/// a provider's plugin needs none of the hub's types; a test holds the two
/// together, character by character.
fn id_takes(c: char) -> bool {
    let unseen = c.is_control()
        || c.is_whitespace()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        );
    c == ' ' || !unseen
}

/// A sandbox id as the spec allows one: given, not starting with `-` (it
/// would read as an option), and holding no line break, control or invisible
/// character.
pub fn sandbox_id(id: &str) -> Result<&str, Fail> {
    if id.is_empty() {
        return Err(Fail::usage("name the sandbox after `--`"));
    }
    if id.starts_with('-') {
        return Err(Fail::usage("a sandbox's id does not start with `-`"));
    }
    if !id.chars().all(id_takes) {
        return Err(Fail::usage("a sandbox's id holds no line break, control or invisible character"));
    }
    Ok(id)
}

/// A sandbox id as `destroy` takes one: [`sandbox_id`]'s, or one kept from
/// before an id was held to what shows (a tab in it, a bidi mark), as the hub
/// still asks for it to be destroyed. Never one that starts with `-` or holds
/// a line break or NUL.
fn sandbox_id_let_go(id: &str) -> Result<&str, Fail> {
    if id.is_empty() || id.starts_with('-') || id.contains(['\0', '\n', '\r']) {
        return sandbox_id(id);
    }
    Ok(id)
}

/// The id after `--`: what came before it, the id, and what follows it.
/// `what` is the command: `destroy` alone takes an id kept from before
/// (`sandbox_id_let_go`).
pub fn after_dashes<'a>(args: &'a [String], what: &str) -> Result<(&'a [String], &'a str, &'a [String]), Fail> {
    let at = args.iter().position(|a| a == "--").ok_or_else(|| Fail::usage(format!("`{what}` takes the sandbox's id after `--`")))?;
    let (before, after) = (&args[..at], &args[at + 1..]);
    let id = after.first().ok_or_else(|| Fail::usage(format!("`{what}` takes the sandbox's id after `--`")))?;
    let id = if what == "destroy" { sandbox_id_let_go(id)? } else { sandbox_id(id)? };
    Ok((before, id, &after[1..]))
}

/// `--name value` options, each one of `known` and given once.
pub fn options<'a>(args: &'a [String], known: &[&str]) -> Result<Vec<(&'a str, &'a str)>, Fail> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let name = args[i].as_str();
        if !known.contains(&name) {
            return Err(Fail::usage(format!("`{}` is not an option here (known: {})", name.chars().take(80).collect::<String>(), known.join(", "))));
        }
        let value = args.get(i + 1).ok_or_else(|| Fail::usage(format!("`{name}` needs a value")))?;
        if out.iter().any(|(n, _)| *n == name) {
            return Err(Fail::usage(format!("`{name}` is given twice")));
        }
        out.push((name, value.as_str()));
        i += 2;
    }
    Ok(out)
}

/// `args` without the bare flag `name`, and whether it was given (once).
pub fn flag(args: &[String], name: &str) -> Result<(Vec<String>, bool), Fail> {
    let rest: Vec<String> = args.iter().filter(|a| *a != name).cloned().collect();
    match args.len() - rest.len() {
        0 => Ok((rest, false)),
        1 => Ok((rest, true)),
        _ => Err(Fail::usage(format!("`{name}` is given twice"))),
    }
}

/// The value given for `name`, if it was.
pub fn option<'a>(given: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    given.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// Nothing after the id.
pub fn no_more(rest: &[String], what: &str) -> Result<(), Fail> {
    if rest.is_empty() {
        Ok(())
    } else {
        Err(Fail::usage(format!("`{what}` takes one sandbox id")))
    }
}

/// `raw` if it is one of `allowed`, as `option` (`--inbound`, `--size`)
/// takes it: `invalid_input` otherwise.
pub fn one_of(option: &str, raw: &str, allowed: &[&'static str]) -> Result<&'static str, Fail> {
    allowed
        .iter()
        .copied()
        .find(|m| *m == raw)
        .ok_or_else(|| Fail::invalid_input(format!("`{option}` is one of {}, not `{}`", allowed.join(", "), raw.chars().take(40).collect::<String>())))
}

/// A port a service listens on in the sandbox (`--port`).
pub fn port(raw: &str) -> Result<u16, Fail> {
    port_of("--port", raw)
}

/// [`port`], as `option` (`--endpoint-port`) takes it.
pub fn port_of(option: &str, raw: &str) -> Result<u16, Fail> {
    match raw.parse::<u32>() {
        Ok(p @ 1..=65535) if !raw.starts_with('+') => Ok(p as u16),
        _ => Err(Fail::invalid_input(format!("`{option}` is a port from 1 to 65535, not `{}`", raw.chars().take(20).collect::<String>()))),
    }
}

/// `--ttl`'s seconds, kept between `least` and `most`.
pub fn ttl_s(raw: &str, least: u64, most: u64) -> Result<u64, Fail> {
    raw.parse::<u64>().map(|t| t.clamp(least, most)).map_err(|_| Fail::usage("`--ttl` is a number of seconds"))
}

/// A whole number from 1 to `most` (`--vcpu`, `--ram-gb`): `invalid_input`
/// otherwise, a sign or a fraction included.
pub fn count_up_to(option: &str, raw: &str, most: u32) -> Result<u32, Fail> {
    match raw.parse::<u32>() {
        Ok(n) if (1..=most).contains(&n) && !raw.starts_with('+') => Ok(n),
        _ => Err(Fail::invalid_input(format!("`{option}` is a whole number from 1 to {most}, not `{}`", raw.chars().take(20).collect::<String>()))),
    }
}

/// `args` quoted for a POSIX shell, as one line. An argument with `=` is
/// quoted too: first, unquoted, it would be a variable's assignment.
pub fn shell_line(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if !a.is_empty() && a.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./:,+@%".contains(&b)) {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The exit code a command's own passes on as: 0 to 255 as they are, a
/// signal (negative) as 128 + its number, anything else as 1.
pub fn exit_code(code: i64) -> i32 {
    match code {
        0..=255 => code as i32,
        i64::MIN => 1,
        c if c < 0 => 128 + (-c).min(127) as i32,
        _ => 1,
    }
}

/// stdin, when it is not a terminal: at most `most` bytes.
pub fn read_stdin(most: usize) -> Result<Option<Vec<u8>>, Fail> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Ok(None);
    }
    let mut got = Vec::new();
    stdin.lock().take(most as u64 + 1).read_to_end(&mut got).map_err(|err| Fail::new(1, crate::codes::BAD_STDIN, format!("stdin could not be read: {err}")))?;
    if got.len() > most {
        return Err(Fail::new(1, crate::codes::BAD_STDIN, format!("stdin is past {} MiB", most / (1024 * 1024))));
    }
    Ok(Some(got))
}

/// The process's arguments, past its own name.
pub fn from_process() -> Vec<String> {
    std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_id_is_after_the_barrier_and_never_an_option() {
        let args = v(&["--port", "80", "--", "sbx_1", "more"]);
        let (before, id, rest) = after_dashes(&args, "endpoint").unwrap();
        assert_eq!((before.len(), id, rest), (2, "sbx_1", &v(&["more"])[..]));
        for bad in [v(&["sbx_1"]), v(&["--"]), v(&["--", "-rf"]), v(&["--", "a\nb"]), v(&["--", "a\rb"]), v(&["--", "a\0b"]), v(&["--", ""])] {
            assert_eq!(after_dashes(&bad, "status").unwrap_err().code, "bad_args", "{bad:?}");
        }
    }

    /// An id is seen whole, and the hub's rule takes and refuses the same
    /// characters: an id a provider's plugin hands on is one the hub keeps.
    #[test]
    fn an_id_holds_what_the_hub_lets_one_hold() {
        for good in ["sbx_1", "pill-thr-01j-0a1b", "a:b/c@d.e", "my box", "沙箱"] {
            assert_eq!(sandbox_id(good).unwrap(), good);
        }
        for bad in ["a\tb", "a\u{1B}[2Kb", "a\u{202E}b", "a\u{200B}b", "a\u{200D}b", "a\u{2028}b", "a\u{A0}b"] {
            assert_eq!(sandbox_id(bad).unwrap_err().message, "a sandbox's id holds no line break, control or invisible character", "{bad:?}");
        }
        let apart: Vec<char> = (char::MIN..=char::MAX).filter(|c| id_takes(*c) != pill_proto::places::sandbox_id_takes(*c)).collect();
        assert!(apart.is_empty(), "{apart:?}");
    }

    /// One kept from before the rule is still destroyed, and nothing else.
    #[test]
    fn destroy_alone_takes_an_id_kept_from_before() {
        for kept in ["a\tb", "a\u{202E}b", "a\u{200B}b"] {
            let args = v(&["--", kept]);
            assert_eq!(after_dashes(&args, "destroy").unwrap().1, kept);
            for other in ["status", "exec", "stop", "kill", "resume", "sync", "endpoint", "warm save"] {
                assert_eq!(after_dashes(&args, other).unwrap_err().code, "bad_args", "{other}: {kept:?}");
            }
        }
        for bad in ["", "-rf", "-\t", "a\nb", "a\rb", "a\0b"] {
            assert_eq!(after_dashes(&v(&["--", bad]), "destroy").unwrap_err().code, "bad_args", "{bad:?}");
        }
    }

    #[test]
    fn options_are_known_valued_and_given_once() {
        let args = v(&["--size", "large", "--ttl", "60"]);
        let given = options(&args, &["--size", "--ttl"]).unwrap();
        assert_eq!((option(&given, "--size"), option(&given, "--ttl"), option(&given, "--gpu")), (Some("large"), Some("60"), None));
        for bad in [v(&["--bogus", "x"]), v(&["--size"]), v(&["--size", "a", "--size", "b"])] {
            assert_eq!(options(&bad, &["--size"]).unwrap_err().code, "bad_args", "{bad:?}");
        }
        assert_eq!(flag(&v(&["--public", "--port", "1"]), "--public").unwrap(), (v(&["--port", "1"]), true));
        assert!(flag(&v(&["--public", "--public"]), "--public").is_err());
        assert!(no_more(&v(&["x"]), "resume").is_err() && no_more(&[], "resume").is_ok());
    }

    #[test]
    fn values_are_in_range() {
        assert_eq!(one_of("--size", "large", &["small", "large"]).unwrap(), "large");
        let bad = one_of("--size", "huge", &["small", "large"]).unwrap_err();
        assert_eq!((bad.exit, bad.code.as_str(), bad.message.as_str()), (2, "invalid_input", "`--size` is one of small, large, not `huge`"));
        assert_eq!(port("8080").unwrap(), 8080);
        assert!(port("+80").is_err() && port("0").is_err());
        assert_eq!((ttl_s("5", 600, 900).unwrap(), ttl_s("99999", 600, 900).unwrap()), (600, 900));
        assert_eq!(ttl_s("soon", 1, 2).unwrap_err().code, "bad_args");
        assert_eq!(count_up_to("--vcpu", "8", 16).unwrap(), 8);
        for bad in ["0", "17", "-1", "+2", "2.5", ""] {
            assert_eq!(count_up_to("--vcpu", bad, 16).unwrap_err().code, "invalid_input", "{bad:?}");
        }
    }

    #[test]
    fn quoting_and_exit_codes() {
        assert_eq!(shell_line(&v(&["FOO=bar", "a b", "x"])), "'FOO=bar' 'a b' x");
        assert_eq!((exit_code(0), exit_code(-9), exit_code(256)), (0, 137, 1));
    }
}
