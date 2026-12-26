//! What the computer itself plays is no request. A video that says "thirty two thousand" was taken
//! for the user (demo of 26 December). A copy of what is played comes in beside the microphone; when
//! a sentence was heard while something played, the same moment of the copy is transcribed too, and
//! a sentence that is in it was not said by anybody in the room. Nothing about the sound is changed.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::audio::{clock, To16kMono};
use crate::timeline::Timeline;

const RATE: usize = 16_000;
/// How much of the copy is kept.
const KEEP: usize = 45 * RATE;
/// Louder than this something is playing.
pub(crate) const AUDIBLE: f32 = 0.0005;

/// The last seconds of what the computer played, 16 kHz mono, with their times.
pub struct MachineSound {
    inner: Mutex<Inner>,
    /// The microphone does not hear it: nothing of it can have been taken for the user.
    unheard: AtomicBool,
}

struct Inner {
    line: Timeline,
    /// When the last of them came in.
    at: Option<Instant>,
}

impl Default for MachineSound {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                line: Timeline::new(KEEP),
                at: None,
            }),
            unheard: AtomicBool::new(false),
        }
    }
}

pub(crate) fn loudness(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

impl MachineSound {
    /// Take in what was just played, the first sample of it at the time `at` ([`clock`]).
    pub fn push_at(&self, samples: &[f32], at: f64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.line.push(samples, at);
        g.at = Some(Instant::now());
    }

    /// Take in what was played up to now.
    pub fn push(&self, samples: &[f32]) {
        self.push_at(samples, clock() - samples.len() as f64 / RATE as f64);
    }

    /// Whether the newest tenth of a second of it can be heard.
    pub(crate) fn sounds_now(&self) -> bool {
        self.with(|l, live| live && loudness(&l.last(RATE / 10)) > AUDIBLE)
    }

    pub(crate) fn set_unheard(&self, unheard: bool) {
        self.unheard.store(unheard, Ordering::Relaxed);
    }

    /// Whether what was played may be in what the microphone gave.
    pub fn may_be_heard(&self) -> bool {
        !self.unheard.load(Ordering::Relaxed)
    }

    pub(crate) fn with<T>(&self, f: impl FnOnce(&Timeline, bool) -> T) -> T {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let live = g.at.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        f(&g.line, live)
    }

    /// The last `len` of it, when anything in it could be heard. A copy that stopped coming in is old.
    pub fn recent(&self, len: Duration) -> Option<Vec<f32>> {
        let n = (len.as_secs_f32() * RATE as f32) as usize;
        let out = self.with(|l, live| live.then(|| l.last(n)))?;
        // One loud half second is enough, however long the rest is silent.
        let heard = out.chunks(RATE / 2).any(|c| loudness(c) > AUDIBLE);
        heard.then_some(out)
    }

    /// Read the records of `nf-exec-mac --mac-sound` until they end. Each holds "NFMS", the number
    /// of samples, the rate, and in nanoseconds of the sender's clock when the first sample was
    /// played and when the record was written.
    pub fn follow(&self, mut from: impl Read) {
        let mut head = [0u8; 32];
        let mut rs: Option<(f64, To16kMono)> = None;
        // The sender's clock against ours: a record can come late, never early.
        let mut behind = f64::MAX;
        while from.read_exact(&mut head).is_ok() {
            let u64_at = |i: usize| u64::from_le_bytes(head[i..i + 8].try_into().unwrap_or([0; 8]));
            let n = u32::from_le_bytes(head[4..8].try_into().unwrap_or([0; 4])) as usize;
            if &head[..4] != b"NFMS" || n > 1 << 20 {
                tracing::warn!("the copy of the sound is not in the form it should have");
                return;
            }
            let rate = f64::from_bits(u64_at(8));
            let mut body = vec![0u8; n * 4];
            if from.read_exact(&mut body).is_err() {
                return;
            }
            behind = behind.min(clock() - u64_at(24) as f64 / 1e9);
            let x: Vec<f32> = body
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
            if rs.as_ref().is_none_or(|(r, _)| *r != rate) {
                rs = To16kMono::new(rate as u32, 1).ok().map(|r| (rate, r));
            }
            let Some((_, r)) = rs.as_mut() else { return };
            let (out, at) = r.process_at(&x, u64_at(16) as f64 / 1e9 + behind);
            if !out.is_empty() {
                self.push_at(&out, at);
            }
        }
    }
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty() && !matches!(*w, "uh" | "um" | "the" | "a"))
        .map(str::to_string)
        .collect()
}

/// Whether what was heard is what the computer said: most of its words, in their order. A short
/// sentence has to be in it as a whole, for "stop" may be in any video.
pub fn is_the_machine(heard: &str, played: &str) -> bool {
    let (h, p) = (words(heard), words(played));
    if h.is_empty() || p.is_empty() {
        return false;
    }
    if h.len() <= 3 {
        return p.windows(h.len()).any(|w| w == h) && (h.len() > 1 || p.len() == 1);
    }
    // The longest run of common words, with gaps.
    let mut row = vec![0usize; p.len() + 1];
    for a in &h {
        let mut diagonal = 0;
        for (j, b) in p.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if a == b {
                diagonal + 1
            } else {
                above.max(row[j])
            };
            diagonal = above;
        }
    }
    row[p.len()] * 10 >= h.len() * 7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_video_says_is_not_the_user() {
        let video = "and the price went up to thirty two thousand dollars in only one year";
        assert!(is_the_machine("Thirty two thousand.", video));
        assert!(is_the_machine(
            "The price went up to 32 thousand dollars in one year",
            video
        ));
        // Said over it.
        for t in [
            "Could you please scroll down?",
            "Scroll down.",
            "stop",
            "open the price list",
        ] {
            assert!(!is_the_machine(t, video), "{t}");
        }
        assert!(!is_the_machine("scroll down", ""));
    }

    #[test]
    fn silence_and_an_old_copy_say_nothing() {
        let m = MachineSound::default();
        assert!(m.recent(Duration::from_secs(3)).is_none());
        m.push(&vec![0.0; RATE * 3]);
        assert!(m.recent(Duration::from_secs(3)).is_none());
        m.push(&vec![0.1; RATE]);
        // (the second piece comes at once here: it is placed where its own time says)
        assert_eq!(
            m.recent(Duration::from_secs(2)).map(|v| v.len()),
            Some(RATE * 2)
        );
    }

    #[test]
    fn records_are_read_and_placed_in_time() {
        let m = MachineSound::default();
        let mut b: Vec<u8> = Vec::new();
        for i in 0..100u64 {
            b.extend(b"NFMS");
            b.extend(480u32.to_le_bytes());
            b.extend(48_000f64.to_bits().to_le_bytes());
            b.extend((5_000_000_000 + i * 10_000_000).to_le_bytes());
            b.extend((5_020_000_000 + i * 10_000_000).to_le_bytes());
            let v: f32 = if i >= 50 { 0.3 } else { 0.0 };
            for _ in 0..480 {
                b.extend(v.to_le_bytes());
            }
        }
        m.follow(&b[..]);
        let got = m.with(|l, _| l.last(RATE));
        assert!((15_000..=16_000).contains(&got.len()), "{}", got.len());
        // Half a second of silence, then sound.
        let first = got.iter().position(|s| *s > 0.15).unwrap();
        assert!((7_900..8_200).contains(&first), "{first}");
        // Something else on the line ends it, without harm.
        MachineSound::default().follow(&[7u8; 100][..]);
    }
}
