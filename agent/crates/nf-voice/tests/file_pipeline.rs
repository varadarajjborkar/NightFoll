//! File-driven pipeline tests. They need the model files and test audio under
//! `~/nightfoll-data/voice`; when absent they print a note and pass (CI has no models).

use std::path::PathBuf;

use nf_voice::audio::load_wav_16k;
use nf_voice::{Mode, ModelPaths, TranscriptSource, VoiceConfig, VoiceEngine};

fn data() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap()).join("nightfoll-data/voice")
}

fn engine(mode: Mode) -> Option<VoiceEngine> {
    let dir = data().join("models");
    let paths = ModelPaths::from_dir(&dir);
    let mut cfg = VoiceConfig::new(paths.clone());
    cfg.mode = mode;
    if paths.check().is_ok() {
        return Some(VoiceEngine::new(cfg).unwrap());
    }
    // The model of the Neural Engine is the one that is used on a Mac.
    let npu = nf_voice::npu::NpuRecognizer::find(&dir)
        .filter(|_| paths.check_ears().is_ok())
        .and_then(|(program, model)| {
            nf_voice::npu::NpuRecognizer::new(&cfg, &program, &model).ok()
        });
    if npu.is_none() {
        eprintln!("models not present, skipping");
    }
    npu.map(|r| VoiceEngine::with_backend(cfg, std::sync::Arc::new(r)))
}

async fn collect(mut s: nf_voice::TranscriptStream) -> Vec<nf_voice::Transcript> {
    let mut v = vec![];
    while let Some(t) = s.next().await {
        v.push(t);
    }
    v
}

#[tokio::test]
async fn push_to_talk_gives_one_final() {
    let Some(e) = engine(Mode::PushToTalk) else {
        return;
    };
    let wav = data().join("commands/cmd000.wav"); // "open Chrome"
    if !wav.exists() {
        return;
    }
    let audio = load_wav_16k(&wav).unwrap();
    let (s, stream) = e.open().unwrap();
    s.start_turn().unwrap();
    for c in audio.chunks(1600) {
        s.feed(c).unwrap();
    }
    s.release().unwrap();
    s.close();
    let all = collect(stream).await;
    let finals: Vec<_> = all.iter().filter(|t| t.is_final).collect();
    assert_eq!(finals.len(), 1);
    assert!(
        finals[0].text.to_lowercase().contains("open"),
        "got {:?}",
        finals[0].text
    );
}

#[tokio::test]
async fn auto_mode_endpoints_on_silence() {
    let Some(e) = engine(Mode::Auto) else { return };
    let wav = data().join("commands/cmd070.wav"); // "set the volume to 80 percent"
    if !wav.exists() {
        return;
    }
    let mut audio = load_wav_16k(&wav).unwrap();
    audio.extend(std::iter::repeat_n(0.0, 16000 * 2));
    let (s, stream) = e.open().unwrap();
    for c in audio.chunks(1600) {
        s.feed(c).unwrap();
    }
    s.close();
    let all = collect(stream).await;
    let finals: Vec<_> = all.iter().filter(|t| t.is_final).collect();
    assert_eq!(finals.len(), 1, "{all:?}");
    assert!(finals[0].text.contains("80"), "got {:?}", finals[0].text);
    assert!(finals[0].endpoint_wait_ms >= 300);
}

#[tokio::test]
async fn silence_only_yields_empty_final_on_release() {
    let Some(e) = engine(Mode::PushToTalk) else {
        return;
    };
    let (s, stream) = e.open().unwrap();
    s.start_turn().unwrap();
    s.feed(&vec![0.0f32; 16000]).unwrap();
    s.release().unwrap();
    s.close();
    let all = collect(stream).await;
    assert_eq!(all.len(), 1);
    assert!(all[0].is_final && all[0].text.is_empty());
}

/// A recognizer that always mishears the same way, to test the vocabulary and save paths.
struct Mishear;

impl nf_voice::stt::SttBackend for Mishear {
    fn transcribe(&self, _samples: &[f32]) -> nf_voice::stt::Decoded {
        nf_voice::stt::Decoded {
            text: "open the comment browser".into(),
            confidence: None,
            words: Vec::new(),
        }
    }
    fn name(&self) -> &str {
        "mishear"
    }
}

#[tokio::test]
async fn vocabulary_corrects_and_audio_is_saved_when_asked() {
    use nf_vocab::{Corrector, CorrectorConfig, Source, Vocabulary};
    let paths = ModelPaths::from_dir(data().join("models"));
    let wav = data().join("commands/cmd000.wav");
    if paths.check().is_err() || !wav.exists() {
        eprintln!("models or audio not present, skipping");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nf-voice-save-{}", std::process::id()));
    let mut cfg = VoiceConfig::new(paths);
    cfg.mode = Mode::Auto;
    cfg.save_audio_dir = Some(dir.clone());
    let mut vocab = Vocabulary::new();
    vocab.add("Comet", Source::Running);
    let e = VoiceEngine::with_backend(cfg, std::sync::Arc::new(Mishear)).with_vocab(
        std::sync::Arc::new(vocab),
        Corrector::new(CorrectorConfig::default()),
        200,
        50,
    );
    let mut audio = load_wav_16k(&wav).unwrap();
    audio.extend(std::iter::repeat_n(0.0, 16000 * 2));
    let (s, stream) = e.open().unwrap();
    for c in audio.chunks(1600) {
        s.feed(c).unwrap();
    }
    s.close();
    let all = collect(stream).await;
    let f = all.iter().find(|t| t.is_final).expect("a final");
    assert_eq!(f.raw_text, "open the comment browser");
    assert_eq!(f.text, "open the Comet browser");
    let saved: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(saved.len(), 2, "one wav and one txt");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A recognizer that answers in the wrong script, as Parakeet did for "open preview".
struct Cyrillic(&'static str);

impl nf_voice::stt::SttBackend for Cyrillic {
    fn transcribe(&self, _samples: &[f32]) -> nf_voice::stt::Decoded {
        nf_voice::stt::Decoded {
            text: self.0.into(),
            confidence: None,
            words: Vec::new(),
        }
    }
    fn name(&self) -> &str {
        "cyrillic"
    }
}

#[tokio::test]
async fn a_transcript_in_the_wrong_script_is_read_as_latin_or_dropped() {
    use nf_vocab::{Corrector, CorrectorConfig, Source, Vocabulary};
    let paths = ModelPaths::from_dir(data().join("models"));
    let wav = data().join("commands/cmd000.wav");
    if paths.check().is_err() || !wav.exists() {
        eprintln!("models or audio not present, skipping");
        return;
    }
    for (said, lang, want) in [
        ("Опен превью.", "en", "Open Preview."),
        ("Опен сафари", "en", "Open safari"),
        ("プレビューを開いて", "en", ""),
        // a Russian speaker's setup keeps its own script
        ("Опен превью.", "ru", "Опен превью."),
    ] {
        let mut cfg = VoiceConfig::new(ModelPaths::from_dir(data().join("models")));
        cfg.mode = Mode::Auto;
        cfg.language = lang.into();
        let mut vocab = Vocabulary::new();
        vocab.add("Preview", Source::Running);
        vocab.add("Safari", Source::Running);
        let e = VoiceEngine::with_backend(cfg, std::sync::Arc::new(Cyrillic(said))).with_vocab(
            std::sync::Arc::new(vocab),
            Corrector::new(CorrectorConfig::default()),
            200,
            50,
        );
        let mut audio = load_wav_16k(&wav).unwrap();
        audio.extend(std::iter::repeat_n(0.0, 16000 * 2));
        let (s, stream) = e.open().unwrap();
        for c in audio.chunks(1600) {
            s.feed(c).unwrap();
        }
        s.close();
        let all = collect(stream).await;
        let f = all.iter().find(|t| t.is_final).expect("a final");
        assert_eq!(f.text, want, "{said} ({lang}): {all:?}");
    }
}

/// What a video says while nobody speaks is dropped; the user over a video is heard.
#[tokio::test]
async fn what_the_computer_plays_is_left_out() {
    use nf_voice::machine::MachineSound;
    use std::sync::Arc;
    let (a, b) = (
        data().join("commands/cmd000.wav"),
        data().join("commands/cmd001.wav"),
    );
    if !a.exists() || !b.exists() {
        return;
    }
    let (said, other) = (load_wav_16k(&a).unwrap(), load_wav_16k(&b).unwrap());
    for (played, wanted) in [(&said, false), (&other, true)] {
        let Some(e) = engine(Mode::PushToTalk) else {
            return;
        };
        let copy = Arc::new(MachineSound::default());
        let (s, stream) = e.with_machine_sound(copy.clone()).open().unwrap();
        s.start_turn().unwrap();
        copy.push(played);
        for c in said.chunks(1600) {
            s.feed(c).unwrap();
        }
        s.release().unwrap();
        s.close();
        let all = collect(stream).await;
        let text = &all.iter().find(|t| t.is_final).unwrap().text;
        assert_eq!(!text.is_empty(), wanted, "{text:?}");
    }
}
