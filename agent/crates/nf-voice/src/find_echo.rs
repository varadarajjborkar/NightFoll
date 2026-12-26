//! Whether the microphone hears what is played at all. With headphones it does not, and an echo
//! canceller that looks for an echo that is not there dents the voice instead. The kind of device
//! does not tell (a headphone can leak, a loudspeaker can be Bluetooth), the sound does: when the
//! microphone holds the played sound, moved by some time, the two agree at that one delay.
//!
//! Two voices can agree for a moment by chance, but each time at another delay. So a delay counts
//! only when it comes back in other sound. Measured on 40 real rooms and on commands spoken while
//! something else plays in headphones: found in 93 percent of the looks, and in 1 percent there.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::machine::{loudness, AUDIBLE};

/// What is compared at a time, a good second.
const PART: usize = 1 << 14;
const FFT: usize = PART * 2;
/// How often: while it is not known, while there is none, and once it is there.
const SEEK: usize = 4_000;
const NONE: usize = 8_000;
const KNOWN: usize = 16_000;
/// The longest delay looked at: half a second, for slow Bluetooth loudspeakers.
const LONGEST: usize = 8_000;
/// How much too early the microphone may seem to hear it, when the times of the two streams do not
/// mean the same moment.
const EARLY: usize = 4_000;
/// How far the best delay stands out from chance (in standard deviations) to be noted.
const CLEAR: f32 = 9.0;
/// Two delays this near (in samples) are the same.
const SAME: u32 = 16;
/// Samples after which the sound is other sound, and after which a delay is forgotten.
const OTHER: u64 = 16_000;
const OLD: u64 = 160_000;
/// Three seconds without an echo, while something was played, and it is taken for none.
const LOST: usize = 48_000;

/// Follows both streams, frame by frame.
pub(crate) struct FindEcho {
    played: Vec<f32>,
    heard: Vec<f32>,
    fresh: usize,
    every: usize,
    /// Samples since the last look that found it.
    without: usize,
    there: bool,
    now: u64,
    /// The delays that stood out, with the time they were seen at, and the one that came back.
    seen: Vec<(u64, i32)>,
    known: Option<i32>,
    to: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
}

impl FindEcho {
    pub(crate) fn new() -> Self {
        let mut p = RealFftPlanner::new();
        Self {
            played: vec![0.0; PART],
            heard: vec![0.0; PART],
            fresh: 0,
            every: SEEK,
            without: 0,
            // Until it is known: a video taken for the user does more harm than a dented word.
            there: true,
            now: 0,
            seen: Vec::new(),
            known: None,
            to: p.plan_fft_forward(FFT),
            back: p.plan_fft_inverse(FFT),
        }
    }

    /// The next frame of both, taken at the same time. Whether there is an echo.
    pub(crate) fn next(&mut self, played: &[f32], heard: &[f32]) -> bool {
        self.played.extend_from_slice(played);
        self.heard.extend_from_slice(heard);
        self.fresh += played.len();
        self.now += played.len() as u64;
        if self.fresh >= self.every {
            let extra = self.played.len().saturating_sub(PART);
            self.played.drain(..extra);
            self.heard.drain(..extra);
            // Silence tells nothing.
            if loudness(&self.played) > 2.0 * AUDIBLE {
                self.look(self.fresh);
            }
            self.fresh = 0;
        }
        self.there
    }

    pub(crate) fn there(&self) -> bool {
        self.there
    }

    /// How long after the copy the echo comes, in samples, once it is known.
    pub(crate) fn delay(&self) -> Option<i32> {
        self.known.filter(|_| self.there)
    }

    /// The copy was moved ahead by so many samples: the echo comes so much later now.
    pub(crate) fn moved(&mut self, by: i32) {
        self.known = self.known.map(|d| d + by);
        self.seen.clear();
        self.played.fill(0.0);
        self.heard.fill(0.0);
    }

    fn look(&mut self, step: usize) {
        let (clear, delay) = self.stands_out();
        let (now, near) = (self.now, |a: i32| a.abs_diff(delay) <= SAME);
        self.seen.retain(|(at, _)| now - at <= OLD);
        let back = clear > CLEAR
            && (self.known.is_some_and(near)
                || self
                    .seen
                    .iter()
                    .any(|(at, d)| now - at >= OTHER && near(*d)));
        if clear > CLEAR {
            self.seen.push((now, delay));
        }
        let was = self.there;
        if back {
            self.known = Some(delay);
            self.without = 0;
            self.there = true;
        } else {
            self.without += step;
            self.there &= self.without < LOST;
        }
        self.every = match (back, self.there) {
            (true, _) => KNOWN,
            (_, true) => SEEK,
            (_, false) => NONE,
        };
        if was != self.there {
            tracing::info!(
                there = self.there,
                delay_ms = delay / 16,
                "echo of the computer"
            );
        }
    }

    /// How far the best delay stands out, and that delay in samples.
    fn stands_out(&self) -> (f32, i32) {
        let spectrum = |x: &[f32]| {
            let mut v = x.to_vec();
            v.resize(FFT, 0.0);
            let mut out = self.to.make_output_vec();
            let _ = self.to.process(&mut v, &mut out);
            out
        };
        let (p, h) = (spectrum(&self.played), spectrum(&self.heard));
        // Every tone counts alike, as long as it was played at all.
        let top = p.iter().map(Complex::norm_sqr).fold(0.0f32, f32::max);
        let mut both: Vec<Complex<f32>> = p
            .iter()
            .zip(&h)
            .map(|(p, h)| {
                let c = h * p.conj();
                let n = c.norm();
                if p.norm_sqr() < top * 1e-6 || n <= f32::MIN_POSITIVE {
                    Complex::new(0.0, 0.0)
                } else {
                    c / n
                }
            })
            .collect();
        // The transform back wants these two without an imaginary part.
        both[0].im = 0.0;
        let last = both.len() - 1;
        both[last].im = 0.0;
        let mut at = self.back.make_output_vec();
        if self.back.process(&mut both, &mut at).is_err() {
            return (0.0, 0);
        }
        let chance = loudness(&at).max(f32::MIN_POSITIVE);
        // The end of the row holds what is heard before it is played.
        let early = (FFT - EARLY..FFT).map(|i| (i as i32 - FFT as i32, at[i]));
        let (delay, best) =
            (0..LONGEST)
                .map(|i| (i as i32, at[i]))
                .chain(early)
                .fold(
                    (0, 0.0f32),
                    |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
                );
        (best / chance, delay)
    }
}
