//! Response-file and stdin argument expansion
//! (`itm_01MADT366ZAE6DGBED467BD085`): a CLI that reads more words, a file
//! list or an option's value from a file or from its standard input reads
//! them after Pill has checked the call's words. Text a call pipes in would
//! otherwise carry a blocked flag, or name a host path that a call from
//! another machine is refused on the command line.
//!
//! Each built-in CLI was run with `@rsp`, `@-` and `@/dev/stdin` against a
//! bogus `@name` control, and the readers each one documents were tried
//! with a host path in stdin. The ones that expand are held here, as
//! shipped:
//!
//! - QPDF reads arguments from `@file`, and from stdin for `@-`
//!   (`QPDFArgParser`): `blocked_arg_prefixes: ["@"]`. A job file names any
//!   input and output, and `--job-json-file=/dev/stdin` reads one from
//!   stdin, so it takes none.
//! - OCRmyPDF's parsers set `fromfile_prefix_chars='@'` (`cli.py`), so an
//!   `@file` could load `--plugin`: `blocked_arg_prefixes: ["@"]`.
//! - FFmpeg 7+ reads an option's value from a file with `-/opt file`, and
//!   `pipe:0` is stdin; `-filter_script` and `-filter_complex_script` read
//!   a filtergraph (`movie=/host/path`) the same way, and `-safe 0` lets a
//!   concat list read on stdin name absolute paths:
//!   `blocked_arg_substrings: ["-/"]` (a value prefix never starts with
//!   `-`) and those three flags.
//! - samtools' `merge -b` and `cat -b` input lists are read by htslib's
//!   `hts_readlines`: `-` is stdin and `:a,b` an inline list no path guard
//!   reads. Blocked on those two subcommands. (`mpileup`, `coverage` and
//!   `depth` read theirs with `fopen`: `-` is a file named `-`, which a
//!   call's own empty folder never holds, so they stay.)
//! - Mustang's `-l`/`--listfromstdin` reads the files to check from stdin:
//!   blocked, with every abbreviation Commons CLI takes.
//! - ImageMagick reads file names from `@file` and `@-`, and `-draw @-`
//!   reads drawing commands that open images: `blocked_arg_prefixes:
//!   ["@", "fd:"]`; `-script` (a script of options, read and write) is
//!   blocked.
//! - FFmpeg's lavfi `-graph_file` reads a filtergraph from a file, stdin
//!   or a `data:` URI whose base64 hides any path: blocked as a flag and
//!   as a `graph_file` substring (the `movie` filter's nested
//!   `format_opts=graph_file=`). A `data:` URI is refused where it can hide
//!   a path, which is everywhere: FFmpeg takes `;b,` and `;;,` for base64
//!   too, and a filtergraph reads `d\ata:` as `data:`, so no list of
//!   spellings holds it. `blocked_unquoted_names: ["data:", "graph_file",
//!   "format_opts"]` matches each past its quoting and never inside a
//!   longer name (`-metadata:s:a:0`). `safe=` is there for the `movie`
//!   filters' ninth unnamed option, which is `format_opts` with no name, and
//!   `concatf:` opens every line of a list file with no `safe` check to block.
//!   `allowed_extensions`, `allowed_segment_extensions` and `extension_picky`
//!   widen which files a local playlist may open, by flag or by place, and
//!   `enable_drefs` and `use_absolute_path` let a local MOV open the files it
//!   names. `-fpre` reads any option at all from a file: blocked as a flag.
//!
//! Text a call pipes in reaches more readers than any argument rule can
//! list (`mvg:-`, `msl:-`, `-script fd:0`, Tesseract's image list,
//! Mustang's prompts, samtools `samples`, QPDF's job file), so ImageMagick,
//! FFmpeg, Tesseract, Mustang, samtools and QPDF take no stdin at all
//! (`runtime.deny_stdin`; the hub and the node refuse it, tested in
//! `pill-hub`).
//!
//! Azure (`@-`) and hledger (`@`) already ship theirs; they are checked in
//! `integration_manifest.rs` and `blocked_arg_prefixes.rs`.

use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use serde_json::{json, Value};
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_arg_substrings, check_blocked_flags_for_tier, check_blocked_subcommands, check_blocked_unquoted_names};

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "ffmpeg" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/ffmpeg"),
        "imagemagick" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/imagemagick"),
        "mustang" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/mustang"),
        "ocrmypdf" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/ocrmypdf"),
        "qpdf" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/qpdf"),
        "samtools" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/samtools"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

fn shipped(slug: &str) -> IntegrationManifest {
    read(&folder_of(slug))
}

fn read(dir: &Path) -> IntegrationManifest {
    let raw = std::fs::read_to_string(dir.join("pill-plugin.json")).unwrap_or_else(|err| panic!("{} ships: {err}", dir.display()));
    let manifest = IntegrationManifest::from_json(&raw).expect("parses");
    manifest.check(Some(dir), true).expect("valid as shipped");
    manifest
}

fn refused_at(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[&str]) -> bool {
    let argv = v(argv);
    check_blocked_subcommands(manifest, &argv).is_err()
        || check_blocked_flags_for_tier(manifest, tier, &argv).is_err()
        || check_blocked_arg_prefixes(manifest, &argv).is_err()
        || check_blocked_arg_substrings(manifest, &argv).is_err()
        || check_blocked_unquoted_names(manifest, &argv).is_err()
}

/// Every tier the manifest offers refuses each of `refused` and runs each
/// of `allowed`.
fn holds(slug: &str, refused: &[&[&str]], allowed: &[&[&str]]) {
    let manifest = shipped(slug);
    for &tier in &manifest.runtime.capability_tiers {
        for argv in refused {
            assert!(refused_at(&manifest, tier, argv), "{slug} {tier:?} refuses {argv:?}");
        }
        for argv in allowed {
            assert!(!refused_at(&manifest, tier, argv), "{slug} {tier:?} runs {argv:?}");
        }
    }
}

#[test]
fn qpdf_never_reads_its_arguments_from_a_file_or_stdin() {
    assert_eq!(shipped("qpdf").runtime.blocked_arg_prefixes, v(&["@"]));
    holds(
        "qpdf",
        &[&["@-"], &["@args.txt"], &["@/dev/stdin"], &["--decrypt", "@-"], &["in.pdf", "out.pdf", "@-"], &["--", "@-"]],
        &[&["in.pdf", "out.pdf"], &["--decrypt", "--password=p@ss", "in.pdf", "out.pdf"], &["--empty", "--pages", "a.pdf", "1-3", "--", "out.pdf"], &["--check", "in.pdf"]],
    );
}

#[test]
fn ocrmypdf_never_reads_its_arguments_from_a_file() {
    assert_eq!(shipped("ocrmypdf").runtime.blocked_arg_prefixes, v(&["@"]));
    holds(
        "ocrmypdf",
        &[&["@args.txt", "in.pdf", "out.pdf"], &["@-"], &["-l", "eng", "@more.txt"], &["--plugin", "x"]],
        &[&["in.pdf", "out.pdf"], &["-l", "eng", "--author", "ada@example.com", "in.pdf", "out.pdf"], &["--title=Q3", "--skip-text", "in.pdf", "out.pdf"]],
    );
}

#[test]
fn ffmpeg_never_reads_an_option_or_a_filtergraph_from_a_file_or_stdin() {
    let ffmpeg = shipped("ffmpeg");
    assert_eq!(ffmpeg.runtime.blocked_arg_substrings, v(&["-/", "graph_file", ";base64,", "data:,", "data\\:"]));
    assert_eq!(ffmpeg.runtime.blocked_arg_prefixes, v(&["'data:", "\"data:"]));
    assert_eq!(ffmpeg.runtime.blocked_unquoted_names, v(&["data:", "graph_file", "format_opts", "safe=", "concatf:", "allowed_extensions", "allowed_segment_extensions", "extension_picky", "enable_drefs", "use_absolute_path"]));
    holds(
        "ffmpeg",
        &[
            &["-f", "lavfi", "-i", "anullsrc", "-/af", "pipe:0", "-f", "null", "-"],
            &["-i", "in.wav", "-/filter_complex", "fd:0", "out.wav"],
            &["-i", "in.mp4", "-/vf", "graph.txt", "out.mp4"],
            &["-i", "in.mp4", "-/filter:v", "pipe:", "out.mp4"],
            &["-i", "in.mp4", "-filter_script", "pipe:0", "out.mp4"],
            &["-i", "in.mp4", "-filter_script:v", "pipe:0", "out.mp4"],
            &["-filter_complex_script", "pipe:0", "-map", "[o]", "out.wav"],
            &["-FILTER_COMPLEX_SCRIPT", "pipe:0", "out.wav"],
            &["-f", "concat", "-safe", "0", "-i", "pipe:0", "out.wav"],
            // lavfi's graph file: from stdin, or a `data:` URI from argv alone.
            &["-f", "lavfi", "-graph_file", "pipe:0", "-i", "x", "out.wav"],
            &["-f", "lavfi", "-GRAPH_FILE", "g.txt", "-i", "x", "out.wav"],
            &["-f", "lavfi", "-graph_file", "data:text/plain;base64,YW1vdmll", "-i", "x", "out.wav"],
            &["-f", "lavfi", "-i", "movie=x.mp4:format_opts=graph_file=g.txt", "out.wav"],
            // `data:` inputs: an HLS playlist whose segment is a host file.
            &["-f", "hls", "-i", "data:application/vnd.apple.mpegurl;base64,I0VYVE0zVQ==", "out.ts"],
            &["-i", "DATA:,x", "out.wav"],
            &["-i", "data:;base64,eA", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=data:,x", "out.wav"],
            &["-f", "lavfi", "-i", "amovie='data:,x'", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=\"data:,x\"", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=data\\:,x", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=f=x;base64,eA", "out.wav"],
            // `data_open` compares an option to `base64` over the option's
            // own length and ignores the rest (`#96164` P1-1).
            &["-i", "data:a/b;b,eA", "out.wav"],
            &["-i", "data:a/b;;,eA", "out.wav"],
            &["-i", "data:a/b;base64;x,eA", "out.wav"],
            &["-i", "data:;b,eA", "out.wav"],
            &["-i", "data:a/b,#EXTM3U", "out.wav"],
            &["-i", "cache:data:a/b;b,eA", "out.wav"],
            &["-i", "concat:a.ts|data:a/b;b,eA", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=data:a/b;b,eA", "out.wav"],
            // Each opened the same address on 9.1: the filtergraph unquotes.
            &["-f", "lavfi", "-i", "amovie=d\\ata\\:a/b\\;b\\,eA", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=da''ta\\:a/b;b,eA", "out.wav"],
            &["-i", "in.mp4", "-filter_complex", "[0:a]anull[a];amovie='d\\ata\\:a/b;b,eA'[b]", "out.wav"],
            // The `movie` filters' options for the file they open, past
            // `-safe` (`#96164` P2-2).
            &["-f", "lavfi", "-i", "amovie=l.txt:format_name=concat:format_opts=safe=0", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=l.txt:format_name=concat:form\\at_opts=s\\afe=0", "out.wav"],
            &["-f", "lavfi", "-i", "movie=l.txt:form'at_op'ts=gr\\aph_file=g.txt", "out.wav"],
            // The same options by place, the ninth, with no name at all: the
            // first three turned the list check off on 9.1.
            &["-f", "lavfi", "-i", "amovie=l.txt:concat:-1:0:a:1:0:0:safe\\\\=0", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=l.txt:concat:-1:0:a:1:0:0:safe \\\\= 0", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=l.txt:concat:-1:0:a:1:0:0:sa\\\\fe\\\\=0", "out.wav"],
            &["-i", "in.mp4", "-filter_complex", "[0:v]null[a];movie=l.txt:concat:-1:0:v:1:0:0:'safe\\=0'[b]", "out.mp4"],
            // A list file `concatf:` opens with no `safe` check: the first
            // two opened a host file it named on 9.1.
            &["-i", "concatf:abs.txt", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=concatf\\\\:abs.txt", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=conc\\'atf:abs.txt\\'", "out.wav"],
            &["-f", "lavfi", "-i", "amovie=conc'atf'\\:abs.txt", "out.wav"],
            &["-i", "cache:concatf:abs.txt", "out.wav"],
            // What a local playlist may open, widened: by flag, for one input
            // stream, and by place.
            &["-allowed_extensions", "ALL", "-i", "list.m3u8", "out.ts"],
            &["-allowed_segment_extensions", "ALL", "-i", "list.m3u8", "out.ts"],
            &["-extension_picky", "0", "-i", "list.m3u8", "out.ts"],
            &["-extension_picky:v", "0", "-i", "list.m3u8", "out.ts"],
            &["-f", "lavfi", "-i", "movie=list.m3u8:hls:-1:0:v:1:0:0:extension_picky\\\\=0", "out.ts"],
            &["-f", "lavfi", "-i", "movie=list.m3u8:hls:-1:0:v:1:0:0:allowed\\_extensions\\\\=ALL", "out.ts"],
            &["-f", "lavfi", "-i", "movie=list.m3u8:hls:-1:0:v:1:0:0:allowed_segment_ext'ensions'\\\\=ALL", "out.ts"],
            // Any option at all from a file: `vf=metadata=print:file=../x` in
            // one wrote above the run's folder on 9.1.
            &["-i", "in.mp4", "-fpre", "p.ffpreset", "out.mp4"],
            &["-i", "in.mp4", "-fpre:v", "p.ffpreset", "out.mp4"],
            &["-i", "in.mp4", "-FPRE", "p.ffpreset", "out.mp4"],
            // The files a local MOV names, by flag and by place.
            &["-enable_drefs", "1", "-i", "ref.mov", "out.mp4"],
            &["-enable_drefs:v", "1", "-i", "ref.mov", "out.mp4"],
            &["-use_absolute_path", "1", "-i", "ref.mov", "out.mp4"],
            &["-f", "lavfi", "-i", "movie=ref.mov:mov:-1:0:v:1:0:0:enable_drefs\\=1", "out.mp4"],
            &["-f", "lavfi", "-i", "movie=ref.mov:mov:-1:0:v:1:0:0:enable\\_drefs\\=1\\:use_abs'olute'_path\\=1", "out.mp4"],
            // The older `data\:` rule's cost: any case, plain text too.
            &["-i", "in.mp4", "-vf", "drawtext=text='Data\\: 5':x=10", "out.mp4"],
        ],
        &[
            &["-i", "pipe:0", "-af", "volume=2", "out.wav"],
            &["-f", "concat", "-i", "pipe:0", "-c", "copy", "out.mp4"],
            &["-ss", "00:00:01", "-i", "in.mp4", "-frames:v", "1", "out.png"],
            &["-i", "in.mp4", "-c:v", "libx264", "-crf", "23", "-filter:v", "scale=640:-2", "out.mp4"],
            &["-i", "in.wav", "-af", "volume=-3dB", "out.wav"],
            &["-i", "in.mp4", "-filter_complex", "[0:v]split[a][b]", "-map", "[a]", "a.mp4", "-map", "[b]", "b.mp4"],
            &["-i", "in.mp4", "-metadata:s:a:0", "language=eng", "-metadata", "title=Data: Q3", "out.mp4"],
            &["-f", "lavfi", "-graph", "anullsrc", "-i", "x", "out.wav"],
            &["-i", "in.mp4", "-map_metadata:s:a", "0:s:a", "-metadata:s:v:0", "title=Main", "out.mp4"],
            &["-i", "in.mp4", "-vf", "metadata=mode=print,drawtext=text='Data 5':x=10", "out.mp4"],
            &["-i", "safe.mp4", "-metadata", "title=Safe = yes", "-vf", "drawtext=text='safe and sound'", "out.mp4"],
            &["-f", "lavfi", "-i", "movie=in.mp4:mp4:0:0", "out.mp4"],
            &["-i", "concat:a.ts|b.ts", "-c", "copy", "out.mp4"],
            // The member's own machine may name any path, so these run there;
            // a call from elsewhere is refused them (`block_ffmpeg_paths`).
            &["-f", "image2", "-pattern_type", "glob", "-i", "*.jpg", "out.mp4"],
            &["-i", "in.mp4", "-map", "0", "-f", "tee", "a.mp4|[f=mpegts]b.ts"],
            &["-i", "in.mp4", "-f", "segment", "-strftime", "1", "cam_%H-%M-%S.mp4"],
            &["-i", "in.mp4", "-af", "asendcmd=f=cmds.txt,atempo=1", "out.mp4"],
            &["-i", "list.m3u8", "-c", "copy", "out.mp4"],
            // libx264's own preset, and the member's own saved ones.
            &["-i", "in.mp4", "-c:v", "libx264", "-preset", "slow", "-vpre", "mine", "out.mp4"],
            &["-f", "lavfi", "-i", "movie=in.mp4:format_name=mp4:stream_index=0", "-c:d", "copy", "-map", "0:d?", "out.mp4"],
        ],
    );
}

#[test]
fn samtools_never_reads_an_input_list_from_stdin_or_an_inline_list() {
    holds(
        "samtools",
        &[
            &["merge", "-b", "-", "-o", "out.bam"],
            &["merge", "-o", "out.bam", "-b", "list.txt"],
            &["merge", "-fb", "-", "-o", "out.bam"],
            &["cat", "-b", "-"],
            &["cat", "-o", "out.bam", "-b", ":a.bam,/etc/x.bam"],
        ],
        &[
            &["merge", "-o", "out.bam", "a.bam", "b.bam"],
            &["cat", "-o", "out.bam", "a.bam", "b.bam"],
            &["mpileup", "-f", "ref.fa", "a.bam"],
            &["mpileup", "-b", "bams.txt"],
            &["coverage", "--bam-list", "bams.txt"],
            &["depth", "-f", "bams.txt"],
            &["coverage", "a.bam"],
            &["depth", "-b", "regions.bed", "a.bam"],
            &["flagstat", "a.bam"],
            &["idxstats", "a.bam"],
        ],
    );
    // `view -b` is BAM output, not a list: SAM text on stdin to BAM stays.
    let samtools = shipped("samtools");
    assert!(!refused_at(&samtools, CapabilityTier::Standard, &["view", "-b", "-"]));
}

#[test]
fn imagemagick_never_reads_file_names_or_drawing_commands_from_a_file_or_stdin() {
    let magick = shipped("imagemagick");
    assert_eq!(magick.runtime.blocked_arg_prefixes, v(&["@", "fd:"]));
    holds(
        "imagemagick",
        &[&["-script", "-"], &["-script", "fd:0"], &["-script", "s.txt"], &["fd:0", "out.png"], &["in.png", "fd:1"], &["@-", "info:"], &["@list.txt", "out.pdf"], &["in.png", "-draw", "@-", "out.png"], &["in.png", "-fx", "@expr.txt", "out.png"], &["-size", "10x10", "xc:white", "-annotate", "+1+1", "@-", "out.png"]],
        &[&["in.png", "-resize", "50%", "out.png"], &["in.png", "-resize", "10000@", "out.png"], &["in.png", "-draw", "circle 5,5 1,1", "out.png"], &["label:hello", "out.png"], &["in.png", "-set", "comment", "a@b", "out.png"]],
    );
}

#[test]
fn mustang_never_reads_its_file_list_from_stdin() {
    holds(
        "mustang",
        &[&["-a", "metrics", "-l"], &["-a", "validate", "--listfromstdin"], &["-a", "metrics", "--listf"], &["-a", "metrics", "--LIST"], &["-a", "metrics", "-listfromstdin"], &["-a", "metrics", "-dl", "x"]],
        &[&["--source", "invoice.pdf", "--no-notices"], &["--source", "xrechnung.xml"], &["--source", "invoice.pdf", "--disable-file-logging", "--logAppend", "x"]],
    );
}

#[test]
fn mustang_still_runs_its_actions_at_standard() {
    let mustang = shipped("mustang");
    for argv in [&["-a", "metrics", "-d", "invoices", "--disable-file-logging"][..], &["-a", "extract", "--source", "invoice.pdf", "--out", "invoice.xml"]] {
        assert!(!refused_at(&mustang, CapabilityTier::Standard, argv), "{argv:?}");
    }
}

/// The CLIs whose stdin reaches readers no argument rule lists take none
/// at any level (`runtime.deny_stdin`), and only those.
#[test]
fn the_clis_that_read_stdin_as_files_or_commands_deny_it() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let mut denied: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().join("pill-plugin.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|folder| read(&dir.join(folder)).runtime.deny_stdin())
        .collect();
    denied.sort();
    assert_eq!(denied, v(&["ffmpeg", "imagemagick", "mustang", "qpdf", "samtools", "tesseract-ocr"]));
    for folder in &denied {
        let manifest = read(&dir.join(folder));
        assert!(!manifest.runtime.allow_read_only_stdin(), "{folder}");
        for &tier in &manifest.runtime.capability_tiers {
            assert!(manifest.runtime.refuses_stdin_at(Some(tier)), "{folder} {tier:?}");
        }
        assert!(manifest.runtime.refuses_stdin_at(None), "{folder}: unknown");
    }
}

fn cli(runtime_extra: Value) -> Value {
    let mut runtime = json!({
        "mode": "cli",
        "command": "echo",
        "os_support": ["macos", "linux"],
        "execution_locality": "any_node",
        "capability_tiers": ["read_only", "standard"]
    });
    for (key, value) in runtime_extra.as_object().unwrap() {
        runtime[key] = value.clone();
    }
    json!({
        "spec": 1, "id": "dev.example.reader", "name": "Reader", "version": "1.0.0", "kind": "integration", "publisher": "example.com", "icon": "icon.svg",
        "summary": "Reads files", "category": "research_data", "tier": "custom", "license": "MIT",
        "runtime": runtime,
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "agent_hints": { "summary_line": "A reader.", "capability_tags": ["reader"], "quick_examples": [], "safety_notes": [] }
    })
}

fn problems(raw: Value) -> Vec<String> {
    match IntegrationManifest::from_json(&raw.to_string()).expect("parses").check(None, false) {
        Ok(()) => Vec::new(),
        Err(found) => found.into_iter().map(|p| p.to_string()).collect(),
    }
}

#[test]
fn deny_stdin_is_a_clis_word_never_beside_the_read_only_opt_in() {
    let off = IntegrationManifest::from_json(&cli(json!({})).to_string()).unwrap();
    assert!(!off.runtime.deny_stdin(), "left out: false");
    assert!(off.runtime.refuses_stdin_at(Some(CapabilityTier::ReadOnly)) && !off.runtime.refuses_stdin_at(Some(CapabilityTier::Standard)));
    assert!(serde_json::to_value(&off).unwrap()["runtime"].get("deny_stdin").is_none(), "left out stays out");
    let on = IntegrationManifest::from_json(&cli(json!({ "deny_stdin": true })).to_string()).unwrap();
    assert!(on.runtime.deny_stdin() && on.runtime.refuses_stdin_at(Some(CapabilityTier::Standard)) && on.runtime.refuses_stdin_at(Some(CapabilityTier::Admin)));
    // Whatever the bare example is told (it names no package), the switch
    // adds nothing to it alone, and its one clash is said.
    let baseline = problems(cli(json!({})));
    assert!(!baseline.iter().any(|p| p.contains("stdin")), "{baseline:?}");
    assert_eq!(problems(cli(json!({ "deny_stdin": true }))), baseline);
    assert_eq!(problems(cli(json!({ "deny_stdin": true, "allow_read_only_stdin": false }))), baseline);
    let both = problems(cli(json!({ "deny_stdin": true, "allow_read_only_stdin": true })));
    assert!(both.iter().any(|p| p.contains("runtime.deny_stdin refuses stdin at every level")), "{both:?}");
    let mut stdio = cli(json!({ "deny_stdin": false }));
    stdio["runtime"]["mode"] = json!("stdio_mcp");
    let found = problems(stdio);
    assert!(found.iter().any(|p| p.contains("runtime.deny_stdin is for runtime.mode cli alone")), "{found:?}");
}
