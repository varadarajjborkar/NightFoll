//! voice-demo: print partial and final transcripts live, with latency.
//!
//! File driven (no microphone, no audio output):
//!   cargo run --release --example voice-demo -- --models ~/nightfoll-data/voice/models --wav clip.wav
//!     [--model parakeet-v3-int8 | --sidecar http://127.0.0.1:8765] [--mode ptt|auto] [--realtime] [--lexicon "Chrome,Slack,WhatsApp"] [--threads 3]
//!
//! Microphone (needs mic permission; run it yourself, Enter toggles push-to-talk in ptt mode):
//!   cargo run --release --example voice-demo -- --models ~/nightfoll-data/voice/models --mic

use std::path::PathBuf;
use std::time::{Duration, Instant};

use nf_voice::audio::load_wav_16k;
use nf_voice::{
    Lexicon, Mode, ModelPaths, TranscriptSource, VoiceConfig, VoiceEngine, SAMPLE_RATE,
};

struct Args {
    models: PathBuf,
    wav: Vec<PathBuf>,
    mode: Mode,
    realtime: bool,
    lexicon: Vec<String>,
    threads: i32,
    mic: bool,
    model: String,
    sidecar: Option<String>,
}

fn parse() -> Args {
    let mut a = Args {
        models: PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join("nightfoll-data/voice/models"),
        wav: vec![],
        mode: Mode::PushToTalk,
        realtime: false,
        lexicon: vec![],
        threads: 3,
        mic: false,
        model: "parakeet-v3-int8".into(),
        sidecar: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--models" => a.models = it.next().expect("--models DIR").into(),
            "--model" => a.model = it.next().expect("--model DIRNAME"),
            "--sidecar" => a.sidecar = Some(it.next().expect("--sidecar URL")),
            "--wav" => a.wav.push(it.next().expect("--wav FILE").into()),
            "--mode" => {
                a.mode = if it.next().as_deref() == Some("auto") {
                    Mode::Auto
                } else {
                    Mode::PushToTalk
                }
            }
            "--realtime" => a.realtime = true,
            "--lexicon" => {
                a.lexicon = it
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .collect()
            }
            "--threads" => a.threads = it.next().and_then(|s| s.parse().ok()).unwrap_or(3),
            "--mic" => a.mic = true,
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

#[tokio::main]
async fn main() {
    let a = parse();
    let mut cfg = VoiceConfig::new(ModelPaths::with_model(&a.models, &a.model));
    cfg.mode = a.mode;
    cfg.threads = a.threads;
    let t0 = Instant::now();
    let mut engine = match &a.sidecar {
        Some(url) => {
            let b = nf_voice::stt::HttpBackend::new(url).expect("sidecar");
            VoiceEngine::with_backend(cfg, std::sync::Arc::new(b))
        }
        None => VoiceEngine::new(cfg).expect("load models"),
    };
    if !a.lexicon.is_empty() {
        engine = engine.with_lexicon(Lexicon::new(&a.lexicon));
    }
    eprintln!("models loaded in {} ms", t0.elapsed().as_millis());

    if a.mic {
        run_mic(engine, a.mode).await;
        return;
    }
    if a.wav.is_empty() {
        eprintln!("give --wav FILE (repeatable) or --mic");
        return;
    }
    for path in &a.wav {
        let mut audio = load_wav_16k(path).expect("read wav");
        let speech_ms = audio.len() * 1000 / SAMPLE_RATE as usize;
        if a.mode == Mode::Auto {
            audio.extend(std::iter::repeat(0.0).take(SAMPLE_RATE as usize * 2));
            // trailing silence for the endpoint
        }
        println!("== {} ({} ms audio)", path.display(), speech_ms);
        let (session, mut stream) = engine.open().expect("open session");
        let started = Instant::now();
        let printer = tokio::spawn(async move {
            let mut finals = 0;
            while let Some(t) = stream.next().await {
                let at = started.elapsed().as_millis();
                if t.is_final {
                    println!(
                        "  [+{at:>5} ms] FINAL   turn {} {:>5}..{:<5} ms  decode {:>4} ms  endpoint wait {:>4} ms  conf {}  \"{}\"",
                        t.turn, t.start_ms, t.end_ms, t.latency_ms, t.endpoint_wait_ms,
                        t.confidence.map(|c| format!("{c:.2}")).unwrap_or("-".into()), t.text
                    );
                    finals += 1;
                } else {
                    println!(
                        "  [+{at:>5} ms] partial turn {} {:>5}..{:<5} ms  decode {:>4} ms  \"{}\"",
                        t.turn, t.start_ms, t.end_ms, t.latency_ms, t.text
                    );
                }
            }
            finals
        });
        if a.mode == Mode::PushToTalk {
            session.start_turn().unwrap();
        }
        for chunk in audio.chunks(1600) {
            session.feed(chunk).unwrap();
            if a.realtime {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        if a.mode == Mode::PushToTalk {
            session.release().unwrap();
        }
        session.close();
        let finals = printer.await.unwrap();
        println!(
            "  total wall {} ms, finals {}",
            started.elapsed().as_millis(),
            finals
        );
    }
}

#[cfg(feature = "mic")]
async fn run_mic(engine: VoiceEngine, mode: Mode) {
    use nf_voice::audio::MicCapture;
    let (session, mut stream) = engine.open().expect("open session");
    let (tx, rx) = std::sync::mpsc::channel();
    let _mic = MicCapture::start(tx).expect("open microphone");
    let session = std::sync::Arc::new(session);
    let s2 = session.clone();
    std::thread::spawn(move || {
        for chunk in rx {
            if s2.feed(&chunk).is_err() {
                break;
            }
        }
    });
    if mode == Mode::PushToTalk {
        let s3 = session.clone();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            let mut down = false;
            eprintln!("Enter = start talking, Enter again = stop");
            while stdin.read_line(&mut line).is_ok() {
                line.clear();
                down = !down;
                let _ = if down { s3.start_turn() } else { s3.release() };
            }
        });
    } else {
        eprintln!("listening (auto mode), Ctrl-C to quit");
    }
    let t0 = Instant::now();
    while let Some(t) = stream.next().await {
        println!(
            "[+{} ms] {} \"{}\" (decode {} ms)",
            t0.elapsed().as_millis(),
            if t.is_final { "FINAL  " } else { "partial" },
            t.text,
            t.latency_ms
        );
    }
}

#[cfg(not(feature = "mic"))]
async fn run_mic(_: VoiceEngine, _: Mode) {
    eprintln!("built without the `mic` feature");
}
