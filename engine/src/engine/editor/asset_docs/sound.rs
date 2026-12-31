//! What is open in the tab of a sound: its wave, what to know about its file, and what the
//! user wants to hear. `sound_crusty` draws it; the host has the audio device and plays it.
//! Nothing here changes the file.

use std::io::Cursor;

use kira::sound::static_sound::StaticSoundData;

use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::metadata::size_in_words;
use crate::engine::audio::AudioEngine;

/// Enough for a screen of any width.
const BINS: usize = 4096;

/// What the device is to do next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundRequest {
    /// From this second on.
    Play(f32),
    Pause,
    Resume,
    Stop,
    Seek(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Playing {
    #[default]
    Stopped,
    Runs,
    Paused,
}

pub struct SoundDoc {
    /// Below the content folder.
    pub path: String,
    files: AssetFiles,
    pub sound: StaticSoundData,
    pub facts: Vec<(&'static str, String)>,
    /// The least and the most of each part of it, for the left and the right one. The right
    /// one is empty if the file has only one channel.
    pub wave: [Vec<(f32, f32)>; 2],
    /// In seconds.
    pub length: f32,
    pub playing: Playing,
    /// The second that is heard now, or from which on it will be.
    pub now: f32,
    pub is_looped: bool,
    /// From 0 to 100, only of what is heard here.
    pub volume: f32,
    pub requests: Vec<SoundRequest>,
    /// Not known before the first try.
    pub has_device: bool,
    /// The file changed and cannot be read any more, or the sound cannot be played.
    pub problem: Option<String>,
}

impl SoundDoc {
    pub fn open(files: AssetFiles, path: &str) -> Result<Self, String> {
        let bytes = files.read_bytes(path).map_err(|e| e.to_string())?;
        let channels = channels_of(&bytes);
        let size = bytes.len() as u64;
        let sound = StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        if sound.frames.is_empty() || sound.sample_rate == 0 {
            return Err("there is no sound in it".into());
        }
        let length = sound.frames.len() as f32 / sound.sample_rate as f32;
        let ending = path.rsplit('.').next().unwrap_or_default();
        let mut facts = vec![(
            "Sample rate",
            format!("{} Hz", with_commas(sound.sample_rate)),
        )];
        facts.extend(channels.map(|count| ("Channels", channels_in_words(count))));
        facts.extend([
            ("Format", ending.to_uppercase()),
            ("File size", size_in_words(size)),
        ]);
        let one = |right: bool| match right && channels == Some(1) {
            true => Vec::new(),
            false => wave_of(&sound, right),
        };
        Ok(Self {
            path: path.into(),
            files,
            wave: [one(false), one(true)],
            sound,
            facts,
            length,
            playing: Playing::Stopped,
            now: 0.0,
            is_looped: false,
            volume: 100.0,
            requests: Vec::new(),
            has_device: true,
            problem: None,
        })
    }

    /// Another program wrote the file.
    pub fn file_changed(&mut self) {
        match Self::open(self.files.clone(), &self.path) {
            Ok(new) => {
                let (is_looped, volume) = (self.is_looped, self.volume);
                *self = Self {
                    is_looped,
                    volume,
                    requests: vec![SoundRequest::Stop],
                    ..new
                };
            }
            Err(why) => {
                let why = format!("The file changed and cannot be read: {why}");
                self.problem = Some(why);
            }
        }
    }

    /// What the button and the key do.
    pub fn play_or_pause(&mut self) {
        if !self.has_device {
            return;
        }
        self.requests.push(match self.playing {
            Playing::Runs => SoundRequest::Pause,
            Playing::Paused => SoundRequest::Resume,
            // At the end there is nothing left to hear.
            Playing::Stopped if self.now >= self.length => SoundRequest::Play(0.0),
            Playing::Stopped => SoundRequest::Play(self.now),
        });
    }

    pub fn stop(&mut self) {
        self.now = 0.0;
        self.requests.push(SoundRequest::Stop);
    }

    pub fn seek(&mut self, to: f32) {
        self.now = to;
        if self.playing != Playing::Stopped {
            self.requests.push(SoundRequest::Seek(to));
        }
    }

    /// Does what the user wants with the preview of `engine`, and takes over what is heard now.
    /// `is_heard`: the preview is of this sound. Returns whether it is then.
    pub fn play_with(&mut self, engine: Option<&mut AudioEngine>, mut is_heard: bool) -> bool {
        self.has_device = engine.is_some();
        let requests = std::mem::take(&mut self.requests);
        let Some(engine) = engine else {
            self.heard(None);
            return false;
        };
        for request in requests {
            match request {
                SoundRequest::Play(from) => {
                    let sound = self.sound.start_position(f64::from(from));
                    match engine.play_preview(sound) {
                        Ok(()) => is_heard = true,
                        Err(why) => self.problem = Some(format!("It cannot be played: {why}")),
                    }
                }
                _ if !is_heard => {}
                SoundRequest::Pause => engine.pause_preview(),
                SoundRequest::Resume => engine.resume_preview(),
                SoundRequest::Stop => engine.stop_preview(),
                SoundRequest::Seek(to) => engine.seek_preview(f64::from(to)),
            }
        }
        let now = engine.preview().filter(|_| is_heard);
        if now.is_some() {
            engine.set_preview(self.is_looped, self.decibels());
        }
        self.heard(now.map(|(runs, at)| match runs {
            true => (Playing::Runs, at as f32),
            false => (Playing::Paused, at as f32),
        }));
        now.is_some()
    }

    /// What the host heard of the device: `None` if it does not play this one any more.
    fn heard(&mut self, now: Option<(Playing, f32)>) {
        match now {
            Some((playing, at)) => (self.playing, self.now) = (playing, at.min(self.length)),
            None if self.playing != Playing::Stopped => {
                (self.playing, self.now) = (Playing::Stopped, 0.0);
            }
            None => {}
        }
    }

    /// As the device takes it.
    pub fn decibels(&self) -> f32 {
        match self.volume > 0.0 {
            true => 20.0 * (self.volume / 100.0).log10(),
            false => kira::Decibels::SILENCE.0,
        }
    }
}

fn wave_of(sound: &StaticSoundData, right: bool) -> Vec<(f32, f32)> {
    let per_bin = sound.frames.len().div_ceil(BINS).max(1);
    let of = |frame: &kira::Frame| if right { frame.right } else { frame.left };
    let bin = |frames: &[kira::Frame]| {
        let values = frames.iter().map(of);
        values.fold((f32::MAX, f32::MIN), |(least, most), it| {
            (least.min(it), most.max(it))
        })
    };
    sound.frames.chunks(per_bin).map(bin).collect()
}

/// The least and the most of `wave` from `from` to `to`, which are shares of it.
pub fn part_of(wave: &[(f32, f32)], from: f32, to: f32) -> (f32, f32) {
    let count = wave.len() as f32;
    let first = ((from * count) as usize).min(wave.len().saturating_sub(1));
    let last = ((to * count).ceil() as usize).clamp(first + 1, wave.len().max(first + 1));
    let part = wave.get(first..last.min(wave.len())).unwrap_or_default();
    let both = part.iter().copied();
    let both = both.reduce(|(a, b), (least, most)| (a.min(least), b.max(most)));
    both.unwrap_or_default()
}

fn channels_in_words(count: u8) -> String {
    match count {
        1 => "Mono".into(),
        2 => "Stereo".into(),
        more => more.to_string(),
    }
}

/// `44,100`.
fn with_commas(number: u32) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// From the head of the file: once it is decoded, every sound has two. `None` if the head is
/// not as expected.
fn channels_of(bytes: &[u8]) -> Option<u8> {
    let find = |what: &[u8]| {
        let head = &bytes[..bytes.len().min(4096)];
        head.windows(what.len()).position(|part| part == what)
    };
    match bytes {
        [b'R', b'I', b'F', b'F', ..] => bytes.get(find(b"fmt ")? + 10).copied(),
        // In the first block, after its head and the sizes: 20 bits of the rate, then 3.
        [b'f', b'L', b'a', b'C', ..] => bytes.get(20).map(|it| (it >> 1 & 0b111) + 1),
        [b'O', b'g', b'g', b'S', ..] => bytes.get(find(b"\x01vorbis")? + 11).copied(),
        _ => mp3_channels(bytes),
    }
}

fn mp3_channels(bytes: &[u8]) -> Option<u8> {
    // Tags are before the first frame, and say how long they are with 7 bits a byte.
    let start = match bytes {
        [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => {
            let length = [a, b, c, d]
                .iter()
                .fold(0, |sum, it| sum << 7 | usize::from(**it));
            10 + length
        }
        _ => 0,
    };
    let frames = bytes.get(start..)?;
    let is_head = |it: &&[u8]| it[0] == 0xFF && it[1] & 0xE0 == 0xE0 && it[2] >> 4 != 0xF;
    let head = frames.windows(4).find(is_head)?;
    Some(if head[3] >> 6 == 0b11 { 1 } else { 2 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of 8,000 frames, with a loud half and a silent one.
    fn wav(channels: u16) -> Vec<u8> {
        let mut data = Vec::new();
        for frame in 0..8000 {
            for channel in 0..channels {
                let loud: i16 = if frame % 2 == 0 { 16384 } else { -16384 };
                let loud = if channel == 0 { loud } else { loud / 2 };
                data.extend((if frame < 4000 { loud } else { 0 }).to_le_bytes());
            }
        }
        let mut file = b"RIFF".to_vec();
        file.extend((36 + data.len() as u32).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        file.extend(1_u16.to_le_bytes());
        file.extend(channels.to_le_bytes());
        file.extend(8000_u32.to_le_bytes());
        file.extend((8000 * 2 * u32::from(channels)).to_le_bytes());
        file.extend((2 * channels).to_le_bytes());
        file.extend(16_u16.to_le_bytes());
        file.extend(b"data");
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(data);
        file
    }

    fn doc(channels: u16) -> SoundDoc {
        let folder = std::env::temp_dir();
        let name = format!(
            "crusty_sound_{}_{channels}_{:?}.wav",
            std::process::id(),
            std::thread::current().id()
        );
        std::fs::write(folder.join(&name), wav(channels)).unwrap();
        let doc = SoundDoc::open(AssetFiles::in_folder(&folder), &name).unwrap();
        std::fs::remove_file(folder.join(&name)).unwrap();
        doc
    }

    #[test]
    fn it_says_what_the_file_is() {
        let mono = doc(1);
        assert_eq!(mono.length, 1.0);
        assert_eq!(mono.facts[0].1, "8,000 Hz");
        assert_eq!(mono.facts[1].1, "Mono");
        assert!(mono.wave[1].is_empty());
        let stereo = doc(2);
        assert_eq!(stereo.facts[1].1, "Stereo");
        assert_eq!(part_of(&stereo.wave[0], 0.0, 0.2), (-0.5, 0.5));
        assert_eq!(part_of(&stereo.wave[1], 0.0, 0.2), (-0.25, 0.25));
        assert_eq!(part_of(&stereo.wave[0], 0.6, 1.0), (0.0, 0.0));
        assert_eq!(part_of(&[], 0.0, 1.0), (0.0, 0.0));
    }

    #[test]
    fn the_heads_of_other_formats_are_read() {
        let mut flac = b"fLaC".to_vec();
        flac.extend([0; 16]);
        flac.push(0b0000_0010);
        assert_eq!(channels_of(&flac), Some(2));
        let mut ogg = b"OggS".to_vec();
        ogg.extend([0; 24]);
        ogg.extend(b"\x01vorbis\0\0\0\0\x01");
        assert_eq!(channels_of(&ogg), Some(1));
        let mut mp3 = b"ID3\x04\0\0\0\0\0\x03abc".to_vec();
        mp3.extend([0xFF, 0xFB, 0x90, 0xC0]);
        assert_eq!(channels_of(&mp3), Some(1));
        assert_eq!(channels_of(b"nothing"), None);
    }

    #[test]
    fn the_button_goes_on_where_it_was() {
        let mut doc = doc(1);
        doc.seek(0.5);
        doc.play_or_pause();
        assert_eq!(doc.requests, [SoundRequest::Play(0.5)]);
        doc.heard(Some((Playing::Runs, 0.6)));
        doc.play_or_pause();
        doc.heard(Some((Playing::Paused, 0.6)));
        doc.play_or_pause();
        doc.seek(0.2);
        let rest = [
            SoundRequest::Pause,
            SoundRequest::Resume,
            SoundRequest::Seek(0.2),
        ];
        assert_eq!(doc.requests[1..], rest);
        // It came to its end.
        doc.heard(None);
        assert_eq!((doc.playing, doc.now), (Playing::Stopped, 0.0));
    }

    #[test]
    fn without_a_device_it_is_only_looked_at() {
        let mut doc = doc(1);
        doc.has_device = false;
        doc.play_or_pause();
        assert!(doc.requests.is_empty());
        doc.seek(0.5);
        doc.heard(None);
        assert_eq!(doc.now, 0.5);
    }

    #[test]
    fn the_volume_is_in_decibels() {
        let mut doc = doc(1);
        assert_eq!(doc.decibels(), 0.0);
        doc.volume = 50.0;
        assert!((doc.decibels() + 6.02).abs() < 0.01);
        doc.volume = 0.0;
        assert_eq!(doc.decibels(), kira::Decibels::SILENCE.0);
    }
}
