//! Speech and sound. Windows does everything by itself (`windows.rs`); Mac and Linux use
//! their own voices and two small libraries (`portable.rs`). Nothing leaves this computer.

use std::path::Path;

#[cfg(any(not(windows), test))]
#[cfg_attr(windows, allow(dead_code))]
mod portable;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
use portable as system;
#[cfg(windows)]
use windows as system;

pub use system::{Player, names, speak};

pub struct Clip {
    pub samples: Vec<i16>,
    pub rate: u32,
}

impl Clip {
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }

    pub fn save_wav(&self, path: &Path) -> std::io::Result<()> {
        let data: Vec<u8> = self.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let (rate, size) = (self.rate, data.len() as u32);
        let mut file = b"RIFF".to_vec();
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        // 16 bytes of description: plain samples, one channel, 2 bytes each.
        file.extend([16u32, 0x0001_0001, rate, rate * 2, 0x0010_0002].map(u32::to_le_bytes).concat());
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(data);
        std::fs::write(path, file)
    }
}

/// Reads almost any sound file, or the sound of a video.
pub fn read_recording(path: &Path) -> Result<Clip, String> {
    // ffmpeg knows the kinds that the system does not, such as WhatsApp's voice notes.
    system::read(path).or_else(|e| with_ffmpeg(path).ok_or(e))
}

/// The longest recording, in seconds.
const LONGEST: usize = 600;
const TOO_LONG: &str = "This is longer than 10 minutes. Please use a shorter recording";

fn with_ffmpeg(path: &Path) -> Option<Clip> {
    if !path.is_file() {
        return None;
    }
    let mut ffmpeg = std::process::Command::new("ffmpeg");
    ffmpeg
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-t", "600", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        ffmpeg.creation_flags(NO_WINDOW);
    }
    let out = ffmpeg.output().ok()?;
    let samples: Vec<i16> = out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    (out.status.success() && !samples.is_empty()).then_some(Clip { samples, rate: 48000 })
}
