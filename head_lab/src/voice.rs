//! Windows' own speech and sound: turns text into a voice with the time of every sound,
//! plays it, and reads recordings. Everything stays on this computer.

use crate::mouth::Shape;
use crate::speech::Sound;
use std::path::Path;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::Media::{MMTIME, TIME_BYTES, TIME_MS, TIME_SAMPLES};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, w};

pub struct Clip {
    pub samples: Vec<i16>,
    pub rate: u32,
}

impl Clip {
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }
}

/// The wave format description that a speech stream expects.
const WAVE: GUID = GUID::from_u128(0xC31ADBAE_527F_4FF5_A230_F62BB61FF70C);
/// The rate Windows' voices are recorded at. At another rate the sound times come out wrong.
const VOICE_RATE: u32 = 16000;

fn mono(rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 1, nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0,
    }
}

fn plain<T>(r: windows::core::Result<T>, what: &str) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {}", e.message()))
}

fn start_com() {
    // Already started on this thread is fine.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

unsafe fn text_of(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn tokens() -> Vec<(String, ISpObjectToken)> {
    let mut found: Vec<(String, ISpObjectToken)> = Vec::new();
    for place in [w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech_OneCore\\Voices"), SPCAT_VOICES] {
        let _: windows::core::Result<()> = (|| unsafe {
            let all: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
            all.SetId(place, false)?;
            let list = all.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
            loop {
                let mut token = None;
                list.Next(1, &mut token, None)?;
                let Some(token) = token else { return Ok(()) };
                let name = text_of(token.GetStringValue(PCWSTR::null())?);
                let name = name.replace("Microsoft ", "").replace(" Desktop", "");
                if !found.iter().any(|(n, _)| *n == name) {
                    found.push((name, token));
                }
            }
        })();
    }
    // Person1 is a man, so a man's voice comes first.
    found.sort_by_key(|(n, _)| (!n.starts_with("David"), !n.starts_with("Mark")));
    found
}

/// The names of the voices on this computer.
pub fn names() -> Vec<String> {
    std::thread::spawn(|| {
        start_com();
        tokens().into_iter().map(|t| t.0).collect()
    })
    .join()
    .unwrap_or_default()
}

/// Windows numbers mouth positions from 0 to 21. Two-part vowels glide from one shape to another.
fn shapes_of(viseme: u32) -> &'static [Shape] {
    use Shape::*;
    match viseme {
        1 => &[Ah],
        2 => &[Aa],
        3 => &[Oh],
        4 => &[Eh],
        5 => &[R],
        6 => &[Ee],
        7 => &[Oo],
        8 => &[Oh, Oo],
        9 => &[Aa, Oo],
        10 => &[Oh, Ee],
        11 => &[Aa, Ee],
        12 | 20 => &[K],
        13 => &[R],
        14 => &[L],
        15 => &[S],
        16 => &[Sh],
        17 => &[Th],
        18 => &[Fv],
        19 => &[Td],
        21 => &[Mbp],
        _ => &[Rest],
    }
}

/// Speaks into memory. `speed` goes from -10 to 10. Returns the sound and what the mouth does when.
pub fn speak(text: &str, voice: &str, speed: i32) -> Result<(Clip, Vec<Sound>), String> {
    start_com();
    unsafe {
        let v: ISpVoice = plain(CoCreateInstance(&SpVoice, None, CLSCTX_ALL), "Windows has no speech")?;
        let all = tokens();
        let (_, token) = all.iter().find(|t| t.0 == voice).or(all.first()).ok_or("Windows has no voices")?;
        plain(v.SetVoice(token), "This voice does not work")?;
        plain(v.SetRate(speed), "speed")?;
        let memory = plain(CreateStreamOnHGlobal(HGLOBAL::default(), true), "memory")?;
        let out: ISpStream = plain(CoCreateInstance(&SpStream, None, CLSCTX_ALL), "stream")?;
        plain(out.SetBaseStream(&memory, &WAVE, &mono(VOICE_RATE)), "stream")?;
        plain(v.SetOutput(&out, false), "stream")?;
        let wanted = 1u64 << SPEI_VISEME.0 | 1 << 30 | 1 << 33; // the last two mark a valid request
        plain(v.SetInterest(wanted, wanted), "events")?;
        let flags = (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32;
        plain(v.Speak(&HSTRING::from(text), flags, None), "Could not speak")?;
        let mut raw: Vec<(f32, f32, u32)> = Vec::new();
        loop {
            let done = v.WaitUntilDone(20).is_ok() && finished(&v);
            loop {
                let mut e = SPEVENT::default();
                let mut got = 0;
                if v.GetEvents(1, &mut e, &mut got).is_err() || got == 0 {
                    break;
                }
                if e._bitfield & 0xffff == SPEI_VISEME.0 {
                    let at = e.ullAudioStreamOffset as f32 / 2.0 / VOICE_RATE as f32;
                    raw.push((at, (e.wParam.0 >> 16 & 0xffff) as f32 / 1000.0, e.lParam.0 as u32 & 0xffff));
                }
            }
            if done {
                break;
            }
        }
        let mut size = 0u64;
        plain(memory.Seek(0, STREAM_SEEK_END, Some(&mut size)), "memory")?;
        plain(memory.Seek(0, STREAM_SEEK_SET, None), "memory")?;
        let mut samples = vec![0i16; size as usize / 2];
        plain(memory.Read(samples.as_mut_ptr().cast(), samples.len() as u32 * 2, None).ok(), "memory")?;
        let clip = Clip { samples, rate: VOICE_RATE };
        if clip.samples.is_empty() {
            return Err("There was nothing to say".into());
        }
        let sounds = times(&raw, clip.seconds());
        Ok((clip, sounds))
    }
}

fn finished(v: &ISpVoice) -> bool {
    let mut s = SPVOICESTATUS::default();
    unsafe { v.GetStatus(&mut s, std::ptr::null_mut()).is_ok() && s.dwRunningState & SPRS_DONE.0 as u32 != 0 }
}

/// Each sound lasts until the next one. Sounds reported at one moment share the time.
fn times(raw: &[(f32, f32, u32)], end: f32) -> Vec<Sound> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let start = raw[i].0;
        let same = raw[i..].iter().take_while(|r| (r.0 - start).abs() < 1e-3).count();
        let stop = raw.get(i + same).map_or((start + raw[i].1).max(end), |r| r.0);
        let parts: Vec<Shape> = raw[i..i + same].iter().flat_map(|r| shapes_of(r.2)).copied().collect();
        let each = (stop - start) / parts.len() as f32;
        for (k, shape) in parts.into_iter().enumerate() {
            out.push(Sound { at: start + each * k as f32, long: each, shape, loud: 1.0 });
        }
        i += same;
    }
    out
}

// ---- playing ----

/// A sound that is playing. Dropping it stops the sound.
pub struct Player {
    device: HWAVEOUT,
    header: Box<WAVEHDR>,
    clip: Clip,
}

impl Player {
    pub fn start(mut clip: Clip) -> Result<Self, String> {
        let mut device = HWAVEOUT::default();
        let mut header = Box::new(WAVEHDR {
            lpData: windows::core::PSTR(clip.samples.as_mut_ptr().cast()),
            dwBufferLength: clip.samples.len() as u32 * 2,
            ..Default::default()
        });
        let size = std::mem::size_of::<WAVEHDR>() as u32;
        unsafe {
            let r = waveOutOpen(Some(&mut device), WAVE_MAPPER, &mono(clip.rate), None, None, CALLBACK_NULL);
            if r != 0 {
                return Err("No speaker was found, so he only moves his lips".into());
            }
            waveOutPrepareHeader(device, &mut *header, size);
            waveOutWrite(device, &mut *header, size);
        }
        Ok(Player { device, header, clip })
    }

    /// Seconds of sound that have really been played.
    pub fn position(&self) -> f32 {
        let mut t = MMTIME { wType: TIME_SAMPLES, ..Default::default() };
        unsafe {
            waveOutGetPosition(self.device, &mut t, std::mem::size_of::<MMTIME>() as u32);
            let n = match t.wType {
                TIME_BYTES => t.u.cb / 2,
                TIME_MS => return t.u.ms as f32 / 1000.0,
                _ => t.u.sample,
            };
            n as f32 / self.clip.rate as f32
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let size = std::mem::size_of::<WAVEHDR>() as u32;
        unsafe {
            waveOutReset(self.device);
            waveOutUnprepareHeader(self.device, &mut *self.header, size);
            waveOutClose(self.device);
        }
    }
}

// ---- recordings ----

/// Reads any sound file Windows can play (wav, mp3, m4a, wma, flac...), or the sound of a video.
pub fn read_recording(path: &Path) -> Result<Clip, String> {
    start_com();
    unsafe {
        plain(MFStartup(MF_VERSION, MFSTARTUP_LITE), "Windows cannot read sound files")?;
        let result = decode(path);
        let _ = MFShutdown();
        // Windows does not know the kind of sound file that WhatsApp sends; ffmpeg does.
        result.or_else(|e| with_ffmpeg(path).ok_or(e))
    }
}

fn with_ffmpeg(path: &Path) -> Option<Clip> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    if !path.is_file() {
        return None;
    }
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-t", "600", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    let samples: Vec<i16> = out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    (out.status.success() && !samples.is_empty()).then_some(Clip { samples, rate: 48000 })
}

unsafe fn decode(path: &Path) -> Result<Clip, String> {
    unsafe {
        let all = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
        let sound = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let reader = plain(
            MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None),
            "Windows cannot read this file",
        )?;
        plain(reader.SetStreamSelection(all, false), "stream")?;
        plain(reader.SetStreamSelection(sound, true), "There is no sound in this file")?;
        let want = plain(MFCreateMediaType(), "format")?;
        plain(want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio), "format")?;
        plain(want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM), "format")?;
        plain(want.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16), "format")?;
        plain(reader.SetCurrentMediaType(sound, None, &want), "Windows cannot read this kind of sound")?;
        let now = plain(reader.GetCurrentMediaType(sound), "format")?;
        let describe = |t: &IMFMediaType| -> Result<(u32, usize), String> {
            let rate = plain(t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND), "format")?;
            Ok((rate, plain(t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS), "format")?.max(1) as usize))
        };
        let (mut rate, mut channels) = describe(&now)?;
        let mut samples: Vec<i16> = Vec::new();
        loop {
            let (mut flags, mut sample) = (0u32, None);
            plain(reader.ReadSample(sound, 0, None, Some(&mut flags), None, Some(&mut sample)), "The file is damaged")?;
            // Some files only say their real rate once the sound begins.
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                let now = plain(reader.GetCurrentMediaType(sound), "format")?;
                (rate, channels) = describe(&now)?;
            }
            if let Some(s) = sample {
                let buffer = plain(s.ConvertToContiguousBuffer(), "sound")?;
                let (mut data, mut size) = (std::ptr::null_mut(), 0);
                plain(buffer.Lock(&mut data, None, Some(&mut size)), "sound")?;
                let bytes = std::slice::from_raw_parts(data, size as usize);
                let values: Vec<i32> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32).collect();
                samples.extend(values.chunks_exact(channels).map(|c| (c.iter().sum::<i32>() / channels as i32) as i16));
                let _ = buffer.Unlock();
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            if samples.len() > rate as usize * 600 {
                return Err("This is longer than 10 minutes. Please use a shorter recording".into());
            }
        }
        if samples.is_empty() {
            return Err("There is no sound in this file".into());
        }
        Ok(Clip { samples, rate })
    }
}
