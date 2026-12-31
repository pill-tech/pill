//! Self-hosted accounting books (INT-4C): Beancount (`dev.pill.beancount`)
//! runs the unmodified `bean-query` from PyPI `beanquery`, read-only, with
//! `beancount` itself held to the audited release; nothing it can be asked
//! writes over a file.

use std::collections::BTreeMap;
use std::path::Path;

use pill_plugin::installer::{build_package_install_argv, check_install_spec, InstallPlan, InstallStrategy, PlatformTarget};
use pill_plugin::integration::{self as integ, IntegrationCategory, IntegrationManifest};
use pill_plugin::runner::{check_blocked_arg_substrings, check_blocked_flags, check_blocked_flags_for_tier};

const INSTALL_DIR: &str = "/opt/pill/installs/dev.pill.beancount/0.2.0";

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn shipped_beancount() -> IntegrationManifest {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/beancount/pill-plugin.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("beancount: {err}"));
    IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("beancount: {err}"))
}

/// Refused by any rule a call meets before it runs: a blocked flag at the
/// read-only level, or a blocked substring.
fn refused(manifest: &IntegrationManifest, argv: &[&str]) -> bool {
    let argv = strings(argv);
    check_blocked_flags_for_tier(manifest, integ::CapabilityTier::ReadOnly, &argv).is_err() || check_blocked_arg_substrings(manifest, &argv).is_err()
}

#[test]
fn beancount_installs_the_audited_bean_query_and_beancount() {
    let beancount = shipped_beancount();
    assert_eq!(beancount.check(None, true), Ok(()));
    assert_eq!((beancount.id.as_str(), beancount.name.as_str(), beancount.display()), ("dev.pill.beancount", "Beancount", "Beancount"));
    assert_eq!((beancount.category, beancount.subcategory.as_deref()), (IntegrationCategory::BusinessFinance, Some("accounting_finance")));
    let summary = beancount.summary.as_deref().unwrap();
    assert!(summary.chars().count() <= integ::BUILT_IN_SUMMARY_MOST, "{summary}");
    assert_eq!((beancount.upstream_repo.as_deref(), beancount.binary_name.as_deref(), beancount.license.as_str()), (Some("https://github.com/beancount/beanquery"), Some("bean-query"), "GPL-2.0-only"));

    // uv, the exact audited beanquery, wheels only, beancount held to 3.2.3
    // (beanquery asks only for beancount>=2.3.4).
    let install = beancount.install.as_ref().unwrap();
    assert_eq!((install.strategy, install.package_spec.as_deref(), install.version.as_deref(), install.no_auto_update), (InstallStrategy::Uv, Some("beanquery"), Some("0.2.0"), true));
    assert_eq!(install.constraints, strings(&["beancount==3.2.3"]));
    assert_eq!(check_install_spec(install), Vec::<String>::new());
    let InstallPlan::Command { argv, files, .. } = build_package_install_argv(install, PlatformTarget::LinuxX86_64, Path::new(INSTALL_DIR)).unwrap() else { panic!("a command") };
    let constraints = Path::new(INSTALL_DIR).join("constraints.txt");
    assert_eq!(argv, strings(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "--constraints", constraints.to_str().unwrap(), "beanquery==0.2.0"]));
    assert_eq!(files, BTreeMap::from([(constraints, "beancount==3.2.3\n".to_string())]));
}

/// What an agent is told: absolute paths (a run's working folder is the
/// integration's own), and that a book is code.
#[test]
fn beancount_tells_agents_to_name_the_members_own_books_by_absolute_path() {
    let beancount = shipped_beancount();
    assert!(!beancount.aliases.iter().any(|alias| alias == "bean-check"), "bean-check is never linked or run");
    let hints = &beancount.agent_hints;
    assert!(!hints.quick_examples.is_empty());
    for example in &hints.quick_examples {
        let book = example.split_whitespace().find(|word| word.ends_with("main.beancount")).unwrap_or_else(|| panic!("{example}"));
        assert!(book.starts_with('/'), "{example}: the books by their absolute path");
        assert!(!refused(&beancount, &example.split_whitespace().skip(1).collect::<Vec<_>>()), "{example}");
    }
    let notes = hints.safety_notes.join("\n");
    for words in ["absolute path", "member's own books", "runs Python code", ".gpg", "--output"] {
        assert!(notes.contains(words), "a safety note says {words:?}");
    }
}

#[test]
fn beancount_is_read_only_local_and_never_writes_a_file() {
    let beancount = shipped_beancount();
    let runtime = &beancount.runtime;
    assert_eq!(runtime.mode, integ::RuntimeMode::Cli);
    assert_eq!(runtime.command(), "bean-query");
    assert!(runtime.args.is_empty());
    assert_eq!(runtime.capability_tiers, vec![integ::CapabilityTier::ReadOnly], "it reports; it never edits the books");
    assert_eq!(runtime.execution_locality, integ::ExecutionLocality::AnyNode);
    assert_eq!(runtime.os_support, vec![integ::OsKind::Macos, integ::OsKind::Linux]);
    // The books are files on the machine that keeps them: other machines
    // never name a path there.
    assert_eq!(runtime.proxy_allowed, None);
    assert!(beancount.permissions.network.is_empty(), "no network at all");
    assert_eq!(beancount.auth.flow, Some(integ::AuthFlow::None));
    assert_eq!(beancount.auth.test_args, strings(&["--version"]));
    // beancount's load cache would leave a hidden .main.beancount.picklecache
    // beside the books (and read one back): switched off.
    let overrides: Vec<(&str, &str)> = runtime.env_overrides.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(overrides, vec![("BEANCOUNT_DISABLE_LOAD_CACHE", "1")]);
    assert!(integ::check_env_override("BEANCOUNT_DISABLE_LOAD_CACHE", "1").is_ok());

    // `-o FILE` / `--output FILE` and the shell's `.output FILE` open the
    // file for writing (truncating it) before any query runs.
    for argv in [
        &["-o", "main.beancount", "main.beancount", "SELECT 1"][..],
        &["--output", "main.beancount", "main.beancount", "SELECT 1"],
        &["--output=main.beancount", "main.beancount", "SELECT 1"],
        &["-qo", "x.beancount", "main.beancount", "SELECT 1"],
        &["-fcsv", "-o", "x", "main.beancount"],
        &["--OUTPUT", "x", "main.beancount"],
        &["main.beancount", "--", "-o", "x"],
        &["main.beancount", ".output main.beancount"],
        &["main.beancount", ".OUTPUT", "main.beancount"],
        &["main.beancount", "  .output", "x"],
        &["main.beancount", ";.output", "x"],
    ] {
        assert!(refused(&beancount, argv), "{argv:?}");
    }
    // Linux's /proc files are written by running programs (another
    // process's environment): never read as a book, however the path is
    // spelled to reach them.
    for argv in [
        &["/proc/self/environ", ".errors"][..],
        &["/proc/1/environ", "SELECT 1"],
        &["//proc/self/environ", ".errors"],
        &["/./proc/self/environ", ".errors"],
        &["../../../../proc/self/environ", ".errors"],
        &["/home/me/books/../../../proc/self/environ", ".errors"],
        &["beancount:/proc/self/environ", ".errors"],
        &["-f", "csv", "/PROC/self/environ", "SELECT 1"],
    ] {
        assert!(refused(&beancount, argv), "{argv:?}");
    }
    // /dev/fd links to /proc/self/fd, so `/dev/fd/..` is /proc/self with no
    // `/proc/` in the word. bean-query's `csv:` source opens the path as
    // written (a book's is normalized first), so no spelling may pass.
    for argv in [
        &["csv:/dev/fd/../status", "SELECT * FROM status"][..],
        &["csv:/dev/fd/../environ", ".describe environ"],
        &["csv:/dev//fd/../environ", ".tables"],
        &["csv:/dev/./fd/../environ", ".tables"],
        &["csv:/dev/fd//../environ?name=e", ".describe e"],
        &["csv:/dev/fd/../../1/environ", ".tables"],
        &["csv:../../../../dev/fd/../environ", ".tables"],
        &["/dev/fd/../environ", ".errors"],
        &["beancount:/dev/fd/../environ", ".errors"],
        &["main.beancount", "CREATE TABLE x (a text) USING 'csv:/dev/fd/../environ'"],
        &["-f", "csv", "csv:/DEV/FD/../environ", ".tables"],
    ] {
        assert!(refused(&beancount, argv), "{argv:?}");
    }
    // bean-query's `urlparse` drops tabs and line breaks before it opens a
    // path, so one inside `/proc/` or `/fd/` hides neither.
    for dropped in ["\t", "\r", "\n"] {
        for book in ["/pr|oc/self/environ", "beancount:/pr|oc/self/environ", "csv:/dev/f|d/../status", "csv:/dev/|fd|/../environ"] {
            let book = book.replace('|', dropped);
            assert!(refused(&beancount, &[&book, ".errors"]), "{book:?}");
        }
        assert!(refused(&beancount, &["main.beancount", &format!(".out{dropped}put /tmp/x")]));
    }
    // Every everyday call runs.
    for argv in [
        &["--version"][..],
        &["main.beancount", ".errors"],
        &["-f", "csv", "main.beancount", "SELECT account, sum(position) AS balance GROUP BY account ORDER BY account"],
        &["-q", "-m", "main.beancount", "SELECT account, sum(position) GROUP BY account"],
        &["main.beancount", "BALANCES AT cost FROM CLOSE ON 2026-12-31 WHERE account ~ '^(Assets|Liabilities|Equity)'"],
        &["main.beancount", "SELECT account, sum(convert(position, 'EUR', date)) AS total WHERE account ~ '^(Income|Expenses)' AND year = 2026 GROUP BY account ORDER BY account"],
        &["main.beancount", "JOURNAL 'Assets:Bank:EUR'"],
        &["journals/2026-01.beancount", ".errors"],
        &["/home/me/dev/processes/books/main.beancount", ".errors"],
        &["/Users/me/proc-books/main.beancount", ".errors"],
        &["/Users/me/fd-2026/main.beancount", ".errors"],
        &["/home/me/dev/books/fd.beancount", ".errors"],
        &["main.beancount", "SELECT account,\n\tsum(position) AS balance\nWHERE account ~ '^Expenses:'\n\tAND year = 2026\nGROUP BY account\nORDER BY account"],
    ] {
        assert!(!refused(&beancount, argv), "{argv:?}");
        assert!(check_blocked_flags(&beancount, &strings(argv)).is_ok(), "{argv:?}");
    }
}
