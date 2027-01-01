//! Turns timed sounds into smooth mouth movement.

use crate::mouth::{SHAPES, Shape};

/// One sound: when it starts and how long it lasts, in seconds.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub at: f32,
    pub long: f32,
    pub shape: Shape,
    /// 1 is normal; louder vowels open the mouth further.
    pub loud: f32,
}

/// How often the movement is stored, per second.
pub const RATE: f32 = 100.0;

pub struct Track {
    pub rows: Vec<[f32; SHAPES]>,
    /// Stressed moments (seconds, strength): a small nod and a lift of the eyebrows.
    pub beats: Vec<(f32, f32)>,
}

/// How firmly a sound keeps its shape against its neighbours, and how early the mouth gets
/// ready for it. Lips must really close for "B", while "K" takes the shape of the vowel next to it.
fn manner(shape: Shape) -> (f32, f32) {
    use Shape::*;
    match shape {
        Rest => (0.5, 0.06),
        Mbp => (22.0, 0.045),
        Fv => (8.0, 0.05),
        Th => (2.0, 0.05),
        Td => (0.7, 0.04),
        L => (0.9, 0.04),
        S => (1.5, 0.05),
        Sh => (2.0, 0.07),
        K => (0.35, 0.04),
        R => (0.9, 0.06),
        W => (2.5, 0.09),
        Aa => (1.3, 0.05),
        Ah => (0.8, 0.045),
        Eh => (1.0, 0.045),
        Ee => (1.2, 0.055),
        Oh => (1.4, 0.07),
        Oo => (1.6, 0.085),
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Track {
    pub fn new(sounds: &[Sound], seconds: f32) -> Self {
        let n = ((seconds + 0.4) * RATE) as usize + 2;
        let mut rows = vec![[0.0f32; SHAPES]; n];
        let mut sums = vec![0.0f32; n];
        for s in sounds {
            let (hold, lead) = manner(s.shape);
            let (start, stop) = (s.at - lead, s.at + s.long - if s.shape == Shape::Mbp { 0.0 } else { 0.02 });
            // The mouth moves into a sound while it leaves the one before.
            let edge = (0.03 + 0.3 * s.long).min(0.07);
            let first = ((start - edge) * RATE).max(0.0) as usize;
            let last = (((stop + edge) * RATE).max(0.0) as usize + 1).min(n - 1);
            for i in first..=last {
                let t = i as f32 / RATE;
                let w = hold * smooth((t - start + edge) / (2.0 * edge)) * smooth((stop - t + edge) / (2.0 * edge));
                sums[i] += w;
                // A quiet sound opens the mouth less: the rest of its share goes to the closed mouth.
                rows[i][s.shape as usize] += w * s.loud;
            }
        }
        for (row, sum) in rows.iter_mut().zip(sums) {
            row.iter_mut().for_each(|v| *v /= sum.max(0.5));
            row[Shape::Rest as usize] = 0.0;
        }
        Track { rows, beats: Vec::new() }
    }

    pub fn seconds(&self) -> f32 {
        (self.rows.len() - 1) as f32 / RATE
    }

    /// The mouth at one moment.
    pub fn at(&self, seconds: f32) -> [f32; SHAPES] {
        let x = (seconds * RATE).clamp(0.0, (self.rows.len() - 1) as f32);
        let (i, u) = (x as usize, x.fract());
        let (a, b) = (&self.rows[i], &self.rows[(i + 1).min(self.rows.len() - 1)]);
        std::array::from_fn(|k| a[k] * (1.0 - u) + b[k] * u)
    }

    /// How strongly a stressed moment acts now, 0 to 1.
    pub fn beat(&self, seconds: f32) -> f32 {
        self.beats.iter().map(|(t, k)| k * (-((seconds - t) / 0.15).powi(2)).exp()).fold(0.0, f32::max)
    }
}

/// How loud the sound is, in steps of 1/100 second, compared with the usual loudness of this voice.
pub fn loudness(samples: &[i16], rate: u32) -> Vec<f32> {
    let (step, half) = ((rate as f32 / RATE) as usize, rate as usize / 50);
    let level: Vec<f32> = (0..samples.len() / step.max(1))
        .map(|i| {
            let part = &samples[(i * step).saturating_sub(half)..(i * step + half).min(samples.len())];
            (part.iter().map(|s| (*s as f32).powi(2)).sum::<f32>() / part.len().max(1) as f32).sqrt()
        })
        .collect();
    let mut sorted = level.clone();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted.get(sorted.len() * 8 / 10).copied().unwrap_or(1.0).max(1.0);
    level.into_iter().map(|l| l / usual).collect()
}

/// Lets loud vowels open wider than quiet ones, and marks the stressed ones.
pub fn add_loudness(sounds: &mut [Sound], level: &[f32]) -> Vec<(f32, f32)> {
    use Shape::*;
    let mut peaks = Vec::new();
    for s in sounds.iter_mut().filter(|s| matches!(s.shape, Aa | Ah | Eh | Ee | Oh | Oo)) {
        let from = (s.at * RATE) as usize;
        let to = ((s.at + s.long) * RATE) as usize + 1;
        let loud = level.get(from..to.min(level.len())).unwrap_or(&[]).iter().copied().fold(0.0, f32::max);
        s.loud = (0.55 + 0.45 * loud).clamp(0.65, 1.15);
        peaks.push((s.at + s.long / 2.0, loud));
    }
    // The loudest vowel in every 0.9 seconds or so gets a small nod.
    let mut beats: Vec<(f32, f32)> = Vec::new();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (t, loud) in peaks {
        if loud > 0.9 && beats.iter().all(|b| (b.0 - t).abs() > 0.9) {
            beats.push((t, (loud - 0.6).clamp(0.3, 1.0)));
        }
    }
    beats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice;

    const LINE: &str = "Bob put five big blue boats by the warm pool, but Mary moved them before the show.";

    #[test]
    fn a_voice_gives_sound_and_times() {
        for name in voice::names().into_iter().take(3) {
            let start = std::time::Instant::now();
            let (clip, sounds) = voice::speak(LINE, &name, 0).unwrap();
            println!("{name}: {:.2} s of sound, {} mouth sounds, made in {} ms", clip.seconds(), sounds.len(), start.elapsed().as_millis());
            assert!(clip.seconds() > 3.0 && sounds.len() > if cfg!(windows) { 40 } else { 20 });
            assert!(sounds.windows(2).all(|w| w[1].at >= w[0].at));
            let last = sounds.last().unwrap();
            assert!((last.at + last.long - clip.seconds()).abs() < 0.06, "times do not fit the sound");
            // Lips really close for every B, P and M, and the mouth is shut at the end.
            let track = Track::new(&sounds, clip.seconds());
            let closes: Vec<f32> = sounds.iter().filter(|s| s.shape == Shape::Mbp)
                .map(|s| (0..=10).map(|k| track.at(s.at + s.long * k as f32 / 10.0)[Shape::Mbp as usize]).fold(0.0, f32::max)).collect();
            println!("   lips closed by: {closes:.2?}");
            // Windows names every sound; elsewhere they are found by listening, which misses a few.
            let enough = if cfg!(windows) { 10 } else { 5 };
            assert!(closes.len() >= enough && closes.iter().all(|c| *c > 0.93));
            assert!(track.at(track.seconds()).iter().sum::<f32>() < 0.01);
        }
    }
}
