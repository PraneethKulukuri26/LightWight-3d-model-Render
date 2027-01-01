//! Speaking: makes or reads the sound in the background, plays it, and says what the mouth
//! should do at each moment.

use crate::mouth::{SHAPES, Shape};
use crate::speech::{Sound, Track, add_loudness, loudness};
use crate::voice::{self, Clip, Player};
use crate::listen;
use eframe::egui;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};

/// The picture reaches the screen a little after it is drawn, so the lips start a little early.
const AHEAD: f32 = 0.03;

struct Ready {
    clip: Clip,
    track: Track,
}

struct Now {
    ready: Rc<Ready>,
    player: Option<Player>,
    clock: f32,
}

pub struct Talk {
    pub text: String,
    pub voices: Vec<String>,
    pub voice: usize,
    /// -10 (slow) to 10 (fast).
    pub speed: i32,
    /// How far the mouth moves; 1 is normal.
    pub size: f32,
    /// Tests run without sound, on their own clock.
    pub silent: bool,
    pub note: String,
    job: Option<Receiver<Result<Ready, String>>>,
    last: Option<Rc<Ready>>,
    now: Option<Now>,
}

/// What the face does at this moment.
pub struct Moment {
    pub mouth: [f32; SHAPES],
    pub beat: f32,
    /// 0 to 1: fades in and out, for the small movements of the head.
    pub life: f32,
    pub clock: f32,
}

fn prepare(clip: Clip, mut sounds: Vec<Sound>) -> Ready {
    let beats = add_loudness(&mut sounds, &loudness(&clip.samples, clip.rate));
    let mut track = Track::new(&sounds, clip.seconds());
    track.beats = beats;
    Ready { clip, track }
}

impl Talk {
    pub fn new(silent: bool) -> Self {
        Talk {
            text: "Hello, my name is Person One. I was made from six photos, and now I can speak.".into(),
            voices: voice::names(), voice: 0, speed: 0, size: 1.0, silent, note: String::new(),
            job: None, last: None, now: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.now.is_some()
    }

    pub fn can_repeat(&self) -> bool {
        self.last.is_some()
    }

    fn work(&mut self, ctx: &egui::Context, job: impl FnOnce() -> Result<Ready, String> + Send + 'static) {
        self.stop();
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(job());
            ctx.request_repaint();
        });
        self.job = Some(receive);
    }

    pub fn say(&mut self, ctx: &egui::Context) {
        let text = self.text.trim().to_string();
        if text.is_empty() {
            self.note = "Type something first".into();
            return;
        }
        let voice = self.voices.get(self.voice).cloned().unwrap_or_default();
        let speed = self.speed;
        self.work(ctx, move || voice::speak(&text, &voice, speed).map(|(clip, sounds)| prepare(clip, sounds)));
    }

    pub fn play_recording(&mut self, path: &Path, ctx: &egui::Context) {
        let path = path.to_path_buf();
        self.work(ctx, move || {
            let clip = voice::read_recording(&path)?;
            let sounds = listen::listen(&clip.samples, clip.rate);
            if sounds.iter().all(|s| s.shape == Shape::Rest) {
                return Err("No speech was found in this recording".into());
            }
            Ok(prepare(clip, sounds))
        });
        self.note = "Listening to the recording...".into();
    }

    pub fn repeat(&mut self) {
        if let Some(ready) = self.last.clone() {
            self.start(ready);
        }
    }

    /// For tests: the last speech as a .wav file.
    pub fn save_sound(&self, path: &Path) {
        let Some(ready) = &self.last else { return };
        let data: Vec<u8> = ready.clip.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let (rate, size) = (ready.clip.rate, data.len() as u32);
        let mut file = b"RIFF".to_vec();
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend([16u32.to_le_bytes(), 0x0001_0001u32.to_le_bytes(), rate.to_le_bytes(), (rate * 2).to_le_bytes(), 0x0010_0002u32.to_le_bytes()].concat());
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(data);
        let _ = std::fs::write(path, file);
    }

    pub fn stop(&mut self) {
        self.job = None;
        self.now = None;
        self.note.clear();
    }

    fn start(&mut self, ready: Rc<Ready>) {
        self.stop();
        let player = (!self.silent)
            .then(|| Player::start(Clip { samples: ready.clip.samples.clone(), rate: ready.clip.rate }))
            .transpose();
        let player = player.unwrap_or_else(|e| {
            self.note = e;
            None
        });
        self.last = Some(ready.clone());
        self.now = Some(Now { ready, player, clock: 0.0 });
    }

    /// Moves forward in time. None when he is silent.
    pub fn step(&mut self, dt: f32) -> Option<Moment> {
        if let Some(job) = &self.job {
            let result = if self.silent { job.recv().ok() } else { job.try_recv().ok() };
            match result {
                Some(Ok(ready)) => self.start(Rc::new(ready)),
                Some(Err(e)) => {
                    self.job = None;
                    self.note = e;
                }
                None => {}
            }
        }
        let now = self.now.as_mut()?;
        now.clock += dt;
        if let Some(p) = &now.player {
            // Follow what the speaker has really played; small differences are evened out.
            // At the end the speaker's own clock stops, so the last moment goes by itself.
            let heard = p.position();
            let off = heard - now.clock;
            if heard < now.ready.clip.seconds() - 0.06 {
                now.clock += if off.abs() > 0.05 || heard == 0.0 { off } else { off * 0.15 };
            }
        }
        let (clock, track) = (now.clock, &now.ready.track);
        if clock >= track.seconds() {
            self.now = None;
            return None;
        }
        let mut mouth = track.at(clock + AHEAD);
        let closed = Shape::Mbp as usize;
        for (k, v) in mouth.iter_mut().enumerate() {
            if k != closed {
                *v *= self.size;
            }
        }
        let life = (clock / 0.5).min((track.seconds() - clock) / 0.5).clamp(0.0, 1.0);
        Some(Moment { mouth, beat: track.beat(clock), life, clock })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sound clock against a real clock. Plays silence, so nothing is heard.
    #[test]
    fn sound_keeps_time() {
        let clip = Clip { samples: vec![0; 32000], rate: 16000 };
        let Ok(player) = Player::start(clip) else {
            println!("no speaker here, nothing to check");
            return;
        };
        let start = std::time::Instant::now();
        let mut shift = Vec::new();
        while start.elapsed().as_secs_f32() < 1.6 {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let heard = player.position();
            if heard > 0.3 {
                shift.push(start.elapsed().as_secs_f32() - heard);
            }
        }
        let (low, high) = shift.iter().fold((9.0f32, -9.0f32), |(a, b), s| (a.min(*s), b.max(*s)));
        println!("sound starts {:.0} ms after the order, then wanders {:.0} ms", low * 1000.0, (high - low) * 1000.0);
        assert!(high - low < 0.05);
    }

    /// The whole way through the real speaker, with silence instead of a voice.
    #[test]
    fn the_mouth_follows_the_speaker() {
        let clip = Clip { samples: vec![0; 24000], rate: 16000 };
        let sounds = [Sound { at: 0.5, long: 0.4, shape: Shape::Aa, loud: 1.0 }];
        let track = Track::new(&sounds, clip.seconds());
        let mut talk = Talk::new(false);
        talk.start(Rc::new(Ready { clip, track }));
        let (start, mut last) = (std::time::Instant::now(), std::time::Instant::now());
        // Some speakers start late; what counts is that the mouth then stays with the sound.
        let (mut low, mut high, mut opened) = (9.0f32, -9.0f32, None);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let dt = last.elapsed().as_secs_f32();
            last = std::time::Instant::now();
            let Some(m) = talk.step(dt) else { break };
            if m.clock > 0.3 && m.clock < 1.4 {
                let late = start.elapsed().as_secs_f32() - m.clock;
                (low, high) = (low.min(late), high.max(late));
            }
            if opened.is_none() && m.mouth[Shape::Aa as usize] > 0.5 {
                opened = Some(m.clock);
            }
            assert!(start.elapsed().as_secs_f32() < 4.0, "he never stops");
        }
        println!(
            "sound began {:.0} ms after the order; the mouth wandered {:.0} ms from it; half open at {opened:?} s for a sound at 0.5 s",
            low * 1000.0, (high - low) * 1000.0,
        );
        assert!(high - low < 0.06 && low < 1.0 && opened.is_some_and(|t| (0.38..0.55).contains(&t)));
        assert!(!talk.busy());
    }

    #[test]
    fn recordings_that_are_not_sound_are_refused() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(voice::read_recording(&here.join("Cargo.toml")).is_err());
        assert!(voice::read_recording(&here.join("missing.wav")).is_err());
    }
}
