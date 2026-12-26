//! What a loudspeaker and a room do to the played sound, followed by a Kalman filter in the
//! frequency domain, in parts (after Kuech, Mabande and Enzner, "State-space architecture of the
//! partitioned-block-based acoustic echo controller", ICASSP 2014; written from the equations).
//!
//! The room is a state that is known with some uncertainty for every tone. Each new block says a
//! little about it, and how much it is believed is the uncertainty of the room against the power of
//! everything that is not echo. So a voice over the sound does not spoil what is known, with no
//! rule that has to notice it. Only the echo that follows from the played sound is taken out: the
//! voice itself is not touched, and nothing is held back.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Samples at a time, 8 ms.
pub(crate) const PART: usize = 128;
/// Parts of the room that are followed: 128 ms.
const PARTS: usize = 16;
const TONES: usize = PART + 1;
/// How steady a room is from one block to the next.
const STEADY: f32 = 0.9998;
/// How slowly the power of the voice and the noise is followed.
const SLOW: f32 = 0.7;
/// Parts per block whose answer is cut to its length (each one in turn).
const CUT: usize = 4;

type C = Complex<f32>;

pub(crate) struct Kalman {
    room: Vec<[C; TONES]>,
    unsure: Vec<[f32; TONES]>,
    /// The played sound, one spectrum for each part, the newest at `newest`.
    played: Vec<[C; TONES]>,
    newest: usize,
    other: [f32; TONES],
    last: [f32; 2 * PART],
    turn: usize,
    to: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
}

impl Kalman {
    pub(crate) fn new() -> Self {
        let mut p = RealFftPlanner::new();
        let none = C::new(0.0, 0.0);
        Self {
            room: vec![[none; TONES]; PARTS],
            unsure: vec![[1.0; TONES]; PARTS],
            played: vec![[none; TONES]; PARTS],
            newest: 0,
            other: [1e-3; TONES],
            last: [0.0; 2 * PART],
            turn: 0,
            to: p.plan_fft_forward(2 * PART),
            back: p.plan_fft_inverse(2 * PART),
        }
    }

    fn spectrum(&self, x: &mut [f32; 2 * PART]) -> [C; TONES] {
        let mut out = [C::new(0.0, 0.0); TONES];
        let _ = self.to.process(x, &mut out);
        out
    }

    fn sound(&self, x: &mut [C; TONES]) -> [f32; 2 * PART] {
        x[0].im = 0.0;
        x[PART].im = 0.0;
        let mut out = [0.0; 2 * PART];
        let _ = self.back.process(x, &mut out);
        out.map(|v| v / (2 * PART) as f32)
    }

    /// The next block: what was played, what was heard. Gives back what was heard without the echo.
    pub(crate) fn block(&mut self, played: &[f32], heard: &[f32]) -> [f32; PART] {
        self.last.copy_within(PART.., 0);
        self.last[PART..].copy_from_slice(played);
        self.newest = (self.newest + PARTS - 1) % PARTS;
        self.played[self.newest] = self.spectrum(&mut self.last.clone());

        // The echo that is expected.
        let mut echo = [C::new(0.0, 0.0); TONES];
        for (i, room) in self.room.iter().enumerate() {
            let x = &self.played[(self.newest + i) % PARTS];
            for ((e, w), x) in echo.iter_mut().zip(room).zip(x) {
                *e += w * x;
            }
        }
        let echo = self.sound(&mut echo);
        let mut out = [0.0; PART];
        for ((o, h), e) in out.iter_mut().zip(heard).zip(&echo[PART..]) {
            *o = h - e;
        }

        // What it was wrong by, and how much of that is the room.
        let mut wrong = [0.0; 2 * PART];
        wrong[PART..].copy_from_slice(&out);
        let wrong = self.spectrum(&mut wrong);
        let mut whole = [1e-9f32; TONES];
        for (k, w) in whole.iter_mut().enumerate() {
            self.other[k] = SLOW * self.other[k] + (1.0 - SLOW) * wrong[k].norm_sqr();
            *w += self.other[k];
        }
        for (i, unsure) in self.unsure.iter().enumerate() {
            let x = &self.played[(self.newest + i) % PARTS];
            for ((w, p), x) in whole.iter_mut().zip(unsure).zip(x) {
                *w += 0.5 * p * x.norm_sqr();
            }
        }
        for i in 0..PARTS {
            let x = &self.played[(self.newest + i) % PARTS];
            for k in 0..TONES {
                let gain = self.unsure[i][k] / whole[k];
                self.room[i][k] = (self.room[i][k] + x[k].conj() * wrong[k] * gain) * STEADY;
                let left = 1.0 - 0.5 * gain * x[k].norm_sqr();
                self.unsure[i][k] = (STEADY * STEADY * left * self.unsure[i][k]
                    + (1.0 - STEADY * STEADY) * self.room[i][k].norm_sqr())
                .max(1e-10);
            }
        }
        // A part answers for its own 8 ms only.
        for _ in 0..CUT {
            self.turn = (self.turn + 1) % PARTS;
            let mut t = self.sound(&mut self.room[self.turn].clone());
            t[PART..].fill(0.0);
            self.room[self.turn] = self.spectrum(&mut t);
        }
        out
    }
}
