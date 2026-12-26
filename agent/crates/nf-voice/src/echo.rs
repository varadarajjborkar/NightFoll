//! Takes what the computer plays out of what the microphone hears, before anything listens for
//! speech: a video no longer starts a sentence, keeps one open or stands in it, and what the user
//! says over it stays. With headphones there is no echo and nothing is done. The sound the
//! computer plays is only read, never changed.
//!
//! Two versions of the microphone come out. One is cleaned hard and tells when somebody speaks; it
//! also dents the voice. The other has only the echo that is known for certain taken out, and is
//! what the recogniser reads (`kalman.rs`). Nothing is done while nothing is played or
//! the microphone does not hear it. On real recordings with commands spoken over them this was right more
//! often than either alone (docs/research/echo.md).

use std::sync::Arc;

use sonora_aec3::block::Block;
use sonora_aec3::block_processor::BlockProcessor;
use sonora_aec3::config::EchoCanceller3Config;

use crate::audio::clock;
use crate::find_echo::FindEcho;
use crate::kalman::Kalman;
use crate::machine::{loudness, MachineSound, AUDIBLE};
use crate::timeline::Timeline;
use crate::SAMPLE_RATE;

/// The canceller works in blocks of 4 ms, and here on two at a time.
const BLOCK: usize = 64;
/// 8 ms.
pub const FRAME: usize = 2 * BLOCK;
/// The canceller counts in steps of 16-bit sound.
const STEPS: f32 = 32_768.0;
/// At first the copy runs this much ahead of the microphone: an echo must never come before its
/// sound.
const AHEAD: f64 = 0.020;
/// The copy comes from before the loudspeaker, so there is time in hand: once the delay of the echo
/// is known, the copy is put this close before it (6 ms, in samples) and no voice waits for it.
const BEFORE: i32 = 96;
/// Nearer than this or farther, it is put there.
const NEAR: i32 = 48;
const FAR: i32 = 200;
/// It is never moved further ahead than this: every bit of it is waited for.
const MOST: f64 = 0.12;
/// Frames with sound (3 s) in which a new way to lay the copy learns the room before it is used.
const LEARN: u32 = 375;
/// How long a frame waits for the copy of its moment.
const WAIT: f64 = 0.15;
/// The room and slow loudspeakers go on after the sound: the canceller stays on for as long.
const TAIL: f64 = 1.5;

/// An echo canceller for one microphone, 16 kHz mono.
pub struct EchoCanceller {
    core: BlockProcessor,
    played: Block,
    heard: Block,
    /// Rumble below the voice is taken out first; the last two samples in and out.
    low: [f32; 4],
}

impl Default for EchoCanceller {
    fn default() -> Self {
        // Most of its work would be the search for the delay, over half a second. `FindEcho` knows
        // the delay, so it looks at one stretch of 128 ms, on every eighth sample.
        let mut c = EchoCanceller3Config::default();
        c.delay.num_filters = 1;
        c.delay.down_sampling_factor = 8;
        Self::with(c)
    }
}

impl EchoCanceller {
    /// With other settings, for measurements.
    pub fn with(mut aec3: EchoCanceller3Config) -> Self {
        aec3.validate();
        Self {
            core: BlockProcessor::new(&aec3, SAMPLE_RATE as usize, 1, 1),
            played: Block::new(1, 1),
            heard: Block::new(1, 1),
            low: [0.0; 4],
        }
    }

    /// One frame: what was played, what was heard. Gives back what was heard, cleaned hard.
    pub fn frame(&mut self, played: &[f32], heard: &[f32]) -> [f32; FRAME] {
        let mut hard = [0.0; FRAME];
        for from in (0..FRAME).step_by(BLOCK) {
            let part = from..from + BLOCK;
            for (to, x) in self
                .played
                .view_mut(0, 0)
                .iter_mut()
                .zip(&played[part.clone()])
            {
                *to = x * STEPS;
            }
            // A second order high pass at 100 Hz.
            let [mut x1, mut x2, mut y1, mut y2] = self.low;
            for (to, x) in self
                .heard
                .view_mut(0, 0)
                .iter_mut()
                .zip(&heard[part.clone()])
            {
                let x = x * STEPS;
                let y = 0.972_613_9 * (x - 2.0 * x1 + x2) + 1.944_477_7 * y1 - 0.945_977_9 * y2;
                (x2, x1, y2, y1) = (x1, x, y1, y);
                *to = y;
            }
            self.low = [x1, x2, y1, y2];
            let full = heard[part.clone()].iter().any(|x| x.abs() > 0.99);
            self.core.buffer_render(&self.played);
            self.core
                .process_capture(false, full, None, &mut self.heard);
            for (to, x) in hard[part].iter_mut().zip(self.heard.view(0, 0)) {
                *to = (x / STEPS).clamp(-1.0, 1.0);
            }
        }
        hard
    }
}

/// One way to lay the copy against the microphone, with what was learnt of the room that way.
struct Laid {
    /// The copy runs this much ahead of the microphone.
    ahead: f64,
    /// Place in the copy that goes with the next frame, and how far it is off on average.
    copy: Option<i64>,
    off: f64,
    canceller: EchoCanceller,
    kalman: Kalman,
}

impl Laid {
    fn new(ahead: f64) -> Self {
        Self {
            ahead,
            copy: None,
            off: 0.0,
            canceller: EchoCanceller::default(),
            kalman: Kalman::new(),
        }
    }

    /// What was played at the time `t`; `None` while it may still come in.
    fn copy_of(&mut self, played: &MachineSound, t: f64, now: f64) -> Option<Vec<f32>> {
        let n = FRAME as i64;
        let (out, copy, off) = played.with(|line, live| {
            let silent = || Some((vec![0.0; FRAME], None, 0.0));
            let Some(want) = line.place(t + self.ahead).filter(|_| live) else {
                return silent();
            };
            let mut at = self.copy.unwrap_or(want.round() as i64);
            let mut off = self.off + (want - at as f64 - self.off) * 0.02;
            if (want - at as f64).abs() > 0.02 * f64::from(SAMPLE_RATE) {
                at = want.round() as i64;
                off = 0.0;
            } else if off.abs() > 1.5 {
                // The two clocks run apart: one sample now and then, too little to be noticed.
                at += off.signum() as i64;
                off -= off.signum();
            }
            if at + n > line.end() && now - t < WAIT {
                return None;
            }
            Some((line.read(at, FRAME), Some(at + n), off))
        })?;
        (self.copy, self.off) = (copy, off);
        Some(out)
    }

    /// The version for the ears and the one for the words.
    fn clean(&mut self, copy: &[f32], mic: &[f32]) -> ([f32; FRAME], [f32; FRAME]) {
        (
            self.canceller.frame(copy, mic),
            self.kalman.block(copy, mic),
        )
    }
}

/// Joins the microphone and the copy of what is played, which come in pieces of their own and run
/// on clocks of their own.
pub struct WithoutEcho {
    played: Arc<MachineSound>,
    mic: Timeline,
    /// Place of the next microphone sample to compare with the copy, and of the next to give out.
    next: i64,
    given: i64,
    laid: Laid,
    /// A better way to lay them, which learns the room beside the one in use, and for how many
    /// frames it has.
    coming: Option<(Laid, u32)>,
    find: FindEcho,
    /// When something was last played.
    loud: f64,
    /// What the user was told last: the echo is there, or it is not.
    told: Option<bool>,
}

impl WithoutEcho {
    /// For a microphone and the copy that goes with it.
    pub fn new(played: Arc<MachineSound>) -> Self {
        Self {
            played,
            mic: Timeline::new(10 * SAMPLE_RATE as usize),
            next: 0,
            given: 0,
            laid: Laid::new(AHEAD),
            coming: None,
            find: FindEcho::new(),
            loud: f64::MIN,
            told: None,
        }
    }

    /// Take in what the microphone heard, the first sample at the time `at`. Gives back what is
    /// ready: the version for the ears and the one for the words, equally long.
    pub fn push(&mut self, heard: &[f32], at: f64) -> (Vec<f32>, Vec<f32>) {
        self.push_when(heard, at, clock())
    }

    /// [`Self::push`] at a given time, for tests.
    pub fn push_when(&mut self, heard: &[f32], at: f64, now: f64) -> (Vec<f32>, Vec<f32>) {
        self.mic.push(heard, at);
        let n = FRAME as i64;
        let (mut ears, mut words) = (Vec::new(), Vec::new());
        let mut echo = self.find.there();
        while self.next + n <= self.mic.end() {
            let t = self.mic.time(self.next).unwrap_or(now);
            let Some(copy) = self.laid.copy_of(&self.played, t, now) else {
                break;
            };
            let mic = self.mic.read(self.next, FRAME);
            let sounds = loudness(&copy) > AUDIBLE;
            if sounds {
                if self.loud == f64::MIN {
                    eprintln!("what the Mac plays is known here now, and is not taken for you.");
                }
                self.loud = t;
            }
            echo = self.find.next(&copy, &mic);
            self.played.set_unheard(!echo);
            let clean = (echo && t - self.loud < TAIL).then(|| self.laid.clean(&copy, &mic));
            if clean.is_some() {
                self.learn(&mic, t, now, sounds);
            }
            self.settle(echo);
            if self.next >= self.given {
                match clean {
                    Some((hard, soft)) => {
                        ears.extend(hard);
                        words.extend(soft);
                    }
                    // Nothing to take out: not a sample is changed. What the canceller knows of
                    // the room it keeps.
                    None => {
                        ears.extend(&mic);
                        words.extend(&mic);
                    }
                }
                self.given = self.next + n;
            }
            self.next += n;
        }
        // While nothing is played, or it is not heard, the voice does not wait for the copy.
        let quiet = now - self.loud > TAIL && !self.played.sounds_now();
        if quiet || !echo {
            let all = (self.mic.end() - self.given) / n * n;
            let rest = self.mic.read(self.given, all as usize);
            self.given += all;
            ears.extend(&rest);
            words.extend(rest);
        }
        (ears, words)
    }

    /// Let the better way learn the room, and change over when it has.
    fn learn(&mut self, mic: &[f32], t: f64, now: f64, sounds: bool) {
        let Some((laid, frames)) = self.coming.as_mut() else {
            return;
        };
        if let Some(copy) = laid.copy_of(&self.played, t, now) {
            laid.clean(&copy, mic);
            *frames += u32::from(sounds);
        }
        if *frames >= LEARN {
            if let Some((laid, _)) = self.coming.take() {
                let moved = laid.ahead - self.laid.ahead;
                self.find.moved((moved * f64::from(SAMPLE_RATE)) as i32);
                self.laid = laid;
            }
        }
    }

    /// Keep the copy shortly before its echo, and say once what was found.
    fn settle(&mut self, echo: bool) {
        let delay = self.find.delay();
        if !echo {
            self.coming = None;
        }
        if let Some(d) = delay.filter(|d| (*d < NEAR || *d > FAR) && self.coming.is_none()) {
            let want = self.laid.ahead + f64::from(BEFORE - d) / f64::from(SAMPLE_RATE);
            let want = want.min(MOST);
            if (want - self.laid.ahead).abs() > 0.002 {
                self.coming = Some((Laid::new(want), 0));
            }
        }
        if self.told != Some(echo) && (delay.is_some() || !echo) {
            self.told = Some(echo);
            match delay {
                Some(d) => eprintln!(
                    "the microphone hears what the Mac plays ({:.0} ms later): I take it out.",
                    f64::from(d) / 16.0 - self.laid.ahead * 1000.0
                ),
                None => eprintln!("the microphone does not hear what the Mac plays."),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repeatable noise with a voice-like envelope.
    fn sound(seed: u64, n: usize) -> Vec<f32> {
        let mut x = seed;
        let mut low = 0.0f32;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let r = (x % 20_001) as f32 / 10_000.0 - 1.0;
                low += 0.35 * (r - low);
                let beat = (i as f32 / 16_000.0 * 3.0 * std::f32::consts::TAU).sin();
                0.25 * low * (0.55 + 0.45 * beat)
            })
            .collect()
    }

    /// Both streams as they come in real life: the copy in pieces of 512/3 samples with its own
    /// clock, late by a varying time; the microphone in pieces of 341, its clock off by `ppm`.
    fn run(played: &[f32], mic: &[f32], ppm: f64) -> (Vec<f32>, Vec<f32>) {
        run_early(played, mic, ppm, 0.0)
    }

    /// The same with a microphone whose times are `early` seconds before the truth.
    fn run_early(played: &[f32], mic: &[f32], ppm: f64, early: f64) -> (Vec<f32>, Vec<f32>) {
        let copy = Arc::new(MachineSound::default());
        let mut w = WithoutEcho::new(copy.clone());
        let (mut ears, mut words) = (Vec::new(), Vec::new());
        let mic_rate = 16_000.0 * (1.0 + ppm / 1e6);
        // A microphone whose clock is off takes more or fewer samples of the same second.
        let mic: Vec<f32> = (0..(mic.len() as f64 * mic_rate / 16_000.0) as usize)
            .map(|k| {
                let x = k as f64 * 16_000.0 / mic_rate;
                let (a, f) = (x as usize, x.fract() as f32);
                let at = |i: usize| mic.get(i).copied().unwrap_or(0.0);
                if ppm == 0.0 {
                    mic[k]
                } else {
                    at(a) * (1.0 - f) + at(a + 1) * f
                }
            })
            .collect();
        let (mut i, mut j) = (0usize, 0usize);
        while j + 341 <= mic.len() {
            let mic_ready = 100.0 + (j + 341) as f64 / mic_rate + 0.012;
            let late = 0.004 + 0.006 * ((i / 170 % 7) as f64 / 7.0);
            let copy_ready = 100.0 + (i + 170) as f64 / 16_000.0 + late;
            if i + 170 <= played.len() && copy_ready <= mic_ready {
                let shake = 0.0003 * ((i / 170 % 3) as f64 - 1.0);
                copy.push_at(&played[i..i + 170], 100.0 + i as f64 / 16_000.0 + shake);
                i += 170;
                continue;
            }
            let at = 100.0 + j as f64 / mic_rate - early;
            let (e, s) = w.push_when(&mic[j..j + 341], at, mic_ready);
            ears.extend(e);
            words.extend(s);
            j += 341;
        }
        (ears, words)
    }

    /// Played into a small room: 35 ms later, with some reflections.
    fn echo(x: &[f32]) -> Vec<f32> {
        let taps = [(560, 0.5f32), (640, -0.2), (901, 0.12), (1303, 0.07)];
        (0..x.len())
            .map(|i| {
                taps.iter()
                    .filter(|(d, _)| i >= *d)
                    .map(|(d, g)| g * x[i - d])
                    .sum()
            })
            .collect()
    }

    #[test]
    fn what_is_played_is_gone_and_a_voice_over_it_stays() {
        let played = sound(7, 16_000 * 12);
        let mut mic = echo(&played);
        let voice = sound(99, 16_000 * 2);
        let from = 16_000 * 9;
        for (m, v) in mic[from..].iter_mut().zip(&voice) {
            *m += v;
        }
        for ppm in [0.0, 80.0, -80.0] {
            let (ears, words) = run(&played, &mic, ppm);
            let part = |x: &[f32], a: usize, b: usize| loudness(&x[a * 16_000..b * 16_000]);
            let before = part(&mic, 6, 9);
            assert!(
                part(&ears, 6, 9) < before * 0.08,
                "{ppm}: {}",
                part(&ears, 6, 9) / before
            );
            assert!(
                part(&words, 6, 9) < before * 0.35,
                "{ppm}: {}",
                part(&words, 6, 9) / before
            );
            let kept = part(&words, 9, 11) / loudness(&voice);
            assert!((0.7..1.4).contains(&kept), "{ppm}: {kept}");
        }
    }

    #[test]
    fn times_that_do_not_fit_are_put_right() {
        // The echo seems to come 45 ms before its sound, and 300 ms after it (Bluetooth).
        let played = sound(7, 16_000 * 14);
        let mic = echo(&played);
        for early in [0.080, -0.265] {
            let (ears, _) = run_early(&played, &mic, 0.0, early);
            let end = ears.len() - 16_000 * 3;
            let left = loudness(&ears[end..]) / loudness(&mic[end..ears.len()]);
            assert!(left < 0.1, "{early}: {left}");
        }
    }

    #[test]
    fn nothing_slips_through_while_the_copy_is_laid_anew() {
        // 80 ms late: the copy is laid closer to its echo after some seconds, unnoticed.
        let played = sound(7, 16_000 * 14);
        let mic = echo(&played);
        let (ears, _) = run_early(&played, &mic, 0.0, -0.045);
        for s in 2..13 {
            let part = s * 16_000..(s + 1) * 16_000;
            let left = loudness(&ears[part.clone()]) / loudness(&mic[part]);
            assert!(left < 0.1, "second {s}: {left}");
        }
    }

    #[test]
    fn nothing_is_touched_while_nothing_is_played() {
        let mic = sound(5, 16_000 * 3);
        for played in [vec![0.0; mic.len()], Vec::new()] {
            let (ears, words) = run(&played, &mic, 0.0);
            assert!(ears.len() > mic.len() - 1600, "{}", ears.len());
            assert_eq!(ears[..], mic[..ears.len()]);
            assert_eq!(words[..], mic[..words.len()]);
        }
    }

    #[test]
    fn with_headphones_the_voice_is_left_alone() {
        // Something plays all the time and none of it is heard.
        let played = sound(3, 16_000 * 8);
        let mic: Vec<f32> = sound(5, played.len());
        let (ears, words) = run(&played, &mic, 0.0);
        let from = 16_000 * 4;
        assert_eq!(words[from..], mic[from..words.len()]);
        assert_eq!(ears[from..], mic[from..ears.len()]);
        // They come off: within three seconds the echo is known again.
        let mut mic = mic;
        let e = echo(&played);
        mic[from..].copy_from_slice(&e[from..]);
        let (ears, _) = run(&played, &mic, 0.0);
        let end = ears.len() - 16_000;
        assert!(loudness(&ears[end..]) < loudness(&mic[end..ears.len()]) * 0.2);
    }

    #[test]
    fn a_copy_that_stops_holds_nothing_up() {
        // The copy ends after a second: at most the wait is lost, and the voice comes through.
        let played = sound(3, 16_000);
        let mic = sound(5, 16_000 * 4);
        let (ears, words) = run(&played, &mic, 0.0);
        assert_eq!(ears.len(), words.len());
        assert!(ears.len() + 4000 > mic.len(), "{}", ears.len());
        let k = ears.len() - 8000;
        assert_eq!(words[k..], mic[k..k + 8000]);
    }
}
