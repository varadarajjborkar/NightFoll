//! File-driven pipeline tests. They need the model files and test audio under
//! `~/nightfoll-data/voice`; when absent they print a note and pass (CI has no models).

use std::path::PathBuf;

use nf_voice::audio::load_wav_16k;
use nf_voice::{Mode, ModelPaths, TranscriptSource, VoiceConfig, VoiceEngine};

fn data() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap()).join("nightfoll-data/voice")
}

fn engine(mode: Mode) -> Option<VoiceEngine> {
    let paths = ModelPaths::from_dir(data().join("models"));
    if paths.check().is_err() {
        eprintln!("models not present, skipping");
        return None;
    }
    let mut cfg = VoiceConfig::new(paths);
    cfg.mode = mode;
    Some(VoiceEngine::new(cfg).unwrap())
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
    audio.extend(std::iter::repeat(0.0).take(16000 * 2));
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
