//! The programs a release is checked and published with: `gh`, `curl` and
//! `pill-release`, each run with its arguments as they are (no shell), for
//! no longer than it is given, and with the absolute folders on `PATH` alone
//! ([`pill_release::programs`]).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pill_release::programs;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

/// How much of what a program said is shown when it fails.
const TAIL: usize = 1500;
/// What a line of `pill-release --progress` starts with, on stderr.
const PROGRESS: &str = "PILL_PROGRESS ";
/// The most of what a program says that is held at once ([`run_streaming`]):
/// a longer line is taken in parts.
const HELD: usize = 64 * 1024;

pub struct Ran {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

fn name_of(program: &Path) -> String {
    program.file_name().unwrap_or(program.as_os_str()).to_string_lossy().into_owned()
}

/// Where `program` runs from: the path it names, from the folder the console
/// was started in, else the first of its name in the absolute folders on
/// `PATH`. Always absolute: each is run in a folder a release is downloaded
/// to, where any other would be looked for among its files.
pub fn find(program: &Path) -> Result<PathBuf, String> {
    let found = programs::find(program)?;
    std::path::absolute(&found).map_err(|err| format!("{}: {err}", found.display()))
}

/// Starts a program. Dropped before its end (its release is started again,
/// or the console stops), it is killed.
fn start(program: &Path, args: &[&str], stdin: Stdio, dir: &Path) -> Result<tokio::process::Child, String> {
    tokio::process::Command::from(programs::command(program))
        .args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| format!("{}: {err}", name_of(program)))
}

/// `work`, which `program` does, for no longer than `limit`.
async fn within<T>(program: &Path, limit: Duration, work: impl Future<Output = std::io::Result<T>>) -> Result<T, String> {
    let name = name_of(program);
    tokio::time::timeout(limit, work).await.map_err(|_| format!("{name} took longer than {} s and was stopped", limit.as_secs()))?.map_err(|err| format!("{name}: {err}"))
}

/// Runs a program to its end.
pub async fn run_any(program: &Path, args: &[&str], dir: &Path, limit: Duration) -> Result<Ran, String> {
    exec(program, args, None, dir, limit).await
}

/// [`run_any`], with `stdin` for the program to read: what no other program
/// of this machine may see, as it could an argument.
pub async fn run_any_with_stdin(program: &Path, args: &[&str], stdin: &[u8], dir: &Path, limit: Duration) -> Result<Ran, String> {
    exec(program, args, Some(stdin), dir, limit).await
}

async fn exec(program: &Path, args: &[&str], stdin: Option<&[u8]>, dir: &Path, limit: Duration) -> Result<Ran, String> {
    let mut child = start(program, args, if stdin.is_some() { Stdio::piped() } else { Stdio::null() }, dir)?;
    let pipe = child.stdin.take();
    let feed = async {
        if let (Some(mut pipe), Some(bytes)) = (pipe, stdin) {
            // One that ends without reading it all says why itself.
            let _ = pipe.write_all(bytes).await;
        }
    };
    let ran = async { tokio::join!(feed, child.wait_with_output()).1 };
    let out = within(program, limit, ran).await?;
    Ok(Ran { code: out.status.code(), stdout: out.stdout, stderr: String::from_utf8_lossy(&out.stderr).into_owned() })
}

/// [`run_any`] for a program that must exit 0: its stdout.
pub async fn run(program: &Path, args: &[&str], dir: &Path, limit: Duration) -> Result<Vec<u8>, String> {
    stdout_of(program, args, run_any(program, args, dir, limit).await?)
}

/// [`run`] for a `pill-release … --progress`: each line of progress goes to
/// `said` as it is written, and is no part of what the program is said to
/// have failed with. Its stdout is read and let go.
pub async fn run_streaming(program: &Path, args: &[&str], dir: &Path, limit: Duration, mut said: impl FnMut(&str)) -> Result<(), String> {
    let mut child = start(program, args, Stdio::null(), dir)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let work = async {
        // Both at once: a program with one pipe full waits for it to be read,
        // and would never end the other.
        let read_out = async {
            if let Some(mut out) = out {
                tokio::io::copy(&mut out, &mut tokio::io::sink()).await?;
            }
            Ok::<_, std::io::Error>(())
        };
        let read_err = async {
            let (mut stderr, mut line) = (String::new(), Vec::new());
            if let Some(err) = err {
                let mut err = BufReader::new(err);
                while (&mut err).take(HELD as u64).read_until(b'\n', &mut line).await? > 0 {
                    let text = String::from_utf8_lossy(&line);
                    // Only what is an event: an error may hold the word.
                    let event = text.split_once(PROGRESS).filter(|(_, event)| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(event).is_ok());
                    match event {
                        // After what another program left with no end to its line.
                        Some((before, event)) => {
                            stderr.push_str(before);
                            said(event.trim_end());
                        }
                        None => stderr.push_str(&text),
                    }
                    line.clear();
                    if stderr.len() > 2 * HELD {
                        let from = (stderr.len() - HELD..).find(|at| stderr.is_char_boundary(*at)).unwrap_or(0);
                        stderr.drain(..from);
                    }
                }
            }
            Ok(stderr)
        };
        let ((), stderr) = tokio::try_join!(read_out, read_err)?;
        Ok(Ran { code: child.wait().await?.code(), stdout: Vec::new(), stderr })
    };
    stdout_of(program, args, within(program, limit, work).await?).map(|_| ())
}

fn stdout_of(program: &Path, args: &[&str], ran: Ran) -> Result<Vec<u8>, String> {
    if ran.code == Some(0) {
        return Ok(ran.stdout);
    }
    let what: Vec<&str> = args.iter().take(2).copied().collect();
    Err(format!("{} {} failed: {}", name_of(program), what.join(" "), tail(&ran.stderr)))
}

pub(crate) fn tail(text: &str) -> &str {
    let text = text.trim();
    let mut from = text.len().saturating_sub(TAIL);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    &text[from..]
}

/// A folder of a release's own, for this user alone (0700), removed with it.
pub struct WorkDir {
    path: PathBuf,
    kept: bool,
}

impl WorkDir {
    /// Makes a new folder under `base`: never one that is there already.
    pub fn new(base: &Path, name: &str) -> Result<WorkDir, String> {
        let path = base.join(name);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(WorkDir { path, kept: false })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Leaves the folder where it is, and says where.
    pub fn keep(&mut self) -> PathBuf {
        self.kept = true;
        self.path.clone()
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    async fn sh(script: &str, limit: Duration) -> (Result<(), String>, Vec<String>) {
        let mut said = Vec::new();
        let ran = run_streaming(Path::new("/bin/sh"), &["-c", script], Path::new("/"), limit, |event| said.push(event.to_owned())).await;
        (ran, said)
    }

    const LIMIT: Duration = Duration::from_secs(60);

    #[test]
    fn a_program_is_found_by_its_whole_path_or_not_at_all() {
        let here = std::env::current_dir().unwrap();
        for (given, at) in [("/opt/custom/gh", PathBuf::from("/opt/custom/gh")), ("./gh", here.join("gh")), ("bin/gh", here.join("bin/gh"))] {
            assert_eq!(find(Path::new(given)), Ok(at));
        }
        let sh = find(Path::new("sh")).unwrap();
        assert!(sh.is_absolute() && sh.ends_with("sh"), "{}", sh.display());
        let none = find(Path::new("no-such-program")).unwrap_err();
        assert!(none.starts_with("no no-such-program ") && none.contains("absolute folders on PATH"), "{none}");
    }

    #[tokio::test]
    async fn progress_is_said_as_it_comes_and_is_no_part_of_a_failure() {
        let (ran, said) = sh("echo 'PILL_PROGRESS {\"done\":1}' >&2; echo out; echo plain >&2; echo 'PILL_PROGRESS {\"done\":2}' >&2", LIMIT).await;
        assert_eq!((ran, said), (Ok(()), vec![r#"{"done":1}"#.to_owned(), r#"{"done":2}"#.to_owned()]));
        let (ran, said) = sh("echo 'PILL_PROGRESS {}' >&2; echo refused >&2; printf 'half PILL_PROGRESS {}\n' >&2; printf 'the end' >&2; exit 3", LIMIT).await;
        assert_eq!(ran.unwrap_err(), "sh -c echo 'PILL_PROGRESS {}' >&2; echo refused >&2; printf 'half PILL_PROGRESS {}\n' >&2; printf 'the end' >&2; exit 3 failed: refused\nhalf the end");
        assert_eq!(said, ["{}", "{}"]);
    }

    /// More than a pipe holds, on both, neither waiting for the other.
    #[tokio::test]
    async fn a_program_that_says_much_on_both_is_read_to_its_end() {
        let (ran, said) = sh("i=0; while [ $i -lt 6000 ]; do echo 'a line of what is run, to stdout alone'; echo 'PILL_PROGRESS {\"phase\":\"upload\"}' >&2; i=$((i+1)); done", LIMIT).await;
        assert_eq!((ran, said.len()), (Ok(()), 6000));
    }

    /// An error that holds the word is said whole, and is no event.
    #[tokio::test]
    async fn only_an_event_is_taken_for_one() {
        let (ran, said) = sh("cat >&2 <<'END'\nPILL_PROGRESS is not set\nno PILL_PROGRESS [1]\nPILL_PROGRESS {\"done\":\nEND\nexit 1", LIMIT).await;
        assert!(ran.as_ref().is_err_and(|error| error.ends_with("failed: PILL_PROGRESS is not set\nno PILL_PROGRESS [1]\nPILL_PROGRESS {\"done\":")), "{ran:?}");
        assert!(said.is_empty(), "{said:?}");
    }

    /// A line with no end, longer than is held, and the end of it all kept.
    #[tokio::test]
    async fn what_failed_is_the_end_of_however_much_was_said() {
        let (ran, said) = sh("head -c 1000000 /dev/zero | tr '\\0' x >&2; echo >&2; echo 'PILL_PROGRESS {}' >&2; echo refused >&2; exit 1", LIMIT).await;
        let error = ran.unwrap_err();
        assert!(error.ends_with("xxx\nrefused") && error.len() < 2 * TAIL, "{} bytes", error.len());
        assert_eq!(said, ["{}"]);
    }

    #[tokio::test]
    async fn a_program_past_its_time_is_stopped() {
        let (ran, said) = sh("echo 'PILL_PROGRESS {}' >&2; exec sleep 60", Duration::from_secs(1)).await;
        assert_eq!((ran.unwrap_err().as_str(), said.len()), ("sh took longer than 1 s and was stopped", 1));
    }
}
