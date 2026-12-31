//! `pill-dictation-worker` as it is shipped: the program itself, over its
//! pipes, started as the hub starts it. The protocol's own tests are beside
//! it (`src/lib.rs`); pill-hub's (`tests/media/dictation.rs`) run the same
//! worker through the hub, against a stand-in that checks every field.
#![cfg(unix)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

/// A stand-in `libsherpa-onnx-c-api`: says how many samples it is given and
/// the option set for them, and needs a symbol of the ONNX Runtime beside it.
const LIBRARY: &str = r#"
#include <stdio.h>
#include <stdlib.h>
extern int ort_here(void);
typedef struct { const char *text; } Result;
static int recognizer, heard;
static char option[32];
const char *SherpaOnnxGetVersionStr(void) { printf("a library prints\n"); fflush(stdout); return ort_here() ? "2.0.3" : "none"; }
const void *SherpaOnnxCreateOfflineRecognizer(const void *c) { return &recognizer; }
void SherpaOnnxDestroyOfflineRecognizer(const void *r) {}
const void *SherpaOnnxCreateOfflineStream(const void *r) { return &heard; }
void SherpaOnnxDestroyOfflineStream(const void *s) {}
void SherpaOnnxOfflineStreamSetOption(const void *s, const char *key, const char *value) { snprintf(option, sizeof option, "%s=%s", key, value); }
void SherpaOnnxAcceptWaveformOffline(const void *s, int rate, const float *f, int n) { heard = n; }
void SherpaOnnxDecodeOfflineStream(const void *r, const void *s) {}
const Result *SherpaOnnxGetOfflineStreamResult(const void *s) {
  static char text[64]; Result *r = malloc(sizeof *r);
  snprintf(text, sizeof text, "heard %d, %s", heard, option); r->text = text; return r;
}
void SherpaOnnxDestroyOfflineRecognizerResult(const Result *r) { free((void *)r); }
"#;

fn worker(args: &[&str], lib: Option<&Path>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pill-dictation-worker"));
    command.args(args).args(lib).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn ran(args: &[&str], lib: Option<&Path>, input: &[u8]) -> Output {
    let mut child = worker(args, lib).spawn().unwrap();
    // One that ended already takes none of it.
    let _ = child.stdin.take().unwrap().write_all(input);
    child.wait_with_output().unwrap()
}

/// The stand-in library built in a folder of its own; none with no compiler.
fn library(name: &str) -> Option<(PathBuf, PathBuf)> {
    let dir = std::env::temp_dir().join(format!("pill-dictation-worker-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ext = if cfg!(target_os = "macos") { "dylib" } else { "so" };
    std::fs::write(dir.join("api.c"), LIBRARY).unwrap();
    std::fs::write(dir.join("ort.c"), "int ort_here(void) { return 1; }\n").unwrap();
    let cc = |out: &str, from: &str| {
        let mut command = Command::new("cc");
        command.current_dir(&dir).args(["-shared", "-fPIC", "-o"]).arg(format!("{out}.{ext}")).arg(from);
        if cfg!(target_os = "macos") {
            command.args(["-undefined", "dynamic_lookup"]);
        }
        command.status().ok().map(|status| assert!(status.success(), "{from} did not compile"))
    };
    cc("libonnxruntime", "ort.c")?;
    cc("libsherpa-onnx-c-api", "api.c")?;
    Some((dir.join(format!("libsherpa-onnx-c-api.{ext}")), dir))
}

fn answers(out: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&out.stdout).lines().map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("not a protocol line: {line:?}"))).collect()
}

#[test]
fn it_says_its_version_and_how_it_is_used() {
    let out = ran(&["--version"], None, b"");
    assert!(out.status.success());
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.starts_with("pill-dictation-worker ") && said.trim_end().split(' ').nth(1).is_some_and(|version| version.split('.').count() >= 3), "{said}");
    for args in [&[][..], &["dictation-worker"], &["--lib"], &["run", "--lib"]] {
        let out = ran(args, None, b"");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty() && String::from_utf8_lossy(&out.stderr).contains("usage: "), "{args:?}");
    }
}

/// Off macOS, where nothing is pinned in it: with the hub's subcommand
/// before its arguments or without, it checks a library and serves it, what
/// the library prints kept out of the answers.
#[cfg(not(target_os = "macos"))]
#[test]
fn it_checks_and_serves_a_library_started_either_way() {
    let Some((lib, dir)) = library("serves") else { return eprintln!("no C compiler: skipped") };
    let init = json!({ "op": "init", "encoder": "e", "decoder": "d", "joiner": "j", "tokens": "t", "threads": 1 });
    let mut input = format!("{init}\n{}\n", json!({ "op": "transcribe", "id": 9, "sample_rate": 16_000, "samples": 5 })).into_bytes();
    input.extend([0u8; 5 * 4]);
    for first in [&["dictation-worker"][..], &[]] {
        let out = ran(&[first, &["--check-lib"]].concat(), Some(&lib), b"");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(answers(&out), [json!({ "ok": true, "version": "2.0.3" })]);
        let out = ran(&[first, &["--lib"]].concat(), Some(&lib), &input);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(answers(&out), [json!({ "ok": true }), json!({ "ok": true, "id": 9, "text": "heard 5, length_reward=0.3" })]);
        assert!(String::from_utf8_lossy(&out.stderr).contains("a library prints"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without the ONNX Runtime beside it the C library is not loaded at all:
/// the loader would look for one elsewhere.
#[cfg(not(target_os = "macos"))]
#[test]
fn it_loads_no_library_without_the_onnx_runtime_beside_it() {
    let Some((lib, dir)) = library("alone") else { return eprintln!("no C compiler: skipped") };
    std::fs::remove_file(dir.join("libonnxruntime.so")).unwrap();
    let out = ran(&["--check-lib"], Some(&lib), b"");
    assert_eq!(out.status.code(), Some(1));
    let said = answers(&out);
    assert!(said.len() == 1 && said[0]["error"].as_str().unwrap().contains("libonnxruntime.so could not be loaded"), "{said:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// On macOS, a library that is not the pinned one is refused before any of
/// its code runs, however it is started: nothing it prints is ever printed.
#[cfg(target_os = "macos")]
#[test]
fn it_loads_no_library_but_the_pinned_one() {
    let Some((lib, dir)) = library("pinned") else { return eprintln!("no C compiler: skipped") };
    let refused = |mut command: Command, why: &str| {
        let out = command.stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{command:?}");
        let said = answers(&out);
        assert!(said.len() == 1 && said[0]["ok"] == false && said[0]["error"].as_str().unwrap().contains(why), "{command:?}: {said:?}");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("a library prints"), "{command:?}");
    };
    let name = lib.file_name().unwrap();
    std::fs::create_dir(dir.join("links")).unwrap();
    let link = dir.join("links").join(name);
    std::os::unix::fs::symlink(&lib, &link).unwrap();
    let real = std::fs::canonicalize(&dir).unwrap().join("libonnxruntime.dylib").display().to_string();
    for args in [&["dictation-worker", "--check-lib"][..], &["--check-lib"], &["--lib"]] {
        refused(worker(args, Some(&lib)), "not the file this program is pinned to");
        refused(worker(args, Some(&link)), "is a link, not the file itself");
        // By its bare name: its own folder's file is read, by its whole path.
        let mut bare = worker(args, Some(Path::new(name)));
        bare.current_dir(&dir);
        refused(bare, &format!("{real} is not the file this program is pinned to"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
