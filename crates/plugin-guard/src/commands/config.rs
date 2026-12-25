//! What a repository's own config may say for a plugin's git to run in it.
//!
//! A repository's config can name programs git runs by itself, under any
//! driver's name, and each git release adds to them (`hook.<name>.command`,
//! `gc.recentObjectsHook`), so naming what to turn off cannot hold. It goes
//! the other way round: every key a repository's config holds is one known to
//! be only data ([`DATA`]), one whose program is put back to yours or to
//! git's own ([`Judged::Put`]), or the run is refused, saying which key.
//!
//! The same goes for each repository inside it ([`Look::nested`]): `status`,
//! `diff`, `add` and more start a git in a submodule, which reads that one's
//! config; and for whatever command, since a lazy fetch, an automatic `gc` or
//! `rerere` runs under many. A config that can't be listed, or that names a
//! key in no text, is refused, never taken for an empty one.
//!
//! Not run in a checkout of yours for a command that runs your hooks anyway
//! ([`super::GIT_HOOKED`]). This is a look before the run: a config changed
//! between the two is read as it then is.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::{GIT_COMMANDS, MERGE_STRATEGIES, finished, git_env};

/// The most a listing (a config's, an index's) may be, and the longest it
/// may take.
const LISTED_MOST: u64 = 512 * 1024 * 1024;
const LISTED_WAIT: Duration = Duration::from_secs(30);
/// The most of one config file read.
const CONFIG_MOST: u64 = 4 * 1024 * 1024;
/// The most repositories inside one that are looked at, and the most folders
/// of its `modules` they are looked for in.
const NESTED_MOST: usize = 2_000;
const MODULES_MOST: usize = 200_000;

/// Keys that are only data, lowercase, by section: how git prints, sorts,
/// packs and words things, who you are, where a remote is. `*` stands for a
/// subsection. A key that names a program, a file git writes, or code it
/// loads isn't here, nor one that isn't known. Nor `core.unsetenvvars`: Git
/// for Windows drops those variables for all it starts, `GIT_CONFIG_COUNT`
/// (what [`held`] says) with them.
const DATA: &[(&str, &str)] = &[
    ("add", "ignoreerrors ignore-errors"),
    ("am", "keepcr threeway messageid"),
    ("apply", "ignorewhitespace whitespace"),
    ("author", "name email"),
    ("blame", "blankboundary coloring date showemail showroot ignorerevsfile markunblamablelines markignoredlines"),
    ("branch", "autosetupmerge autosetuprebase sort"),
    ("branch.*", "remote pushremote merge mergeoptions rebase description vscode-merge-base github-pr-owner-number github-pr-base-branch gh-merge-base gk-merge-base gk-merge-target gk-last-accessed gk-last-modified base"),
    ("bundle", "version mode heuristic"),
    ("checkout", "defaultremote guess workers thresholdforparallelism"),
    ("clean", "requireforce"),
    ("clone", "defaultremotename rejectshallow filtersubmodules"),
    ("column", "ui branch clean status tag"),
    ("commit", "cleanup gpgsign status template verbose"),
    ("commitgraph", "generationversion maxnewfilters readchangedpaths changedpathsversion"),
    ("committer", "name email"),
    (
        "core",
        "repositoryformatversion filemode bare worktree logallrefupdates ignorecase precomposeunicode symlinks autocrlf eol safecrlf \
         checkroundtripencoding quotepath abbrev compression loosecompression packedgitwindowsize packedgitlimit deltabasecachelimit \
         bigfilethreshold excludesfile attributesfile commentchar commentstring whitespace fsync fsyncmethod fsyncobjectfiles preloadindex \
         untrackedcache checkstat trustctime splitindex createobject notesref commitgraph multipackindex sparsecheckout sparsecheckoutcone \
         protecthfs protectntfs longpaths fscache hidedotfiles restrictinheritedhandles usereplacerefs warnambiguousrefs \
         sharedrepository maxtreedepth filesreflocktimeout packedrefstimeout alternaterefsprefixes fsmonitorhookversion dirsync",
    ),
    ("credential", "username usehttppath interactive"),
    ("credential.*", "username usehttppath interactive"),
    ("describe", "gitdescribe"),
    (
        "diff",
        "algorithm autorefreshindex colormoved colormovedws context dirstat dstprefix ignoresubmodules indentheuristic interhunkcontext \
         mnemonicprefix noprefix orderfile relative renamelimit renames srcprefix statgraphwidth statnamewidth submodule suppressblankempty \
         tool guitool trustexitcode wordregex wserrorhighlight",
    ),
    ("diff.*", "algorithm binary cachetextconv funcname trustexitcode wordregex xfuncname"),
    ("extensions", "noop noop-v1 objectformat compatobjectformat partialclone preciousobjects refstorage relativeworktrees worktreeconfig"),
    ("feature", "experimental manyfiles"),
    (
        "fetch",
        "all fsckobjects negotiationalgorithm output parallel prune prunetags recursesubmodules showforcedupdates unpacklimit writecommitgraph",
    ),
    ("format", "attach coverfromdescription coverletter encodeemailheaders forceinbodyfrom from headers mboxrd nooutput noprefix notes numbered pretty signature signoff subjectprefix suffix thread to cc useautobase filenamemaxlength"),
    (
        "gc",
        "aggressivedepth aggressivewindow auto autodetach autopacklimit bigpackthreshold cruftpacks logexpiry maxcruftsize packrefs pruneexpire \
         reflogexpire reflogexpireunreachable rerereresolved rerereunresolved worktreepruneexpire writecommitgraph repackfilter",
    ),
    ("gc.*", "reflogexpire reflogexpireunreachable"),
    ("gpg", "format mintrustlevel"),
    ("gpg.*", "allowedsignersfile revocationfile"),
    ("grep", "column extendedregexp fallbacktonoindex fullname linenumber patterntype threads"),
    (
        "http",
        "delegation emptyauth extraheader followredirects lowspeedlimit lowspeedtime maxrequests maxretries maxretrytime minsessions noepsv \
         postbuffer proactiveauth proxy proxyauthmethod retryafter schannelcheckrevoke schannelusesslcainfo sslbackend sslcainfo sslcapath \
         sslciphersuites ssltry sslverify sslversion useragent version",
    ),
    ("http.*", "delegation emptyauth extraheader followredirects lowspeedlimit lowspeedtime proxy proxyauthmethod sslcainfo sslcapath sslverify sslversion useragent version"),
    ("i18n", "commitencoding logoutputencoding"),
    // (What it brings in is listed with the rest.)
    ("include", "path"),
    ("index", "recordendofindexentries recordoffsettable skiphash sparse threads version"),
    ("init", "defaultbranch defaultobjectformat defaultrefformat"),
    ("interactive", "singlekey"),
    ("log", "abbrevcommit date decorate diffmerges excludedecoration follow graphcolors initialdecorationset mailmap showroot showsignature"),
    ("mailinfo", "scissors"),
    ("mailmap", "blob file"),
    ("maintenance", "auto autodetach strategy"),
    ("maintenance.*", "auto enabled schedule"),
    (
        "merge",
        "autostash branchdesc conflictstyle defaulttoupstream directoryrenames ff guitool log renamelimit renames renormalize stat \
         suppressdest tool verbosity verifysignatures",
    ),
    ("merge.*", "name recursive"),
    ("notes", "displayref mergestrategy rewritemode rewriteref"),
    ("notes.*", "mergestrategy"),
    (
        "pack",
        "allowpackreuse compression deltacachelimit deltacachesize depth indexversion island islandcore packsizelimit preferbitmaptips readreverseindex \
         threads usebitmapboundarytraversal usebitmaps usesparse window windowmemory writebitmaphashcache writebitmaplookuptable writereverseindex",
    ),
    ("protocol", "version"),
    ("protocol.file", "allow"),
    ("protocol.git", "allow"),
    ("protocol.http", "allow"),
    ("protocol.https", "allow"),
    ("protocol.ssh", "allow"),
    ("pull", "ff octopus rebase twohead"),
    ("push", "autosetupremote default followtags gpgsign negotiate pushoption recursesubmodules useforceifincludes usebitmaps"),
    ("rebase", "abbreviatecommands autosquash autostash backend forkpoint maxlabellength missingcommitscheck rebasemerges reschedulefailedexec stat updaterefs"),
    ("receive", "advertiseatomic advertisepushoptions autogc denycurrentbranch denydeletecurrent denydeletes denynonfastforwards fsckobjects shallowupdate unpacklimit updateserverinfo"),
    ("remote", "pushdefault"),
    (
        "remote.*",
        "fetch followremotehead gh-resolved github-pr-remote glab-resolved lfspushurl lfsurl mirror partialclonefilter promisor proxy proxyauthmethod prune prunetags push pushurl serveroption \
         skipdefaultupdate skipfetchall tagopt url",
    ),
    ("repack", "cruftdepth cruftthreads cruftwindow cruftwindowmemory midxmustcontaincruft packkeptobjects updateserverinfo usedeltabaseoffset usedeltaislands writebitmaps"),
    ("rerere", "autoupdate enabled"),
    ("revert", "reference"),
    ("sequence", ""),
    ("showbranch", "default"),
    ("sparse", "expectfilesoutsideofpatterns"),
    ("splitindex", "maxpercentchange sharedindexexpire"),
    ("ssh", "variant"),
    ("stash", "showincludeuntracked showpatch showstat"),
    ("status", "aheadbehind branch displaycommentprefix relativepaths renamelimit renames short showstash showuntrackedfiles submodulesummary"),
    ("submodule", "active alternateerrorstrategy alternatelocation fetchjobs propagatebranches recurse"),
    ("submodule.*", "active branch fetchrecursesubmodules ignore url"),
    ("tag", "forcesignannotated gpgsign sort"),
    ("trailer", "ifexists ifmissing separators where"),
    ("trailer.*", "ifexists ifmissing key where"),
    ("transfer", "advertisesid credentialsinurl fsckobjects hiderefs unpacklimit"),
    ("url.*", "insteadof pushinsteadof"),
    ("user", "email name signingkey useconfigonly"),
    ("versionsort", "suffix prereleasesuffix"),
    ("worktree", "guessremote userelativepaths"),
    // Git LFS: where its server is. (Its `customtransfer` and `extension`
    // name programs.)
    ("lfs", "url pushurl repositoryformatversion locksverify fetchinclude fetchexclude fetchrecentrefsdays allowincompletepush concurrenttransfers skipdownloaderrors"),
    ("lfs.*", "access locksverify"),
    ("lfs.transfer", "batchsize enablehrefrewrite maxretries maxretrydelay maxverifies"),
];

/// Sections whose keys are all data.
const DATA_SECTIONS: &[&str] = &["advice", "color", "fsck", "pretty"];

/// Sections of other tools', which git and gh read nothing of. (A `git-<x>`
/// of its own might: refused there.)
const OTHERS: &[&str] = &[
    "bash", "bugtraq", "gerrit", "git-town", "git-town-branch", "gitbutler", "gitflow", "github", "gitk", "gitreview", "gui", "magit", "oh-my-zsh",
    "sourcetree", "svn", "svn-remote", "tgit",
];

/// Sections that name programs only commands no plugin runs would start
/// (`git difftool`, `git help`: not even as `git <command> --help`).
const NOT_RUN: &[&str] = &["browser", "difftool", "guitool", "man", "mergetool"];

/// One entry of a git config, as `git config --list` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    /// From your own config (`~/.gitconfig` and what it includes), not a
    /// repository's.
    pub yours: bool,
    /// Its section and variable in lowercase, its subsection as written.
    pub key: String,
    pub value: String,
}

impl Entry {
    /// `filter.lfs.clean` as `("filter", Some("lfs"), "clean")`,
    /// `core.askpass` as `("core", None, "askpass")`.
    fn parts(&self) -> (&str, Option<&str>, &str) {
        let (section, rest) = self.key.split_once('.').unwrap_or((&self.key, ""));
        match rest.rsplit_once('.') {
            Some((subsection, name)) => (section, Some(subsection), name),
            None => (section, None, rest),
        }
    }
}

/// What a run is, for its repository's config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    /// In a checkout of yours: its filters stay (a file added without its
    /// filter, Git LFS's set up there alone, would be committed as something
    /// else).
    pub yours: bool,
    /// A program of its own that starts git (`git-lfs`, `scalar`), and may
    /// read any key.
    pub tool: bool,
    /// It may push.
    pub pushes: bool,
}

/// What a key of a repository's config is.
#[derive(Debug, PartialEq, Eq)]
enum Judged {
    Data,
    /// Names a program: yours is put over it, else this.
    Put(&'static str),
    Refused,
}

fn judged(entry: &Entry, run: Run) -> Judged {
    let (section, subsection, name) = entry.parts();
    match (section, subsection, name) {
        // git hands a remote's name on to another git (`fetch --all`, a
        // partial clone's fetch, a submodule's), which takes one that starts
        // with `-` for an option: `--upload-pack=<program>`.
        ("remote", Some(remote), _) if remote.starts_with('-') => Judged::Refused,
        ("branch", Some(_), "remote" | "pushremote" | "merge")
        | ("remote", None, "pushdefault")
        | ("remote", Some(_), "fetch" | "push")
        | ("extensions", None, "partialclone")
        | ("checkout", None, "defaultremote")
        | ("clone", None, "defaultremotename")
            if entry.value.starts_with('-') =>
        {
            Judged::Refused
        }
        // Each names a program, `git-merge-<strategy>`: a path, with a `/` in
        // it. (Refused, not put back: a rebase and a cherry-pick keep the
        // first they read.)
        ("pull", None, "twohead" | "octopus") if !entry.value.split_ascii_whitespace().all(|one| MERGE_STRATEGIES.contains(&one)) => Judged::Refused,
        // `git_env` puts these back for every run, and `GIT_PAGER`,
        // `GIT_EDITOR` and `GIT_SEQUENCE_EDITOR` go before the rest.
        ("core", None, "fsmonitor" | "hookspath" | "pager" | "editor") | ("sequence", None, "editor") | ("protocol", Some("ext"), "allow") => Judged::Data,
        ("pager", _, _) => Judged::Data,
        ("core", None, "sshcommand") => Judged::Put("ssh"),
        ("core", None, "askpass") => Judged::Put(""),
        // (Cleared whole, then yours again: see `held`.)
        ("credential", _, "helper") => Judged::Data,
        ("filter", Some(_), "clean" | "smudge" | "process" | "required") if run.yours => Judged::Data,
        ("filter", Some(_), "clean" | "smudge" | "process") => Judged::Put(""),
        ("filter", Some(_), "required") => Judged::Put("false"),
        // Kept from a diff by `diff_options`, where git takes those; with no
        // program to run, any other command's diff fails instead.
        ("diff", None, "external") | ("diff", Some(_), "command" | "textconv") => Judged::Put(""),
        ("interactive", None, "difffilter") => Judged::Put("cat"),
        // Written into the list a rebase works through, where a line of its
        // own (`%n`) could be an `exec`.
        ("rebase", None, "instructionformat") => Judged::Put("%s"),
        // git lets one stand in for a command of its own that it means to
        // drop (`whatchanged`, in 2.56).
        ("alias", name, own) if GIT_COMMANDS.iter().any(|command| command.eq_ignore_ascii_case(name.unwrap_or(own))) => Judged::Refused,
        // Any other is none (an empty one stops git): a program git starts by
        // a name that isn't there (`git merge-<strategy>`) could be one.
        ("alias", _, _) if !run.tool => Judged::Put(""),
        // A merge that needs it is left as a conflict.
        ("merge", Some(_), "driver") => Judged::Put("false"),
        ("gpg", None | Some("openpgp"), "program") => Judged::Put("gpg"),
        ("gpg", Some("x509"), "program") => Judged::Put("gpgsm"),
        ("gpg", Some("ssh"), "program") => Judged::Put("ssh-keygen"),
        ("gpg", Some("ssh"), "defaultkeycommand") => Judged::Put(""),
        ("submodule", Some(_), "update") if matches!(entry.value.as_str(), "checkout" | "rebase" | "merge" | "none") => Judged::Data,
        _ if DATA_SECTIONS.contains(&section) => Judged::Data,
        _ if !run.tool && (OTHERS.contains(&section) || NOT_RUN.contains(&section)) => Judged::Data,
        _ => {
            let known = |of: &str| DATA.iter().any(|(at, names)| *at == of && names.split_ascii_whitespace().any(|known| known == name));
            let is = match subsection {
                None => known(section),
                Some(subsection) => known(&format!("{section}.*")) || known(&format!("{section}.{subsection}")),
            };
            if is { Judged::Data } else { Judged::Refused }
        }
    }
}

/// Config that puts each program a repository's own config (`entries`) names
/// back to yours, or to git's own when you name none: set over every file.
/// Your own credential helpers are kept, in their order, and a repository's
/// dropped. `Err`: it holds a key that isn't known to be only data.
pub(super) fn held(entries: &[Entry], run: Run) -> Result<Vec<(String, String)>, String> {
    let yours = |key: &str| entries.iter().rev().find(|e| e.yours && e.key == key).map(|e| e.value.clone());
    // (`GIT_SSH`, which `core.sshCommand` goes before, is yours too.)
    let ssh = || std::env::var("GIT_SSH").ok().filter(|ssh| !ssh.is_empty()).map(|ssh| format!("'{}'", ssh.replace('\'', "'\\''")));
    let mut out = vec![
        ("core.sshcommand".to_owned(), yours("core.sshcommand").or_else(ssh).unwrap_or_else(|| "ssh".into())),
        ("core.askpass".to_owned(), yours("core.askpass").unwrap_or_default()),
        // (An empty helper clears every one before it.)
        ("credential.helper".to_owned(), String::new()),
    ];
    out.extend(entries.iter().filter(|e| e.yours && matches!(e.parts(), ("credential", _, "helper"))).map(|e| (e.key.clone(), e.value.clone())));
    for e in entries.iter().filter(|e| !e.yours) {
        match judged(e, run) {
            Judged::Data => {}
            Judged::Put(instead) => {
                if !out.iter().any(|(key, _)| *key == e.key) {
                    out.push((e.key.clone(), yours(&e.key).unwrap_or_else(|| instead.to_owned())));
                }
            }
            Judged::Refused => {
                return Err(format!(
                    "Zeron doesn't run git that way: the repository's own config sets {}, which could name a program for git to run (or isn't a key Zeron knows)",
                    e.key
                ));
            }
        }
    }
    if !run.yours {
        // Nothing done in a submodule that wasn't asked for by name.
        out.extend([("submodule.recurse", "false"), ("diff.ignoresubmodules", "dirty"), ("diff.submodule", "short")].map(|(k, v)| (k.to_owned(), v.to_owned())));
        // A push to a folder here runs that repository's hooks, which none
        // of this reaches.
        if run.pushes {
            out.push(("protocol.file.allow".into(), "never".into()));
        }
    }
    Ok(out)
}

/// Whether a repository's config names an external diff or a text converter
/// ([`super::diff_options`] then keep a run's diffs from it).
pub(super) fn names_a_diff(entries: &[Entry]) -> bool {
    entries.iter().filter(|e| !e.yours).any(|e| matches!(e.parts(), ("diff", None, "external") | ("diff", Some(_), "command" | "textconv")))
}

fn refused(why: impl std::fmt::Display) -> String {
    format!("Zeron doesn't run git there: {why}")
}

/// A path as git prints it.
#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}
#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// A look at the repository a run is for, before it: by the git it runs, its
/// options before its command, its folder and its own variables.
pub(super) struct Look<'a> {
    pub git: &'a Path,
    pub path: &'a str,
    pub before: &'a [String],
    pub cwd: Option<&'a Path>,
    pub env: &'a [(String, String)],
    /// Its options name its work tree (`--work-tree`), over any config's.
    pub work_tree: bool,
}

impl Look<'_> {
    /// Every entry git would read there, and each repository's inside it;
    /// `all`: also those not in its index, for a run that may bring one in.
    pub fn entries(&self, all: bool) -> Result<Vec<Entry>, String> {
        let mut out = self.listed()?;
        let (_, said, _) = self.asked(&["rev-parse", "--absolute-git-dir", "--show-toplevel"])?;
        let mut lines = said.split(|b| *b == b'\n').map(|line| line.strip_suffix(b"\r").unwrap_or(line)).filter(|line| !line.is_empty()).map(path_of);
        let Some(git_dir) = lines.next() else {
            // Not in a repository. (One git can't make out, whose config it
            // still read, is no place to run it.)
            return if out.iter().all(|e| e.yours) { Ok(out) } else { Err(refused("its repository can't be made out")) };
        };
        // (None in a bare one, or in its `.git`.)
        let top = lines.next();
        if out.iter().any(|e| !e.yours && e.key == "core.worktree") && !self.work_tree {
            self.held_to_its_folder(&git_dir, top.as_deref())?;
        }
        // (One that includes others by itself: they are named from where it is.)
        let (configs, including) = self.nested(&git_dir, top.as_deref(), all)?;
        let whole = (!configs.is_empty()).then_some((PathBuf::from("-"), Some(configs)));
        for (file, text) in whole.into_iter().chain(including.into_iter().map(|file| (file, None))) {
            let mut command = self.command(&["config", "--null", "--list", "--includes", "-f"]);
            command.arg(&file).current_dir(&git_dir);
            let (status, listed, _) = finished(command, text, LISTED_WAIT, LISTED_MOST).map_err(refused)?;
            if status != 0 {
                return Err(refused("the config of a repository inside it can't be read"));
            }
            for text in listed.split(|b| *b == 0).filter(|text| !text.is_empty()) {
                out.push(entry(false, text)?);
            }
        }
        Ok(out)
    }

    /// `core.worktree` leads only to the folder whose `.git` this is: a
    /// submodule's own, never another folder for git to write.
    fn held_to_its_folder(&self, git_dir: &Path, top: Option<&Path>) -> Result<(), String> {
        let Some(top) = top else { return Ok(()) };
        let same = |a: &Path, b: &Path| matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b);
        match git_dir_of(top)? {
            Some(of) if same(&of, git_dir) => Ok(()),
            _ => Err(refused(format_args!("its core.worktree leads to {}, which isn't its folder", top.display()))),
        }
    }

    /// git as every look runs it: hardened, and fetching nothing.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.git);
        command.args(args).env("PATH", self.path).envs(git_env(false, &[])).env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0");
        command
    }

    /// What it answers, run where the run is to be.
    fn asked(&self, args: &[&str]) -> Result<(i32, Vec<u8>, Vec<u8>), String> {
        let all: Vec<&str> = self.before.iter().map(String::as_str).chain(args.iter().copied()).collect();
        let mut command = self.command(&all);
        command.envs(self.env.iter().map(|(k, v)| (k, v)));
        if let Some(cwd) = self.cwd {
            command.current_dir(cwd);
        }
        finished(command, None, LISTED_WAIT, LISTED_MOST).map_err(refused)
    }

    /// The config git reads there, file by file, in its order. Listing runs
    /// nothing.
    fn listed(&self) -> Result<Vec<Entry>, String> {
        let list = ["--includes", "--null", "--list"];
        let ask = |which: &str| {
            let args: Vec<&str> = ["config", which].into_iter().chain(list).collect();
            self.asked(&args)
        };
        let (status, text, why) = ask("--show-scope")?;
        let failed = |why: &[u8]| Err(refused(format_args!("its config can't be read: {}", String::from_utf8_lossy(why).trim())));
        let mut out = Vec::new();
        if status == 0 {
            let mut parts = text.split(|b| *b == 0);
            while let (Some(scope), Some(text)) = (parts.next(), parts.next()) {
                // (`command`: the environment git itself was started with.)
                out.push(entry(matches!(scope, b"global" | b"system" | b"command"), text)?);
            }
            return Ok(out);
        }
        // (An option git doesn't know: it says scopes from 2.26.)
        if status != 129 {
            return failed(&why);
        }
        let texts = |listed: &[u8]| listed.split(|b| *b == 0).filter(|text| !text.is_empty()).map(<[u8]>::to_vec).collect::<Vec<_>>();
        // (It fails too when you have none.)
        let (_, text, _) = ask("--global")?;
        for text in texts(&text) {
            out.push(entry(true, &text)?);
        }
        if self.asked(&["rev-parse", "--absolute-git-dir"])?.0 == 0 {
            for which in ["--local", "--worktree"] {
                let (status, text, why) = ask(which)?;
                match status {
                    0 => {
                        for text in texts(&text) {
                            out.push(entry(false, &text)?);
                        }
                    }
                    129 if which == "--worktree" => {}
                    _ => return failed(&why),
                }
            }
        }
        Ok(out)
    }

    /// The config files of every repository inside the one at `git_dir`
    /// (checked out in `top`), one after another: the submodules in its index
    /// or kept in its `modules`, those inside them, one in a folder that has
    /// files of its index (another commit may have a submodule there), and
    /// with `all` any repository in its folder. And its other worktrees' own.
    /// Then those files that include others.
    fn nested(&self, git_dir: &Path, top: Option<&Path>, all: bool) -> Result<(Vec<u8>, Vec<PathBuf>), String> {
        let mut out = Vec::new();
        let mut including = Vec::new();
        let mut seen: HashSet<(PathBuf, bool)> = HashSet::new();
        let mut read: HashSet<PathBuf> = HashSet::new();
        let mut walked: HashSet<PathBuf> = HashSet::new();
        let real = |path: &Path| std::fs::canonicalize(path).map_err(|e| refused(format_args!("{}: {e}", path.display())));
        let root = real(git_dir)?;
        // The run's own are listed already, as git reads them.
        read.insert(real(&common_of(&root)?)?.join("config"));
        read.insert(root.join("config.worktree"));
        let mut todo = vec![(root.clone(), top.map(Path::to_path_buf))];
        while let Some((git_dir, top)) = todo.pop() {
            if !seen.insert((git_dir.clone(), top.is_some())) {
                continue;
            }
            if seen.len() > NESTED_MOST {
                return Err(refused(format_args!("it holds more than {NESTED_MOST} repositories")));
            }
            let common = common_of(&git_dir)?;
            let common = match std::fs::canonicalize(&common) {
                Ok(common) => common,
                // (What is left of a worktree whose repository moved: none to
                // git either.)
                Err(e) if gone(&e) && git_dir != root => continue,
                Err(e) => return Err(refused(format_args!("{}: {e}", common.display()))),
            };
            for dir in [&git_dir, &common] {
                for file in ["config", "config.worktree"].map(|name| dir.join(name)) {
                    if read.insert(file.clone()) {
                        add_config(file, &mut out, &mut including)?;
                    }
                }
                let mut kept = Vec::new();
                modules(&dir.join("modules"), &mut walked, &mut kept)?;
                worktrees(&dir.join("worktrees"), &mut kept)?;
                for found in kept {
                    todo.push((real(&found)?, None));
                }
            }
            let Some(top) = top else { continue };
            let list = |args: &[&str]| {
                let mut command = self.command(args);
                command.current_dir(&top).env("GIT_DIR", &git_dir).env("GIT_WORK_TREE", &top);
                // (Another index of the run's own.)
                if git_dir == root {
                    command.envs(self.env.iter().filter(|(k, _)| k == "GIT_INDEX_FILE").map(|(k, v)| (k, v)));
                }
                match finished(command, None, LISTED_WAIT, LISTED_MOST) {
                    Ok((0, listed, _)) => Ok(listed),
                    Ok((_, _, why)) => Err(refused(format_args!("the files of {} can't be listed: {}", top.display(), String::from_utf8_lossy(&why).trim()))),
                    Err(why) => Err(refused(why)),
                }
            };
            let listed = list(&["ls-files", "--stage", "-z"])?;
            let mut inside: BTreeSet<&[u8]> = BTreeSet::new();
            for line in listed.split(|b| *b == 0) {
                let Some(tab) = line.iter().position(|b| *b == b'\t') else { continue };
                let mut path = &line[tab + 1..];
                // (A link may lead to one.)
                if line.starts_with(b"160000 ") || line.starts_with(b"120000 ") {
                    inside.insert(path);
                }
                while let Some(slash) = path.iter().rposition(|b| *b == b'/') {
                    path = &path[..slash];
                    if !inside.insert(path) {
                        break;
                    }
                }
            }
            let mut inside: Vec<PathBuf> = inside.into_iter().map(|path| top.join(path_of(path))).collect();
            if all && git_dir == root {
                repositories(&top, &mut inside)?;
            }
            for folder in inside {
                if let Some(git_dir) = git_dir_of(&folder)? {
                    todo.push((real(&git_dir)?, Some(folder)));
                }
            }
        }
        Ok((out, including))
    }
}

/// One entry of a listing: `key\nvalue`, or a key alone (true).
fn entry(yours: bool, text: &[u8]) -> Result<Entry, String> {
    let (key, value) = match text.iter().position(|b| *b == b'\n') {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => (text, &b"true"[..]),
    };
    // One named otherwise couldn't be put back by its name.
    let key = match std::str::from_utf8(key) {
        Ok(key) => key.to_owned(),
        Err(_) if yours => String::from_utf8_lossy(key).into_owned(),
        Err(_) => return Err(refused(format_args!("its config has a key that isn't text ({})", String::from_utf8_lossy(key)))),
    };
    Ok(Entry { yours, key, value: String::from_utf8_lossy(value).into_owned() })
}

/// Whether nothing is there, or why that can't be told.
fn gone(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory)
}

/// A plain file's bytes, up to `most`; none when it isn't there.
fn small(path: &Path, most: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let failed = |why: &dyn std::fmt::Display| Err(refused(format_args!("{}: {why}", path.display())));
    match std::fs::metadata(path) {
        // (A pipe would never end.)
        Ok(meta) if !meta.is_file() => return failed(&"not a file"),
        Ok(_) => {}
        Err(e) if gone(&e) => return Ok(None),
        Err(e) => return failed(&e),
    }
    let mut bytes = Vec::new();
    match std::fs::File::open(path).and_then(|file| file.take(most + 1).read_to_end(&mut bytes)) {
        Ok(_) if bytes.len() as u64 > most => failed(&"too large"),
        Ok(_) => Ok(Some(bytes)),
        Err(e) => failed(&e),
    }
}

/// Adds the config at `file` to `out`, so that what one leaves open can't
/// swallow the next: a line that goes on (`\`) ends at the empty one. One
/// that may include others goes to `including`, to be read where it is.
fn add_config(file: PathBuf, out: &mut Vec<u8>, including: &mut Vec<PathBuf>) -> Result<(), String> {
    if let Some(bytes) = small(&file, CONFIG_MOST)? {
        if bytes.windows(7).any(|word| word.eq_ignore_ascii_case(b"include")) {
            including.push(file);
            return Ok(());
        }
        out.extend_from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes));
        out.extend_from_slice(b"\n\n");
    }
    Ok(())
}

/// The path one of git's small files names, from `base`.
fn named(bytes: &[u8], base: &Path) -> PathBuf {
    let end = bytes.iter().rposition(|b| !matches!(b, b'\n' | b'\r')).map_or(0, |at| at + 1);
    base.join(path_of(&bytes[..end]))
}

/// The git folder of the repository checked out in `folder`, if one is.
fn git_dir_of(folder: &Path) -> Result<Option<PathBuf>, String> {
    let at = folder.join(".git");
    match std::fs::metadata(&at) {
        Ok(meta) if meta.is_dir() => Ok(Some(at)),
        Ok(_) => {
            let bytes = small(&at, 64 << 10)?.unwrap_or_default();
            let Some(path) = bytes.strip_prefix(b"gitdir: ") else { return Ok(None) };
            // (One whose repository is gone is none to git either.)
            Ok(Some(named(path, folder)).filter(|dir| dir.is_dir()))
        }
        Err(e) if gone(&e) => Ok(None),
        Err(e) => Err(refused(format_args!("{}: {e}", at.display()))),
    }
}

/// Where a git folder's config is: itself, or for a linked worktree's the
/// repository's.
fn common_of(git_dir: &Path) -> Result<PathBuf, String> {
    Ok(small(&git_dir.join("commondir"), 64 << 10)?.map_or_else(|| git_dir.to_path_buf(), |bytes| named(&bytes, git_dir)))
}

/// Whether git takes `dir` for a git folder: by what is in it, as git looks.
/// (`refs/remotes/origin` has a `HEAD` too.)
fn is_git_dir(dir: &Path) -> bool {
    let has = |name: &str| dir.join(name).symlink_metadata().is_ok();
    has("HEAD") && (has("commondir") || (has("objects") && has("refs")))
}

/// The git folders in a `modules` folder, by their names. One may be in
/// another's (`a/b` beside, or inside, `a`), so every folder is looked in,
/// once (`walked`).
fn modules(dir: &Path, walked: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let failed = |dir: &Path, e: std::io::Error| refused(format_args!("{}: {e}", dir.display()));
    // (Each by where it really is, so that no link leads round.)
    let mut todo = match std::fs::canonicalize(dir) {
        Ok(real) => vec![real],
        Err(e) if gone(&e) => return Ok(()),
        Err(e) => return Err(failed(dir, e)),
    };
    while let Some(dir) = todo.pop() {
        if !walked.insert(dir.clone()) {
            continue;
        }
        if walked.len() > MODULES_MOST {
            return Err(refused(format_args!("{} holds more than {MODULES_MOST} folders", dir.display())));
        }
        for entry in std::fs::read_dir(&dir).map_err(|e| failed(&dir, e))? {
            let entry = entry.map_err(|e| failed(&dir, e))?;
            let kind = entry.file_type().map_err(|e| failed(&dir, e))?;
            if kind.is_dir() {
                todo.push(entry.path());
            } else if kind.is_symlink()
                && let Ok(real) = std::fs::canonicalize(entry.path())
                && real.is_dir()
            {
                todo.push(real);
            }
        }
        if is_git_dir(&dir) {
            out.push(dir);
        }
    }
    Ok(())
}

/// The git folders of a repository's linked worktrees, whose own config
/// (`config.worktree`) a command run elsewhere reads as it works on them
/// (`worktree remove`).
fn worktrees(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let failed = |e: std::io::Error| refused(format_args!("{}: {e}", dir.display()));
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if gone(&e) => return Ok(()),
        Err(e) => return Err(failed(e)),
    };
    for entry in entries {
        let path = entry.map_err(failed)?.path();
        if path.is_dir() {
            out.push(path);
        }
    }
    Ok(())
}

/// The folders under `top` with a `.git` in them, whatever git would say of
/// them: a repository with no commit yet is none in its listings.
fn repositories(top: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    use std::io::ErrorKind::PermissionDenied;
    let until = Instant::now() + LISTED_WAIT;
    let mut todo = vec![top.to_path_buf()];
    while let Some(dir) = todo.pop() {
        if Instant::now() > until {
            return Err(refused(format_args!("{} takes too long to look through", top.display())));
        }
        match std::fs::metadata(dir.join(".git")) {
            Err(e) if gone(&e) => {}
            // (Nor could git go in.)
            Err(e) if e.kind() == PermissionDenied => continue,
            _ if dir != top => out.push(dir.clone()),
            _ => {}
        }
        let failed = |e: std::io::Error| refused(format_args!("{}: {e}", dir.display()));
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(failed(e)),
        };
        for entry in entries {
            let entry = entry.map_err(failed)?;
            let kind = entry.file_type().map_err(failed)?;
            if kind.is_dir() && !entry.file_name().eq_ignore_ascii_case(".git") {
                todo.push(entry.path());
            } else if kind.is_symlink() && entry.path().join(".git").metadata().is_ok() {
                // One a link leads to, itself alone.
                out.push(entry.path());
            }
        }
    }
    Ok(())
}
