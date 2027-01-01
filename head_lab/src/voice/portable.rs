//! Mac and Linux: the computer's own voices, `cpal` to play and `symphonia` to read sound files.
//! These voices do not tell when each sound happens, so the lips follow by listening.

use super::{Clip, LONGEST, TOO_LONG};
use crate::listen;
use crate::speech::Sound;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use symphonia::core::errors::Error;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;

const MAC: bool = cfg!(target_os = "macos");

/// A voice: what people see, and what the speaking program calls it.
struct Voice {
    shown: String,
    called: String,
}

/// Lines such as `Daniel              en_GB    # Hello! My name is Daniel.`
fn mac_voices(list: &str) -> Vec<Voice> {
    // These sing, whisper or ring bells, which gives the lips nothing to follow.
    const TOYS: [&str; 15] = [
        "Albert", "Bad News", "Bahh", "Bells", "Boing", "Bubbles", "Cellos", "Good News", "Jester", "Organ",
        "Superstar", "Trinoids", "Whisper", "Wobble", "Zarvox",
    ];
    let mut voices: Vec<Voice> = list
        .lines()
        .filter_map(|line| {
            let (name, language) = line.split('#').next()?.trim().rsplit_once(char::is_whitespace)?;
            let name = name.trim();
            (!TOYS.contains(&name)).then(|| Voice { shown: format!("{name} - {language}"), called: name.into() })
        })
        .collect();
    // Person1 is a man who speaks English.
    voices.sort_by_key(|v| {
        let man = ["Daniel", "Alex", "Fred", "Rishi"].iter().position(|m| v.called.starts_with(m)).unwrap_or(9);
        (!v.shown.contains(" - en"), man)
    });
    voices
}

/// Lines such as ` 2  en-us           --/M      English_(America)  gmw/en-US            (en 3)`
fn linux_voices(list: &str) -> Vec<Voice> {
    let mut voices: Vec<Voice> = list
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace().skip(1);
            let (language, name) = (words.next()?, words.nth(1)?);
            Some(Voice { shown: name.replace('_', " "), called: language.into() })
        })
        .collect();
    voices.sort_by_key(|v| (v.called != "en-us", !v.called.starts_with("en")));
    voices
}

/// The speaking program and its voices.
fn system_voices() -> Option<(&'static str, Vec<Voice>)> {
    let list = |program: &str, ask: &[&str]| {
        let out = Command::new(program).args(ask).stdin(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
    };
    if MAC {
        return Some(("say", mac_voices(&list("say", &["-v", "?"])?)));
    }
    ["espeak-ng", "espeak"].into_iter().find_map(|p| Some((p, linux_voices(&list(p, &["--voices"])?))))
}

pub fn names() -> Vec<String> {
    system_voices().map(|(_, v)| v.into_iter().map(|v| v.shown).collect()).unwrap_or_default()
}

/// A file that is removed again, whatever happens.
struct Passing(PathBuf);
impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Speaks into memory. `speed` goes from -10 to 10. Returns the sound and what the mouth does when.
pub fn speak(text: &str, voice: &str, speed: i32) -> Result<(Clip, Vec<Sound>), String> {
    let (program, voices) = system_voices().ok_or(if MAC {
        "This Mac has no voices"
    } else {
        "To speak typed text, install a voice first: sudo apt install espeak-ng"
    })?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file = Passing(std::env::temp_dir().join(format!("headlab-{}-{now}.wav", std::process::id())));
    // The same steps as Windows: 10 is three times as fast.
    let words_a_minute = (if MAC { 175.0 } else { 160.0 } * 3f32.powf(speed as f32 / 10.0)) as u32;
    let mut command = Command::new(program);
    if let Some(v) = voices.iter().find(|v| v.shown == voice).or(voices.first()) {
        command.args(["-v", &v.called]);
    }
    if MAC {
        command.args(["-r", &words_a_minute.to_string(), "--file-format=WAVE", "--data-format=LEI16@22050", "-f", "-", "-o"]);
    } else {
        command.args(["-s", &words_a_minute.to_string(), "--stdin", "-w"]);
    }
    let problem = |e: std::io::Error| format!("Could not speak: {e}");
    let mut child = command.arg(&file.0).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped())
        .spawn().map_err(problem)?;
    // The text goes in as plain text, never as an option or a command. "[[" would start one on a Mac.
    if let Some(mut input) = child.stdin.take() {
        input.write_all(text.replace("[[", "[ [").as_bytes()).map_err(problem)?;
    }
    let out = child.wait_with_output().map_err(problem)?;
    if !out.status.success() {
        return Err(format!("Could not speak: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let clip = read(&file.0).map_err(|_| "There was nothing to say")?;
    let sounds = listen::listen(&clip.samples, clip.rate);
    Ok((clip, sounds))
}

// ---- playing ----

/// A sound that is playing. Dropping it stops the sound.
pub struct Player {
    _stream: cpal::Stream,
    /// How long after `origin` the first sample was heard.
    began: Arc<Mutex<Option<f64>>>,
    origin: Instant,
    seconds: f32,
}

impl Player {
    pub fn start(clip: Clip) -> Result<Self, String> {
        const NO_SPEAKER: &str = "No speaker was found, so he only moves his lips";
        let device = cpal::default_host().default_output_device().ok_or(NO_SPEAKER)?;
        let config = device.default_output_config().map_err(|_| NO_SPEAKER)?;
        let (seconds, origin, began) = (clip.seconds(), Instant::now(), Arc::new(Mutex::new(None)));
        let job = Job { clip, origin, began: began.clone(), written: 0 };
        let stream = match config.sample_format() {
            SampleFormat::F32 => job.run::<f32>(&device, config.into()),
            SampleFormat::I16 => job.run::<i16>(&device, config.into()),
            SampleFormat::U16 => job.run::<u16>(&device, config.into()),
            SampleFormat::I32 => job.run::<i32>(&device, config.into()),
            _ => return Err(NO_SPEAKER.into()),
        };
        let stream = stream.and_then(|s| s.play().map(|_| s)).map_err(|e| format!("{NO_SPEAKER} ({e})"))?;
        Ok(Player { _stream: stream, began, origin, seconds })
    }

    /// Seconds of sound that have really been played.
    pub fn position(&self) -> f32 {
        let began = *self.began.lock().unwrap();
        began.map_or(0.0, |b| (self.origin.elapsed().as_secs_f64() - b) as f32).clamp(0.0, self.seconds)
    }
}

struct Job {
    clip: Clip,
    origin: Instant,
    began: Arc<Mutex<Option<f64>>>,
    written: u64,
}

impl Job {
    fn run<T: SizedSample + FromSample<f32>>(mut self, device: &cpal::Device, config: cpal::StreamConfig)
        -> Result<cpal::Stream, cpal::Error>
    {
        let (rate, channels) = (config.sample_rate as f64, config.channels as usize);
        let fill = move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
            // These samples are heard a little later; from that follows when the first one was heard.
            let time = info.timestamp();
            let later = time.playback.saturating_duration_since(time.callback).as_secs_f64();
            let first = self.origin.elapsed().as_secs_f64() + later - self.written as f64 / rate;
            let mut began = self.began.lock().unwrap();
            *began = Some(began.map_or(first, |b| b + (first - b) * 0.1));
            drop(began);
            for frame in out.chunks_mut(channels) {
                let value = at(&self.clip, self.written as f64 / rate);
                frame.fill(T::from_sample(value));
                self.written += 1;
            }
        };
        device.build_output_stream(config, fill, |_| {}, None)
    }
}

/// The sound at one moment, -1 to 1, on a smooth line through the samples.
fn at(clip: &Clip, seconds: f64) -> f32 {
    let x = seconds * clip.rate as f64;
    let (i, u) = (x as isize, x.fract() as f32);
    let s = |k: isize| clip.samples.get((i + k).max(0) as usize).map_or(0.0, |v| *v as f32 / 32768.0);
    let (a, b, c, d) = (s(-1), s(0), s(1), s(2));
    b + 0.5 * u * (c - a + u * (2.0 * a - 5.0 * b + 4.0 * c - d + u * (3.0 * (b - c) + d - a)))
}

// ---- recordings ----

/// Reads wav, mp3, m4a, flac, ogg, aiff and the sound of an mp4.
pub fn read(path: &Path) -> Result<Clip, String> {
    const UNKNOWN: &str = "This kind of sound file is not known";
    let file = std::fs::File::open(path).map_err(|e| format!("Could not open it: {e}"))?;
    let mut hint = Hint::new();
    if let Some(e) = path.extension() {
        hint.with_extension(&e.to_string_lossy());
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(|_| UNKNOWN)?;
    let track = format.default_track(TrackType::Audio).ok_or("There is no sound in this file")?;
    let (id, kind) = (track.id, track.codec_params.as_ref().and_then(|c| c.audio()).ok_or(UNKNOWN)?);
    let mut decoder =
        symphonia::default::get_codecs().make_audio_decoder(kind, &Default::default()).map_err(|_| UNKNOWN)?;
    let (mut samples, mut rate, mut part) = (Vec::new(), 0, Vec::<f32>::new());
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(sound) => {
                rate = sound.spec().rate();
                let channels = sound.spec().channels().count().max(1);
                part.resize(sound.samples_interleaved(), 0.0);
                sound.copy_to_slice_interleaved(&mut part);
                let one = |c: &[f32]| (c.iter().sum::<f32>() / channels as f32 * 32767.0).clamp(-32767.0, 32767.0) as i16;
                samples.extend(part.chunks_exact(channels).map(one));
            }
            Err(Error::DecodeError(_) | Error::IoError(_)) => {} // one bad piece; go on with the next
            Err(_) => break,
        }
        if samples.len() > rate as usize * LONGEST {
            return Err(TOO_LONG.into());
        }
    }
    if samples.is_empty() {
        return Err("There is no sound in this file".into());
    }
    Ok(Clip { samples, rate })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_lists_are_understood() {
        let mac = "Albert              en_US    # Hello! My name is Albert.\n\
                   Amélie              fr_CA    # Bonjour! Je m’appelle Amélie.\n\
                   Daniel              en_GB    # Hello! My name is Daniel.\n\
                   Eddy (English (UK)) en_GB    # Hello! My name is Eddy.\n\
                   Geeta               te_IN    # హలో! నా పేరు గీత.\n\
                   Samantha            en_US    # Hello! My name is Samantha.";
        let v = mac_voices(mac);
        assert_eq!(v[0].shown, "Daniel - en_GB");
        assert!(v.iter().any(|v| v.called == "Eddy (English (UK))"));
        assert_eq!((v.len(), v.last().unwrap().called.as_str()), (5, "Geeta"));
        let linux = "Pty Language       Age/Gender VoiceName          File                 Other Languages\n \
                     5  te              --/M      Telugu             dra/te               \n \
                     2  en-gb           --/M      English_(Great_Britain) gmw/en               (en 2)\n \
                     2  en-us           --/M      English_(America)  gmw/en-US            (en 3)\n";
        let v = linux_voices(linux);
        assert_eq!((v[0].shown.as_str(), v[0].called.as_str()), ("English (America)", "en-us"));
        assert_eq!(v[2].called, "te");
    }

    #[test]
    fn a_saved_sound_reads_back() {
        let samples: Vec<i16> = (0..22050).map(|i| ((i as f32 * 0.05).sin() * 9000.0) as i16).collect();
        let file = Passing(std::env::temp_dir().join(format!("headlab-test-{}.wav", std::process::id())));
        Clip { samples: samples.clone(), rate: 22050 }.save_wav(&file.0).unwrap();
        let back = read(&file.0).unwrap();
        assert_eq!((back.rate, back.samples.len()), (22050, samples.len()));
        assert!(back.samples.iter().zip(&samples).all(|(a, b)| (a - b).abs() <= 1));
        // Between two samples the line stays smooth.
        assert!((at(&back, 1000.5 / 22050.0) - (1000.5f32 * 0.05).sin() * 9000.0 / 32768.0).abs() < 1e-3);
    }

    /// Plays silence.
    #[test]
    fn the_sound_clock_is_steady() {
        let Ok(player) = Player::start(Clip { samples: vec![0; 24000], rate: 16000 }) else {
            println!("no speaker here, nothing to check");
            return;
        };
        let (start, mut late) = (Instant::now(), Vec::new());
        while start.elapsed().as_secs_f32() < 1.3 {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let heard = player.position();
            if heard > 0.3 {
                late.push(start.elapsed().as_secs_f32() - heard);
            }
        }
        let (low, high) = late.iter().fold((9.0f32, -9.0f32), |(a, b), s| (a.min(*s), b.max(*s)));
        println!("portable sound starts {:.0} ms after the order, then wanders {:.0} ms", low * 1000.0, (high - low) * 1000.0);
        assert!(!late.is_empty() && high - low < 0.06);
    }

    /// Needs LISTEN_TO, a folder with sound files.
    #[test]
    #[ignore]
    fn reads_many_file_types() {
        for f in std::fs::read_dir(std::env::var("LISTEN_TO").unwrap()).unwrap().map(|f| f.unwrap().path()) {
            match read(&f) {
                Ok(c) => println!("{:?}: {:.2} s at {} Hz", f.file_name().unwrap(), c.seconds(), c.rate),
                Err(e) => println!("{:?}: {e}", f.file_name().unwrap()),
            }
        }
    }
}
