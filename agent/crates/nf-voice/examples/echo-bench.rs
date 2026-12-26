//! Measurements for the echo canceller.
//! `echo-bench clean <variant>`: lines "mic.wav<TAB>played.wav<TAB>out.wav" on stdin.
//! `echo-bench live`: lines "mic.wav<TAB>played.wav<TAB>ears.wav<TAB>words.wav": both streams in the
//! pieces, with the lateness and the clocks (`PPM` apart) of real life, through `WithoutEcho`.
//! `echo-bench hear`: lines "ears.wav<TAB>from second[<TAB>words.wav]" on stdin; what the listening loop hears.

use std::io::BufRead;
use std::path::Path;
use std::sync::Arc;

use nf_voice::audio::load_wav_16k;
use nf_voice::echo::{EchoCanceller, WithoutEcho, FRAME};
use nf_voice::machine::MachineSound;
use nf_voice::npu::NpuRecognizer;
use nf_voice::{Mode, ModelPaths, TranscriptSource, VoiceConfig, VoiceEngine};
use sonora_aec3::config::EchoCanceller3Config;

async fn hear(engine: &VoiceEngine, x: &[f32], w: &[f32]) -> Vec<(String, Option<f32>, u64)> {
    let (session, mut stream) = engine.open().expect("session");
    for (c, w) in x.chunks(1600).zip(w.chunks(1600)) {
        session.feed_two(c, w).unwrap();
    }
    session.feed(&vec![0.0; 16_000 * 2]).unwrap();
    let t = tokio::spawn(async move {
        let mut v = Vec::new();
        while let Some(t) = stream.next().await {
            if t.is_final && !t.text.trim().is_empty() {
                v.push((t.text, t.confidence, t.start_ms));
            }
        }
        v
    });
    tokio::task::spawn_blocking(move || session.close())
        .await
        .unwrap();
    t.await.unwrap()
}

/// "name=number" settings, joined by commas.
fn variant(v: &str) -> EchoCanceller3Config {
    let mut c = EchoCanceller3Config::default();
    for kv in v.split(',').filter(|x| x.contains('=')) {
        let (k, n) = kv.split_once('=').unwrap();
        let n: f32 = n.parse().unwrap();
        let s = &mut c.suppressor;
        match k {
            // how much louder the echo may be before the voice is turned down
            "near" => {
                for m in [&mut s.nearend_tuning.mask_lf, &mut s.nearend_tuning.mask_hf] {
                    m.enr_transparent *= n;
                    m.enr_suppress *= n;
                }
            }
            "far" => {
                for m in [&mut s.normal_tuning.mask_lf, &mut s.normal_tuning.mask_hf] {
                    m.enr_transparent *= n;
                    m.enr_suppress *= n;
                }
            }
            "enr" => s.dominant_nearend_detection.enr_threshold = n,
            "snr" => s.dominant_nearend_detection.snr_threshold = n,
            "hold" => s.dominant_nearend_detection.hold_duration = n as i32,
            "trig" => s.dominant_nearend_detection.trigger_threshold = n as i32,
            "len" => {
                c.filter.refined.length_blocks = n as usize;
                c.filter.coarse.length_blocks = n as usize;
            }
            "hf" => s.high_bands_suppression.max_gain_during_echo = n,
            "filters" => c.delay.num_filters = n as usize,
            "down" => c.delay.down_sampling_factor = n as usize,
            "strength" => c.ep_strength.default_gain = n,
            "erle" => {
                c.erle.max_l = n;
                c.erle.max_h = n;
            }
            _ => panic!("{k}?"),
        }
    }
    c
}

fn save(path: &str, x: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for s in x {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
}

/// As it comes in while the program runs.
fn live(mic: &[f32], played: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let copy = Arc::new(MachineSound::default());
    let mut w = WithoutEcho::new(copy.clone());
    let (mut ears, mut words) = (Vec::new(), Vec::new());
    // A microphone whose clock is off takes more or fewer samples of the same second.
    let ppm: f64 = std::env::var("PPM").map_or(0.0, |v| v.parse().unwrap());
    let rate = 16_000.0 * (1.0 + ppm / 1e6);
    let mic: Vec<f32> = (0..(mic.len() as f64 * rate / 16_000.0) as usize)
        .map(|k| {
            let x = k as f64 * 16_000.0 / rate;
            let (a, f) = (x as usize, x.fract() as f32);
            let at = |i: usize| mic.get(i).copied().unwrap_or(0.0);
            at(a) * (1.0 - f) + at(a + 1) * f
        })
        .collect();
    let (mut held, mut pieces) = (0.0, 0.0);
    let (mut i, mut j) = (0usize, 0usize);
    while j + 341 <= mic.len() {
        let ready = 100.0 + (j + 341) as f64 / rate + 0.012;
        let late = 0.012 + 0.008 * ((i / 170 % 7) as f64 / 7.0);
        if i + 170 <= played.len() && 100.0 + (i + 170) as f64 / 16_000.0 + late <= ready {
            copy.push_at(&played[i..i + 170], 100.0 + i as f64 / 16_000.0);
            i += 170;
            continue;
        }
        let (e, s) = w.push_when(&mic[j..j + 341], 100.0 + j as f64 / rate, ready);
        ears.extend(e);
        words.extend(s);
        j += 341;
        held += (j - ears.len().min(j)) as f64;
        pieces += 1.0;
    }
    if std::env::var("HELD").is_ok() {
        println!("held back {:.0} ms on average", held / pieces / 16.0);
    }
    (ears, words)
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let lines = std::io::stdin().lock().lines().map(|l| l.unwrap());
    if a[0] == "clean" {
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            let mic = load_wav_16k(Path::new(f[0])).unwrap();
            let played = load_wav_16k(Path::new(f[1])).unwrap();
            let mut ec = EchoCanceller::with(variant(a.get(1).map_or("", |s| s)));
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(f[2], spec).unwrap();
            for (m, p) in mic
                .as_chunks::<FRAME>()
                .0
                .iter()
                .zip(played.as_chunks::<FRAME>().0)
            {
                for s in ec.frame(p, m) {
                    w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)
                        .unwrap();
                }
            }
            w.finalize().unwrap();
        }
        return;
    }
    if a[0] == "core" {
        // The canceller alone, with settings.
        let l = lines.into_iter().next().unwrap();
        let f: Vec<&str> = l.split('\t').collect();
        let mic = load_wav_16k(Path::new(f[0])).unwrap();
        let played = load_wav_16k(Path::new(f[1])).unwrap();
        for v in &a[1..] {
            let mut ec = EchoCanceller::with(variant(v));
            let t = std::time::Instant::now();
            for _ in 0..5 {
                for (m, p) in mic
                    .as_chunks::<FRAME>()
                    .0
                    .iter()
                    .zip(played.as_chunks::<FRAME>().0)
                {
                    std::hint::black_box(ec.frame(p, m));
                }
            }
            let share = t.elapsed().as_secs_f64() / (5.0 * mic.len() as f64 / 16_000.0);
            println!("{v}: {:.2} percent of one core", share * 100.0);
        }
        return;
    }
    if a[0] == "cost" {
        // Processor time for a second of sound, as a share of one core: talking over a video, a
        // video in headphones, and nothing played.
        let l = lines.into_iter().next().unwrap();
        let f: Vec<&str> = l.split('\t').collect();
        let mic = load_wav_16k(Path::new(f[0])).unwrap();
        let played = load_wav_16k(Path::new(f[1])).unwrap();
        let near: Vec<f32> = mic.iter().map(|_| 0.0).collect();
        for (name, m, p) in [
            ("loudspeaker", &mic, &played),
            ("headphones", &near, &played),
            ("nothing plays", &mic, &near),
        ] {
            let t = std::time::Instant::now();
            for _ in 0..5 {
                live(m, p);
            }
            let share = t.elapsed().as_secs_f64() / (5.0 * m.len() as f64 / 16_000.0);
            println!("{name}: {:.2} percent of one core", share * 100.0);
        }
        return;
    }
    if a[0] == "live" {
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            let mic = load_wav_16k(Path::new(f[0])).unwrap();
            let (e, w) = live(&mic, &load_wav_16k(Path::new(f[1])).unwrap());
            save(f[2], &e);
            save(f[3], &w);
        }
        return;
    }
    let models = Path::new(&std::env::var("HOME").unwrap()).join("nightfoll-data/voice/models");
    let mut cfg = VoiceConfig::new(ModelPaths::from_dir(&models));
    cfg.mode = Mode::Auto;
    cfg.partial_interval_ms = 0;
    let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
    if let Some(v) = num("PREROLL") {
        cfg.preroll_ms = v as u64;
    }
    if let Some(v) = num("VAD") {
        cfg.vad_threshold = v;
    }
    let (p, m) = NpuRecognizer::find(&models).expect("speech model");
    let rec = Arc::new(NpuRecognizer::new(&cfg, &p, &m).expect("start"));
    let engine = VoiceEngine::with_backend(cfg, rec);
    for l in lines {
        let f: Vec<&str> = l.split('\t').collect();
        let (path, from) = (f[0], f[1]);
        let x = load_wav_16k(Path::new(path)).unwrap();
        let w = f
            .get(2)
            .map_or_else(|| x.clone(), |p| load_wav_16k(Path::new(p)).unwrap());
        let from = ((from.parse::<f32>().unwrap() * 16_000.0) as usize).min(x.len());
        let v = hear(&engine, &x[from..], &w[from..]).await;
        println!(
            "{}",
            serde_json::json!({"file": path,
                "heard": v.iter().map(|x| &x.0).collect::<Vec<_>>(),
                "sure": v.iter().map(|x| x.1).collect::<Vec<_>>(),
                "start": v.iter().map(|x| x.2).collect::<Vec<_>>()})
        );
    }
}
