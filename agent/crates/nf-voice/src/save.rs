//! Opt-in storage of utterances: a 16 kHz mono WAV per turn with a text sidecar holding what
//! the recognizer said and what the corrector made of it, so real speech can later be used
//! to compare recognizers. Off unless the config asks for it; the folder lives outside git.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::SAMPLE_RATE;

/// Write `samples` as `<dir>/<unix-ms>-t<turn>.wav` and `<same>.txt` with `raw` and `text`.
/// The folder is created private to the user (mode 0700 on Unix). Returns the WAV path.
pub fn save_utterance(
    dir: &Path,
    turn: u64,
    samples: &[f32],
    raw: &str,
    text: &str,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let stem = format!("{ms}-t{turn}");
    let wav = dir.join(format!("{stem}.wav"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&wav, spec).map_err(std::io::Error::other)?;
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        w.write_sample(v).map_err(std::io::Error::other)?;
    }
    w.finalize().map_err(std::io::Error::other)?;
    let mut f = std::fs::File::create(dir.join(format!("{stem}.txt")))?;
    writeln!(f, "raw: {raw}")?;
    writeln!(f, "text: {text}")?;
    Ok(wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_readable_wav_and_a_sidecar() {
        let dir = std::env::temp_dir().join(format!("nf-save-test-{}", std::process::id()));
        let samples: Vec<f32> = (0..1600).map(|i| (i as f32 / 100.0).sin() * 0.5).collect();
        let p = save_utterance(
            &dir,
            3,
            &samples,
            "open comment browser",
            "open Comet browser",
        )
        .unwrap();
        let back = crate::audio::load_wav_16k(&p).unwrap();
        assert_eq!(back.len(), 1600);
        assert!((back[100] - samples[100]).abs() < 1e-3);
        let txt = std::fs::read_to_string(p.with_extension("txt")).unwrap();
        assert!(txt.contains("raw: open comment browser") && txt.contains("text: open Comet"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
