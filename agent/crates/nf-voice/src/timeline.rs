//! Sound with its times: samples at 16 kHz in one row, although they come in pieces, stop for a
//! while or run on a clock that is a little off.

use std::collections::VecDeque;

use crate::SAMPLE_RATE;

const RATE: f64 = SAMPLE_RATE as f64;
/// A piece further off than this belongs elsewhere; nearer it is only the clock.
const GAP: f64 = 0.012;

/// The last seconds of a stream.
pub(crate) struct Timeline {
    samples: VecDeque<f32>,
    keep: usize,
    /// Place of the next sample, counted from the first one ever.
    end: i64,
    /// When the sample at `end` is due, followed slowly.
    due: Option<f64>,
}

impl Timeline {
    pub(crate) fn new(keep: usize) -> Self {
        Self {
            samples: VecDeque::new(),
            keep,
            end: 0,
            due: None,
        }
    }

    /// Take in a piece whose first sample is of the time `at`.
    pub(crate) fn push(&mut self, piece: &[f32], at: f64) {
        let off = self.due.map_or(0.0, |d| at - d);
        let due = match self.due {
            Some(d) if off.abs() < GAP => d + off * 0.02,
            // Nothing came for a while: it was silent.
            Some(_) if off > 0.0 => {
                let n = (off * RATE) as usize;
                self.add(std::iter::repeat_n(0.0, n.min(self.keep)));
                self.end += n.saturating_sub(self.keep) as i64;
                at
            }
            // The stream began again earlier than thought: the row goes on, with another clock.
            _ => at,
        };
        self.add(piece.iter().copied());
        self.due = Some(due + piece.len() as f64 / RATE);
    }

    fn add(&mut self, x: impl ExactSizeIterator<Item = f32>) {
        self.end += x.len() as i64;
        self.samples.extend(x);
        let extra = self.samples.len().saturating_sub(self.keep);
        self.samples.drain(..extra);
    }

    pub(crate) fn end(&self) -> i64 {
        self.end
    }

    /// The place of the sample of a time.
    pub(crate) fn place(&self, t: f64) -> Option<f64> {
        self.due.map(|d| self.end as f64 + (t - d) * RATE)
    }

    /// The time of a place.
    pub(crate) fn time(&self, place: i64) -> Option<f64> {
        self.due.map(|d| d - (self.end - place) as f64 / RATE)
    }

    /// `n` samples from a place on; zeros where there are none.
    pub(crate) fn read(&self, from: i64, n: usize) -> Vec<f32> {
        let first = self.end - self.samples.len() as i64;
        (from..from + n as i64)
            .map(|i| {
                usize::try_from(i - first)
                    .ok()
                    .and_then(|k| self.samples.get(k))
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect()
    }

    /// The last `n`, fewer when there are fewer.
    pub(crate) fn last(&self, n: usize) -> Vec<f32> {
        let from = self.samples.len().saturating_sub(n);
        self.samples.iter().skip(from).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pause_is_silence_and_a_shaky_clock_is_none() {
        let mut t = Timeline::new(100_000);
        t.push(&[1.0; 1600], 10.0);
        t.push(&[1.0; 1600], 10.1 + 0.002);
        assert_eq!(t.end(), 3200, "two milliseconds are no gap");
        t.push(&[1.0; 1600], 11.0);
        let p = t.place(11.0).unwrap().round() as i64;
        assert!((p - 16_000).abs() < 40, "{p}");
        assert_eq!(t.read(p + 10, 3), vec![1.0; 3]);
        assert_eq!(t.read(p - 4000, 3), vec![0.0; 3]);
        assert_eq!(t.read(t.end() - 1, 3), vec![1.0, 0.0, 0.0]);
    }

    #[test]
    fn only_the_last_part_is_kept() {
        let mut t = Timeline::new(1000);
        for i in 0..10 {
            t.push(&[i as f32; 500], f64::from(i) * 500.0 / RATE);
        }
        assert_eq!(t.end(), 5000);
        assert_eq!(t.read(3000, 1), vec![0.0], "too old");
        assert_eq!(t.read(4000, 1), vec![8.0]);
        t.push(&[1.0; 10], 1000.0);
        assert_eq!(t.last(11), [vec![0.0], vec![1.0; 10]].concat());
        assert!((t.place(1000.0).unwrap() - (t.end() - 10) as f64).abs() < 1.0);
    }
}
