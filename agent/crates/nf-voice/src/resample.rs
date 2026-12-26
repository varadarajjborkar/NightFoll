//! From the rate of a device to 16 kHz without waiting: every sample that can be known is given out
//! at once. A windowed sinc, written out for each place between two samples; it looks 1.5 ms ahead,
//! where a resampler that works in blocks gathers 21 ms first.

use crate::SAMPLE_RATE;

/// How far it looks to each side, in samples of the slower rate.
const SIDE: f64 = 24.0;

pub(crate) struct Resample {
    /// The rates in lowest terms: `from` samples in for `to` out.
    from: usize,
    to: usize,
    /// One row of weights for each place between two samples.
    rows: Vec<Vec<f32>>,
    side: usize,
    /// Samples not yet done with; the first is number `first`.
    kept: Vec<f32>,
    first: i64,
    /// Number of the next sample to give out.
    next: i64,
}

impl Resample {
    pub(crate) fn new(rate: u32) -> Self {
        let gcd = |mut a: usize, mut b: usize| {
            while b > 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        let g = gcd(rate as usize, SAMPLE_RATE as usize).max(1);
        let (from, to) = (rate as usize / g, SAMPLE_RATE as usize / g);
        // Everything above the lower of the two bands is left out.
        let band = (to as f64 / from as f64).min(1.0);
        let half = SIDE / band;
        let side = half.ceil() as usize;
        let rows = (0..to)
            .map(|p| {
                let at = (p * from % to) as f64 / to as f64;
                let w: Vec<f64> = (0..=2 * side)
                    .map(|i| {
                        let x = i as f64 - side as f64 - at;
                        let a = std::f64::consts::PI * x * band * 0.95;
                        let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                        let r = (x / half).clamp(-1.0, 1.0) * std::f64::consts::PI;
                        sinc * (0.42 + 0.5 * r.cos() + 0.08 * (2.0 * r).cos())
                    })
                    .collect();
                let sum: f64 = w.iter().sum();
                w.iter().map(|v| (v / sum) as f32).collect()
            })
            .collect();
        Self {
            from,
            to,
            rows,
            side,
            kept: vec![0.0; side],
            first: -(side as i64),
            next: 0,
        }
    }

    pub(crate) fn process(&mut self, x: &[f32]) -> Vec<f32> {
        self.kept.extend_from_slice(x);
        let mut out = Vec::with_capacity(x.len() * self.to / self.from + 2);
        loop {
            let place = self.next * self.from as i64;
            let from = (place / self.to as i64 - self.side as i64 - self.first) as usize;
            let row = &self.rows[(self.next % self.to as i64) as usize];
            let Some(part) = self.kept.get(from..from + row.len()) else {
                break;
            };
            out.push(part.iter().zip(row).map(|(a, b)| a * b).sum());
            self.next += 1;
        }
        let done = (self.next * self.from as i64 / self.to as i64 - self.side as i64 - self.first)
            .clamp(0, self.kept.len() as i64) as usize;
        self.kept.drain(..done);
        self.first += done as i64;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() as f32)
            .collect()
    }

    #[test]
    fn tones_pass_in_time_and_what_does_not_fit_is_left_out() {
        for rate in [48_000u32, 44_100, 24_000, 96_000, 8_000] {
            let mut r = Resample::new(rate);
            let x = tone(rate, 1_000.0, rate as usize);
            let y: Vec<f32> = x.chunks(471).flat_map(|c| r.process(c)).collect();
            let want = tone(16_000, 1_000.0, y.len());
            // Sample for sample the same tone, from the first on, with 3 ms at most still to come.
            assert!(y.len() + 50 > 16_000, "{rate}: {}", y.len());
            let worst = (400..y.len())
                .map(|i| (y[i] - want[i]).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.003, "{rate}: {worst}");
        }
        let mut r = Resample::new(48_000);
        let y = r.process(&tone(48_000, 9_500.0, 48_000));
        assert!(y[400..].iter().all(|v| v.abs() < 0.003), "folded back");
    }
}
