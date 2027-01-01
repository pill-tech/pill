use super::*;
use serde_json::Value;

fn model(id: &str) -> TtsLocalModel {
    tts_model(id).unwrap()
}

fn args_of(model: &TtsLocalModel, voice: &str, rate: f32, piece: &str) -> Vec<String> {
    let files: Vec<String> = model.files.iter().map(|file| file.name.clone()).collect();
    runner_args(model.runtime, Path::new("/m"), &files, model.voice(voice).unwrap(), rate, 3, piece).unwrap().into_iter().map(|arg| arg.into_string().unwrap()).collect()
}

/// Phonon is run from its folder, offline, with the voice's own file, to
/// `/dev/stdout` and never `-`; its words last, never an option.
#[test]
fn phonon_is_run_as_its_release_takes_it() {
    let phonon = model("phonon-31m-en");
    let args = args_of(&phonon, "maeve", 1.0, "Hello there.");
    assert_eq!(args, ["--model", "/m", "--lang", "en", "--quant", "q8", "--device", "cpu", "--threads", "3", "--voice", "/m/voice-maeve.safetensors", "-o", "/dev/stdout", "Hello there."]);
    let fast = args_of(&phonon, "default", 1.25, "--help me");
    assert!(fast.windows(2).any(|two| two == ["--condition", "duration_delta=-0.35"]), "{fast:?}");
    assert_eq!(fast.last().unwrap(), " --help me");
}

/// A pace is the change of length `ptts` made it at, as measured, and never
/// past half a step, where it falls apart.
#[test]
fn a_pace_is_never_past_what_phonon_speaks_at() {
    for (rate, delta) in [(1.0, 0.0), (1.2, -0.28), (1.36, -0.5), (2.0, -0.5), (0.9, 0.25), (0.8, 0.5), (0.5, 0.5)] {
        assert!((duration_delta(rate) - delta).abs() < 0.011, "{rate}: {}", duration_delta(rate));
    }
}

/// A piece spoken slowly has as much longer to be made: the longest of any
/// local model's, at the slowest pace, has time to spare on a hub that makes
/// Kokoro's at 1.6 times as long as it lasts, the slowest measured.
#[test]
fn a_slow_pace_has_longer_to_be_made() {
    assert_eq!([0.5, 0.8, 1.0, 2.0].map(|rate| local_within(rate).as_secs_f32().round()), [360.0, 225.0, 180.0, 180.0]);
    for model in tts_local_catalog() {
        for rate in [TTS_RATE_LEAST, 1.0, TTS_RATE_MOST] {
            let plan = Plan { engine: model.runtime.key(), model: model.id.clone(), rate, by: By::Local { voice: model.voices[0].clone(), model: Box::new(model.clone()), files: vec![] } };
            let cut = plan.cut();
            // Some 14 bytes of English are said in a second.
            let lasts = cut.first.max(cut.rest) as f32 / 14.0 / rate;
            assert!(local_within(rate).as_secs_f32() > 2.0 * 1.6 * lasts, "{} at {rate}: {lasts} s", model.id);
        }
    }
}

/// Every voice of the catalog is spoken by its own number, in range, or its
/// own file: sherpa-onnx takes one past its last and says nothing.
#[test]
fn every_voice_is_the_catalogs_own_speaker() {
    for model in tts_local_catalog() {
        model_ok(&model).unwrap();
        for voice in &model.voices {
            let args = args_of(&model, &voice.id, 1.0, "Hi");
            match voice.sid {
                Some(sid) => assert!(args.contains(&format!("--sid={sid}")), "{args:?}"),
                None => assert!(args.iter().any(|arg| arg.ends_with(voice.file.as_deref().unwrap())), "{args:?}"),
            }
        }
    }
    let kokoro = model("kokoro-82m");
    let unnumbered = TtsVoice { sid: None, ..kokoro.voices[0].clone() };
    assert!(runner_args(TtsRuntime::SherpaOnnxTts, Path::new("/m"), &[], &unnumbered, 1.0, 2, "Hi").is_err());
}

#[test]
fn kokoro_reads_each_language_by_its_own_words_first() {
    let kokoro = model("kokoro-82m");
    let british = args_of(&kokoro, "bf_emma", 1.5, "-5 degrees");
    for wanted in ["--kokoro-model=/m/model.int8.onnx", "--kokoro-lexicon=/m/lexicon-gb-en.txt,/m/lexicon-en-us.txt,/m/lexicon-zh.txt", "--speed=1.5", "--num-threads=3", "--output-filename=/dev/stdout", " -5 degrees"] {
        assert!(british.contains(&wanted.to_owned()), "{wanted}: {british:?}");
    }
    let chinese = args_of(&kokoro, "zf_xiaobei", 1.0, "你好");
    assert!(chinese.iter().any(|arg| arg.starts_with("--tts-rule-fsts=/m/date-zh.fst") && arg.ends_with("/m/english_tn.fst")), "{chinese:?}");
    assert!(!chinese.iter().any(|arg| arg.starts_with("--lang")), "{chinese:?}");
}

#[test]
fn supertonic_is_told_the_texts_language() {
    let supertonic = model("supertonic-3");
    for (piece, language) in [("مرحبا بالعالم", "ar"), ("Hello to you", "en"), ("Bonjour tout le monde", "na")] {
        let args = args_of(&supertonic, "voice_10", 1.0, piece);
        assert!(args.contains(&format!("--lang={language}")) && args.contains(&"--sid=9".to_owned()), "{args:?}");
        assert!(args.contains(&"--supertonic-voice-style=/m/voice.bin".to_owned()), "{args:?}");
    }
}

/// A catalog given in place of the compiled one is held to the same: plain
/// names, pinned files, voices its runner has.
#[test]
fn a_catalog_given_is_held_to_what_the_compiled_one_is() {
    let good = model("kokoro-82m");
    let with = |change: &dyn Fn(&mut TtsLocalModel)| {
        let mut model = good.clone();
        change(&mut model);
        model_ok(&model)
    };
    with(&|_| {}).unwrap();
    for name in ["../model.onnx", "/etc/passwd", "a/b", "", "..", "model.json", "a,b", "x.partial"] {
        assert!(with(&|model| model.files[0].name = name.into()).is_err(), "{name:?}");
    }
    assert!(with(&|model| model.files[1].name = model.files[0].name.clone()).is_err(), "twice");
    assert!(with(&|model| model.files[0].sha256 = "main".into()).is_err());
    assert!(with(&|model| model.files[0].url = "http://files.example/model".into()).is_err());
    let unpacked = good.files.iter().position(|file| file.unpack.is_some()).unwrap();
    assert!(with(&|model| model.files[unpacked].unpack.as_mut().unwrap().path = "../x".into()).is_err());
    assert!(with(&|model| model.voices[0].sid = None).is_err());
    assert!(with(&|model| model.default_voice = "nobody".into()).is_err());
    let mut phonon = model("phonon-31m-en");
    phonon.voices[0].file = Some("../../keys.db".into());
    assert!(model_ok(&phonon).is_err());
}

fn sent(request: &hyper::Request<Full<Bytes>>) -> Value {
    use futures_util::FutureExt as _;
    let body = request.body().clone().collect().now_or_never().unwrap().unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

/// A voice's id is one segment of ElevenLabs' address, whatever is in it,
/// and the key is in its own header, never shown by `Debug`.
#[test]
fn a_voice_is_one_segment_of_the_address() {
    let ask = |voice: &str, rate: f32| cloud_request("https://api.elevenlabs.io/v1/", TtsWireFormat::Elevenlabs, "eleven_multilingual_v2", voice, Some("sk-eleven"), rate, "Hello.").unwrap();
    let request = ask("../../v1/user?x=#%2e", 1.0);
    assert_eq!(request.uri().path(), "/v1/text-to-speech/..%2F..%2Fv1%2Fuser%3Fx%3D%23%252e/stream");
    assert_eq!(request.uri().query(), Some("output_format=pcm_24000"));
    assert_eq!(request.headers()["xi-api-key"], "sk-eleven");
    assert!(!request.headers().contains_key("authorization") && !format!("{request:?}").contains("sk-eleven"));
    assert_eq!(sent(&request), json!({ "model_id": "eleven_multilingual_v2", "text": "Hello." }));
    assert_eq!(sent(&ask("v", 2.0))["voice_settings"], json!({ "speed": 1.2 }));
}

#[test]
fn an_openai_request_asks_for_a_wav() {
    let ask = |voice: &str, key: Option<&str>, rate: f32| cloud_request("http://127.0.0.1:9/v1", TtsWireFormat::OpenaiSpeech, "tts-1", voice, key, rate, "Hello.");
    let request = ask("af_sky+af_bella", Some("sk-open"), 1.25).unwrap();
    assert_eq!(request.uri().path(), "/v1/audio/speech");
    assert_eq!(request.headers()["authorization"], "Bearer sk-open");
    assert!(!format!("{request:?}").contains("sk-open"));
    assert_eq!(sent(&request), json!({ "model": "tts-1", "input": "Hello.", "response_format": "wav", "voice": "af_sky+af_bella", "speed": 1.25 }));
    let plain = ask("", None, 1.0).unwrap();
    assert!(!plain.headers().contains_key("authorization"));
    assert_eq!(sent(&plain), json!({ "model": "tts-1", "input": "Hello.", "response_format": "wav" }));
    let refused = ask("nova", Some("sk-line\nbreak"), 1.0).unwrap_err();
    assert!(!refused.contains("sk-line"), "{refused}");
}

/// A provider's refusal is passed on in its own words unless they quote the
/// text or the key.
#[test]
fn a_refusal_never_quotes_the_text_or_the_key() {
    let text = "The launch code is swordfish, tell nobody at all.";
    let said = |said: &str| refusal("api.example", 400, said, text, Some("sk-secret-key"));
    assert_eq!(said("Unknown voice"), "api.example refused it (400): Unknown voice");
    for quotes in ["cannot say \"The launch code is swordfish\"", "bad input: launch code is   swordfish,", "Incorrect API key provided: sk-secret-key", "", &"long ".repeat(100)] {
        assert_eq!(said(quotes), "api.example refused it (400)", "{quotes}");
    }
    assert_eq!(refusal("api.example", 400, "cannot say Hush", "Hush", None), "api.example refused it (400)");
}

#[test]
fn a_providers_audio_is_read_by_what_it_says_it_is() {
    for (format, kind, raw) in [
        (TtsWireFormat::Elevenlabs, "audio/pcm", Some((24_000, 1))),
        (TtsWireFormat::Elevenlabs, "", Some((24_000, 1))),
        (TtsWireFormat::Elevenlabs, "audio/mpeg", None),
        (TtsWireFormat::OpenaiSpeech, "audio/wav", None),
        (TtsWireFormat::OpenaiSpeech, "audio/pcm; rate=44100; channels=2", Some((44_100, 2))),
        (TtsWireFormat::OpenaiSpeech, "audio/l16;rate=16000", Some((16_000, 1))),
        (TtsWireFormat::OpenaiSpeech, "audio/pcm;rate=1", Some((24_000, 1))),
    ] {
        assert_eq!(Answer::of(format, kind).format(), raw, "{kind}");
    }
}

/// The latency line says what spoke, how much and how it ended, alone.
#[test]
fn the_latency_line_says_how_it_went_and_never_what() {
    let plan = Plan { engine: "elevenlabs", model: "eleven_v3".into(), rate: 1.0, by: By::Cloud { base_url: "https://u:pw@api.example".into(), format: TtsWireFormat::Elevenlabs, voice: "a-voice".into(), key: Some(Zeroizing::new("sk-secret".into())) } };
    let mut latency = Latency::of("s-1", &plan);
    (latency.pieces, latency.bytes, latency.first) = (2, 4_096, Some(Duration::from_millis(7)));
    let line = latency.line();
    assert!(line.starts_with("latency session=s-1 engine=elevenlabs model=eleven_v3 pieces=2 bytes=4096 first_ms=7 total_ms="), "{line}");
    assert!(line.ends_with(" outcome=cancelled"), "{line}");
    assert!(!line.contains("sk-") && !line.contains("api.example") && !line.contains("a-voice"), "{line}");
}
