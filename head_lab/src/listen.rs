//! Finds the mouth movement in a recording: listens for 17 kinds of sound, 100 times a second.
//! The small network was taught with Windows' own voices (see `teach_listen.py`); nothing is sent anywhere.

use crate::mouth::{ALL, SHAPES, Shape};
use crate::speech::{RATE, Sound};

const HZ: usize = 16000;
const STEP: usize = HZ / RATE as usize;
const WINDOW: usize = 400;
const FFT: usize = 512;
const BANDS: usize = 32;
/// The bands, and how loud the moment is.
pub const FEATURES: usize = BANDS + 1;
/// The network also hears this many moments before and after.
pub const AROUND: usize = 7;

/// Changes the rate of a sound to 16000 per second, after removing what would not fit.
pub fn to_16k(samples: &[i16], rate: u32) -> Vec<f32> {
    let ratio = rate as f64 / HZ as f64;
    let n = (samples.len() as f64 / ratio) as usize;
    let reach = 12.0 * ratio.max(1.0);
    (0..n)
        .map(|i| {
            let at = i as f64 * ratio;
            let (from, to) = ((at - reach).ceil().max(0.0) as usize, ((at + reach) as usize).min(samples.len() - 1));
            let (mut sum, mut total) = (0.0, 0.0);
            for (k, s) in samples.iter().enumerate().take(to + 1).skip(from) {
                let d = (k as f64 - at) / ratio.max(1.0);
                let wave = if d.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d) };
                let w = wave * (0.5 + 0.5 * (std::f64::consts::PI * d / 12.0).cos());
                sum += w * *s as f64;
                total += w;
            }
            (sum / total) as f32
        })
        .collect()
}

fn fft(re: &mut [f32; FFT], im: &mut [f32; FFT]) {
    let mut j = 0;
    for i in 1..FFT {
        let mut bit = FFT >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= FFT {
        let angle = -std::f32::consts::TAU / size as f32;
        for start in (0..FFT).step_by(size) {
            for k in 0..size / 2 {
                let (s, c) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + size / 2);
                let (r, i) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                (re[a], im[a]) = (re[a] + r, im[a] + i);
            }
        }
        size *= 2;
    }
}

/// What the network hears. `throat` stretches the tone scale, to imitate longer or shorter throats.
pub fn features(sound: &[f32], throat: f32) -> Vec<[f32; FEATURES]> {
    let mel = |f: f32| 1127.0 * (1.0 + f / 700.0).ln();
    let (low, high) = (mel(90.0), mel(7200.0));
    let width = (high - low) / (BANDS + 1) as f32;
    let place: Vec<f32> = (0..FFT / 2).map(|k| (mel(k as f32 * HZ as f32 / FFT as f32 * throat) - low) / width).collect();
    let mut rows: Vec<[f32; FEATURES]> = (0..sound.len() / STEP)
        .map(|i| {
            let (mut re, mut im) = ([0.0; FFT], [0.0; FFT]);
            let start = (i * STEP + STEP / 2) as isize - WINDOW as isize / 2;
            let get = |k: isize| if k < 0 { 0.0 } else { sound.get(k as usize).copied().unwrap_or(0.0) };
            for (k, v) in re.iter_mut().enumerate().take(WINDOW) {
                let at = start + k as isize;
                let window = 0.5 - 0.5 * (std::f32::consts::TAU * k as f32 / WINDOW as f32).cos();
                *v = (get(at) - 0.95 * get(at - 1)) * window;
            }
            fft(&mut re, &mut im);
            let mut row = [0.0f32; FEATURES];
            for (k, p) in place.iter().enumerate() {
                let power = re[k] * re[k] + im[k] * im[k];
                let band = p.floor();
                let u = p - band;
                for (b, w) in [(band as isize - 1, 1.0 - u), (band as isize, u)] {
                    if (0..BANDS as isize).contains(&b) {
                        row[b as usize] += power * w;
                    }
                }
            }
            let total: f32 = row.iter().sum();
            row.iter_mut().for_each(|v| *v = (*v + 1e3).ln());
            row[BANDS] = (total + 1e3).ln();
            row
        })
        .collect();
    // Compare with this recording's own loudness and tone, so any microphone will do.
    let mut level: Vec<f32> = rows.iter().map(|r| r[BANDS]).collect();
    level.sort_by(f32::total_cmp);
    let at = |share: f32| level.get((level.len() as f32 * share) as usize).copied().unwrap_or(0.0);
    let loud = at(0.9);
    let quiet = at(0.02).min(loud - 4.0);
    let speech: Vec<usize> = (0..rows.len()).filter(|i| rows[*i][BANDS] > loud - 0.55 * (loud - quiet)).collect();
    for b in 0..BANDS {
        let n = speech.len().max(1) as f32;
        let mean = speech.iter().map(|i| rows[*i][b]).sum::<f32>() / n;
        rows.iter_mut().for_each(|r| r[b] = ((r[b] - mean) / 3.0).max(-3.0));
    }
    rows.iter_mut().for_each(|r| r[BANDS] = (r[BANDS] - loud) / (loud - quiet) * 2.0 + 1.0);
    rows
}

/// A plain three-layer network.
pub struct Net {
    layers: Vec<(usize, usize, Vec<f32>, Vec<f32>)>,
}

impl Net {
    pub fn taught() -> Self {
        Self::from_bytes(include_bytes!("../assets/listen.bin"))
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut at = 0;
        let mut take = |n: usize| {
            at += n;
            &bytes[at - n..at]
        };
        let number = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
        let count = number(take(4));
        let layers = (0..count)
            .map(|_| {
                let (rows, cols) = (number(take(4)), number(take(4)));
                let scale = f32::from_le_bytes(take(4).try_into().unwrap());
                let weights = take(rows * cols * 2).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 * scale).collect();
                let bias = take(rows * 4).chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
                (rows, cols, weights, bias)
            })
            .collect();
        Net { layers }
    }

    /// The logarithm of how likely each sound is, at every moment.
    pub fn hear(&self, rows: &[[f32; FEATURES]]) -> Vec<[f32; SHAPES]> {
        let last = rows.len() as isize - 1;
        (0..=last)
            .map(|i| {
                let mut x: Vec<f32> = (-(AROUND as isize)..=AROUND as isize)
                    .flat_map(|d| rows[(i + d).clamp(0, last) as usize])
                    .collect();
                for (n, (_, cols, weights, bias)) in self.layers.iter().enumerate() {
                    x = weights
                        .chunks_exact(*cols)
                        .zip(bias)
                        .map(|(w, b)| w.iter().zip(&x).map(|(w, x)| w * x).sum::<f32>() + b)
                        .map(|v| if n + 1 < self.layers.len() { v.max(0.0) } else { v })
                        .collect();
                }
                let top = x.iter().copied().fold(f32::MIN, f32::max);
                let total = x.iter().map(|v| (v - top).exp()).sum::<f32>().ln() + top;
                std::array::from_fn(|k| x[k] - total)
            })
            .collect()
    }
}

/// The most likely order of sounds: changing to another sound costs something, so it does not flicker.
pub fn sounds_in(heard: &[[f32; SHAPES]], change: f32) -> Vec<Sound> {
    if heard.is_empty() {
        return Vec::new();
    }
    let mut score = heard[0];
    let mut came_from: Vec<[u8; SHAPES]> = vec![[0; SHAPES]];
    for row in &heard[1..] {
        let best = (0..SHAPES).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap();
        let mut from = [0u8; SHAPES];
        let next = std::array::from_fn(|k| {
            let (s, f) = if score[best] - change > score[k] { (score[best] - change, best) } else { (score[k], k) };
            from[k] = f as u8;
            s + row[k]
        });
        came_from.push(from);
        score = next;
    }
    let mut now = (0..SHAPES).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap();
    let mut path = vec![now; heard.len()];
    for i in (1..heard.len()).rev() {
        now = came_from[i][now] as usize;
        path[i - 1] = now;
    }
    let mut out: Vec<Sound> = Vec::new();
    for (i, k) in path.iter().enumerate() {
        match out.last_mut() {
            Some(s) if s.shape == ALL[*k] => s.long += 1.0 / RATE,
            _ => out.push(Sound { at: i as f32 / RATE, long: 1.0 / RATE, shape: ALL[*k], loud: 1.0 }),
        }
    }
    let mut last_end = 0.0;
    for i in 0..out.len() {
        // Lips need a moment to shut, so a very short closing borrows time from its neighbours.
        let missing = CLOSING - out[i].long;
        if out[i].shape == Shape::Mbp && missing > 0.0 {
            let spare = |s: Option<&Sound>| s.map_or(0.0, |s| (s.long - 0.02).max(0.0));
            let before = (missing / 2.0).min(if i > 0 { spare(out.get(i - 1)) } else { 0.0 });
            let after = (missing - before).min(spare(out.get(i + 1)));
            if i > 0 {
                out[i - 1].long -= before;
            }
            out[i].at -= before;
            out[i].long += before + after;
            if let Some(next) = out.get_mut(i + 1) {
                next.at += after;
                next.long -= after;
            }
        }
        debug_assert!(out[i].at >= last_end - 1e-3);
        last_end = out[i].at;
    }
    out
}
/// The shortest time the lips stay shut, in seconds.
const CLOSING: f32 = 0.06;

/// Everything at once: recording in, mouth sounds out.
pub fn listen(samples: &[i16], rate: u32) -> Vec<Sound> {
    // Nothing but silence or a faint hum.
    let level = (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt();
    if level < 12.0 {
        return Vec::new();
    }
    let sound = to_16k(samples, rate);
    let mut heard = Net::taught().hear(&features(&sound, 1.0));
    heard.iter_mut().for_each(|row| row[Shape::Mbp as usize] += CLOSED);
    sounds_in(&heard, CHANGE)
}
/// Best in the `unknown_voices` test: the cost of changing, and a little help for closed lips,
/// because people notice at once when they stay open.
const CHANGE: f32 = 2.0;
const CLOSED: f32 = 0.7;

/// The shape that a list of sounds asks for at each moment.
#[cfg(test)]
pub fn per_moment(sounds: &[Sound], moments: usize) -> Vec<Shape> {
    let mut out = vec![Shape::Rest; moments];
    for s in sounds {
        let from = (s.at * RATE) as usize;
        let to = (((s.at + s.long) * RATE) as usize).min(moments);
        out.get_mut(from..to).into_iter().flatten().for_each(|o| *o = s.shape);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mouth::opening;
    use crate::speech::Track;
    use crate::voice;
    use std::io::Write;

    /// Makes the lessons for `teach_listen.py`. Run with: cargo test lessons -- --ignored
    /// Input: TEACH_TEXT (one sentence per line). Output: TEACH_OUT, one file per voice.
    #[test]
    #[ignore]
    fn lessons() {
        let text = std::fs::read_to_string(std::env::var("TEACH_TEXT").unwrap()).unwrap();
        let out = std::env::var("TEACH_OUT").unwrap();
        let lines: Vec<&str> = text.lines().collect();
        std::thread::scope(|scope| {
            for (v, name) in voice::names().into_iter().enumerate() {
                let (lines, out) = (&lines, &out);
                scope.spawn(move || {
                    let mut seed = 77u64 + v as u64 * 1_000_003;
                    let mut random = move || {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        (seed >> 40) as f32 / (1u64 << 24) as f32
                    };
                    let file = std::fs::File::create(format!("{out}/{}.bin", name.split(' ').next().unwrap())).unwrap();
                    let mut file = std::io::BufWriter::new(file);
                    for (n, line) in lines.iter().enumerate() {
                        let speed = (random() * 7.0) as i32 - 3;
                        let Ok((clip, sounds)) = voice::speak(line, &name, speed) else { continue };
                        // The first round is the clean voice; the others sound like other people and rooms.
                        for round in 0..4 {
                            let changed = round > 0;
                            let pitch = if changed { 0.8 + 0.5 * random() } else { 1.0 };
                            let throat = if changed { 0.86 + 0.3 * random() } else { 1.0 };
                            let (tone, hiss, echo) = (random() * 1.2 - 0.6, random().powi(2) * 0.06, random() * 0.35);
                            let gap = 400 + (random() * 900.0) as usize;
                            let mut sound = to_16k(&clip.samples, (16000.0 * pitch) as u32);
                            if changed {
                                let level = (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt();
                                let dry = sound.clone();
                                let mut last = 0.0;
                                for i in 0..sound.len() {
                                    let s = dry[i] + if i >= gap { echo * sound[i - gap] } else { 0.0 };
                                    sound[i] = s + (random() + random() - 1.0) * hiss * level * 2.0;
                                }
                                for s in sound.iter_mut() {
                                    let now = *s;
                                    *s = now + tone * last;
                                    last = now;
                                }
                            }
                            let rows = features(&sound, throat);
                            let scaled: Vec<Sound> = sounds.iter().map(|s| Sound { at: s.at / pitch, long: s.long / pitch, ..*s }).collect();
                            let truth = per_moment(&scaled, rows.len());
                            file.write_all(&(n as u32).to_le_bytes()).unwrap();
                            file.write_all(&(round as u32).to_le_bytes()).unwrap();
                            file.write_all(&(rows.len() as u32).to_le_bytes()).unwrap();
                            file.write_all(&truth.iter().map(|s| *s as u8).collect::<Vec<u8>>()).unwrap();
                            for v in rows.iter().flatten() {
                                file.write_all(&v.to_le_bytes()).unwrap();
                            }
                        }
                    }
                });
            }
        });
    }

    /// Voices that the network never heard, saying new sentences. Needs TEACH_OUT with test_*.net.
    #[test]
    #[ignore]
    fn unknown_voices() {
        let folder = std::env::var("TEACH_OUT").unwrap();
        let lines = [
            "Bob put five big blue boats by the warm pool, but Mary moved them before the show.",
            "Hello, my name is Person One. I was made from six photos, and now I can speak.",
            "What are you doing today? Please show me the very best thing you have found.",
            "My father and my brother both love to watch football on Sunday evening.",
        ];
        let mut all = Vec::new();
        for name in voice::names() {
            let first = name.split(' ').next().unwrap();
            let net = Net::from_bytes(&std::fs::read(format!("{folder}/test_{first}.net")).unwrap());
            for line in lines {
                let (clip, sounds) = voice::speak(line, &name, 0).unwrap();
                all.push((net.hear(&features(&to_16k(&clip.samples, clip.rate), 1.0)), sounds, clip.seconds()));
            }
        }
        for (change, closed) in [(1.0, 0.0), (2.0, 0.0), (2.0, 0.7), (2.0, 1.2), (3.0, 1.0)] {
            let (mut error, mut still, mut moments) = ([0.0; 2], [0.0; 2], 0.0);
            let (mut shut, mut wanted, mut wrong, mut said) = (0, 0, 0, 0);
            let (mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for (heard, truth, seconds) in &all {
                let mut heard = heard.clone();
                heard.iter_mut().for_each(|r| r[Shape::Mbp as usize] += closed);
                let found = sounds_in(&heard, change);
                let (a, b) = (Track::new(truth, *seconds), Track::new(&found, *seconds));
                let mean = (0..a.rows.len()).map(|i| opening(&a.rows[i])[0]).sum::<f32>() / a.rows.len() as f32;
                for i in 0..a.rows.len() {
                    let (x, y) = (opening(&a.rows[i]), opening(&b.rows[i]));
                    for k in 0..2 {
                        error[k] += (x[k] - y[k]).abs();
                        still[k] += (x[k] - if k == 0 { mean } else { 0.0 }).abs();
                    }
                    moments += 1.0;
                    (sx, sy, sxx, syy, sxy) = (sx + x[0], sy + y[0], sxx + x[0] * x[0], syy + y[0] * y[0], sxy + x[0] * y[0]);
                }
                // Does the mouth really close when it should, and only then?
                let smallest = |t: &Track, s: &Sound| {
                    (-4..=(s.long * 100.0) as i32 + 4).map(|d| opening(&t.at(s.at + d as f32 / 100.0))[0]).fold(99.0, f32::min)
                };
                for s in truth.iter().filter(|s| s.shape == Shape::Mbp) {
                    wanted += 1;
                    shut += (smallest(&b, s) < 1.5) as i32;
                }
                for s in found.iter().filter(|s| s.shape == Shape::Mbp) {
                    said += 1;
                    wrong += (smallest(&a, s) > 2.5) as i32;
                }
            }
            let match_ = (sxy - sx * sy / moments) / ((sxx - sx * sx / moments) * (syy - sy * sy / moments)).sqrt();
            println!(
                "change {change} closed {closed}: opening off by {:.1} mm (a still mouth: {:.1}), match {match_:.2}; corners off by {:.1} mm ({:.1}); lips close {shut} of {wanted}, wrongly {wrong} of {said}",
                error[0] / moments, still[0] / moments, error[1] / moments, still[1] / moments,
            );
        }
    }

    /// Lips found by listening must really shut too, also for very short sounds.
    #[test]
    fn heard_lips_close() {
        let row = |s: Shape| std::array::from_fn(|k| if k == s as usize { 0.0 } else { -9.0 });
        for length in 1..8 {
            let mut heard = vec![row(Shape::Aa); 20];
            heard.extend(vec![row(Shape::Mbp); length]);
            heard.extend(vec![row(Shape::Ee); 20]);
            let sounds = sounds_in(&heard, CHANGE);
            let all: f32 = sounds.iter().map(|s| s.long).sum();
            assert!((all - heard.len() as f32 / RATE).abs() < 1e-3);
            let track = Track::new(&sounds, all);
            let shut = track.rows.iter().map(|r| r[Shape::Mbp as usize]).fold(0.0, f32::max);
            println!("{length} moments: closed by {shut:.2}");
            assert!(shut > 0.95);
        }
        for name in voice::names().into_iter().take(3) {
            let (clip, _) = voice::speak("Bob put five big boats by the map.", &name, 0).unwrap();
            let sounds = listen(&clip.samples, clip.rate);
            let track = Track::new(&sounds, clip.seconds());
            for s in sounds.iter().filter(|s| s.shape == Shape::Mbp) {
                let shut = (0..=10).map(|k| track.at(s.at + s.long * k as f32 / 10.0)[Shape::Mbp as usize]).fold(0.0, f32::max);
                assert!(shut > 0.93, "{name}: {shut} at {:?}", s);
            }
        }
    }

    #[test]
    fn silence_says_nothing() {
        assert!(listen(&[0; 32000], 16000).is_empty());
        assert!(listen(&[], 16000).is_empty());
    }

    /// One recording in many file types must give the same mouth. Needs LISTEN_TO with the files.
    #[test]
    #[ignore]
    fn many_file_types() {
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("LISTEN_TO").unwrap()).unwrap().map(|f| f.unwrap().path()).collect();
        files.retain(|f| f.extension().is_some_and(|e| e != "png"));
        files.sort();
        let wanted = files.iter().find(|f| f.ends_with("zira1.wav")).unwrap();
        let first = voice::read_recording(wanted).unwrap();
        let base = per_moment(&listen(&first.samples, first.rate), 540);
        for f in files {
            let start = std::time::Instant::now();
            match voice::read_recording(&f) {
                Ok(c) => {
                    let found = per_moment(&listen(&c.samples, c.rate), 540);
                    // Some file types add a few hundredths of silence in front; the sound shifts with it.
                    let same = (-12..=12).map(|d| (12..512).filter(|i| base[*i as usize] == found[(i + d) as usize]).count() / 5).max().unwrap();
                    println!("{:?}: {:.2} s at {} Hz, same mouth {same}%, {} ms", f.file_name().unwrap(), c.seconds(), c.rate, start.elapsed().as_millis());
                }
                Err(e) => println!("{:?}: {e}", f.file_name().unwrap()),
            }
        }
    }
}
