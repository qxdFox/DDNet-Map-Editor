//! Decoding Opus files and playing them.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use ogg::PacketReader;
use std::io::Cursor;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use unsafe_libopus::{OpusDecoder, opus_decode, opus_decoder_create, opus_decoder_destroy};

/// Opus always decodes to this many samples per second.
const RATE: u32 = 48_000;
/// The most samples of one packet, which are 120 ms
const MAX_PACKET: usize = 5760;
/// What is longer is cut off, so that a broken file cannot fill the memory.
const MAX_SECONDS: usize = 20 * 60;

/// A left and a right value for each point in time
type Samples = Vec<[i16; 2]>;

struct Decoder {
    decoder: *mut OpusDecoder,
    channels: usize,
    buffer: Vec<i16>,
}

impl Decoder {
    fn new(channels: usize) -> Result<Self, String> {
        let mut error = 0;
        // SAFETY: `error` is valid, and wrong numbers of channels are reported as errors.
        let decoder = unsafe { opus_decoder_create(RATE as i32, channels as i32, &mut error) };
        if decoder.is_null() || error != 0 {
            return Err(format!("the decoder could not be created ({error})"));
        }
        Ok(Self {
            decoder,
            channels,
            buffer: vec![0; MAX_PACKET * channels],
        })
    }

    /// Appends the samples of a packet. Broken packets are left out.
    fn decode(&mut self, packet: &[u8], samples: &mut Samples) {
        // An empty packet would be taken for one that was lost.
        let Ok(length @ 1..) = i32::try_from(packet.len()) else {
            return;
        };
        // SAFETY: The decoder exists until this is dropped, `length` is that of the packet, and
        // the buffer has space for `MAX_PACKET` samples of all channels.
        let count = unsafe {
            opus_decode(
                self.decoder,
                packet.as_ptr(),
                length,
                self.buffer.as_mut_ptr(),
                MAX_PACKET as i32,
                0,
            )
        };
        let count = usize::try_from(count).unwrap_or(0).min(MAX_PACKET);
        let decoded = self.buffer[..count * self.channels].chunks_exact(self.channels);
        samples.extend(decoded.map(|s| [s[0], s[self.channels - 1]]));
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: It was created in `new` and is not used after this.
        unsafe { opus_decoder_destroy(self.decoder) };
    }
}

struct Header {
    channels: usize,
    /// Samples at the start that are not part of the sound
    skip: usize,
    /// Factor for all samples
    gain: f32,
}

fn header(packet: &[u8]) -> Result<Header, String> {
    if packet.len() < 19 || !packet.starts_with(b"OpusHead") {
        return Err("it is not an Opus file".into());
    }
    let number = |at: usize| [packet[at], packet[at + 1]];
    let channels = packet[9] as usize;
    if !(1..=2).contains(&channels) {
        return Err("only sounds with one or two channels are possible".into());
    }
    Ok(Header {
        channels,
        skip: u16::from_le_bytes(number(10)) as usize,
        gain: 10f32.powf(i16::from_le_bytes(number(16)) as f32 / 256.0 / 20.0),
    })
}

type Reader<'a> = PacketReader<Cursor<&'a [u8]>>;

/// Reads the header and returns it with the number of the stream.
fn start(bytes: &[u8]) -> Result<(Reader<'_>, Header, u32), String> {
    let mut reader = PacketReader::new(Cursor::new(bytes));
    let packet = reader.read_packet().map_err(|e| e.to_string())?;
    let packet = packet.ok_or("the file is empty")?;
    Ok((reader, header(&packet.data)?, packet.stream_serial()))
}

/// Whether a file contains a sound that DDNet can play, without decoding all of it
pub fn check(bytes: &[u8]) -> Result<(), String> {
    start(bytes).map(|_| ())
}

fn decode(bytes: &[u8]) -> Result<Samples, String> {
    let (mut reader, header, stream) = start(bytes)?;
    let mut decoder = Decoder::new(header.channels)?;
    let mut samples = vec![];
    let mut end = None;
    // The second packet contains the title and similar things.
    let mut comments = true;
    // What was read before a broken part can still be played.
    while let Ok(Some(packet)) = reader.read_packet() {
        if packet.stream_serial() != stream || std::mem::take(&mut comments) {
            continue;
        }
        decoder.decode(&packet.data, &mut samples);
        if packet.last_in_stream() {
            end = usize::try_from(packet.absgp_page()).ok();
            break;
        }
        if samples.len() > MAX_SECONDS * RATE as usize {
            break;
        }
    }
    samples.truncate(end.unwrap_or(usize::MAX).min(MAX_SECONDS * RATE as usize));
    samples.drain(..header.skip.min(samples.len()));
    if samples.is_empty() {
        return Err("it contains no sound".into());
    }
    if header.gain != 1.0 {
        let all = samples.as_flattened_mut().iter_mut();
        all.for_each(|s| *s = (*s as f32 * header.gain) as i16);
    }
    Ok(samples)
}

#[derive(Default)]
struct Voice {
    samples: Arc<Samples>,
    /// In samples of the sound
    position: f64,
    playing: bool,
}

impl Voice {
    /// The value at the current position, which then moves on
    fn next(&mut self, step: f64) -> [f32; 2] {
        let index = self.position as usize;
        let Some(a) = self.samples.get(index).filter(|_| self.playing) else {
            if self.playing {
                (self.playing, self.position) = (false, 0.0);
            }
            return [0.0; 2];
        };
        let b = self.samples.get(index + 1).unwrap_or(a);
        let part = (self.position - index as f64) as f32;
        self.position += step;
        [0, 1].map(|i| (a[i] as f32 * (1.0 - part) + b[i] as f32 * part) / 32768.0)
    }
}

/// Plays one sound at a time.
#[derive(Default)]
pub struct Player {
    /// The file that was loaded last
    source: Option<Arc<Vec<u8>>>,
    decoding: Option<Receiver<Result<Samples, String>>>,
    voice: Arc<Mutex<Voice>>,
    /// Only exists while something is played.
    stream: Option<cpal::Stream>,
}

impl Player {
    /// Loads a sound in the background, if it is not the one that is already loaded.
    pub fn load(&mut self, source: Option<&Arc<Vec<u8>>>) {
        let same = match (&self.source, source) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.stream = None;
        *self.voice.lock().unwrap() = Voice::default();
        self.source = source.cloned();
        self.decoding = source.cloned().map(|source| {
            let (sender, receiver) = channel();
            // Nobody waits for it if another sound was loaded meanwhile.
            std::thread::spawn(move || drop(sender.send(decode(&source))));
            receiver
        });
    }

    /// Has to be called in every frame. Returns what went wrong.
    pub fn update(&mut self) -> Result<(), String> {
        let decoded = self.decoding.as_ref().map(|d| d.try_recv());
        match decoded {
            Some(Ok(result)) => {
                self.decoding = None;
                self.voice.lock().unwrap().samples = Arc::new(result?);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.decoding = None;
                return Err("it could not be decoded".into());
            }
            _ => {}
        }
        if self.stream.is_some() && !self.is_playing() {
            self.stream = None;
        }
        Ok(())
    }

    pub fn is_loading(&self) -> bool {
        self.decoding.is_some()
    }

    pub fn is_playing(&self) -> bool {
        self.voice.lock().unwrap().playing
    }

    /// The current position and the length in seconds
    pub fn time(&self) -> [f64; 2] {
        let voice = self.voice.lock().unwrap();
        let length = voice.samples.len() as f64;
        [voice.position.min(length), length].map(|v| v / RATE as f64)
    }

    /// Continues at another position, from 0 to 1.
    pub fn seek(&mut self, position: f64) {
        let mut voice = self.voice.lock().unwrap();
        voice.position = voice.samples.len() as f64 * position.clamp(0.0, 1.0);
    }

    pub fn pause(&mut self) {
        self.voice.lock().unwrap().playing = false;
        self.stream = None;
    }

    pub fn play(&mut self) -> Result<(), String> {
        if self.voice.lock().unwrap().samples.is_empty() {
            return Ok(());
        }
        self.voice.lock().unwrap().playing = true;
        let (playing, failed) = (self.voice.clone(), self.voice.clone());
        let fill = move |rate: u32, out: &mut [[f32; 2]]| {
            let step = RATE as f64 / rate.max(1) as f64;
            let mut voice = playing.lock().unwrap();
            out.iter_mut().for_each(|out| *out = voice.next(step));
        };
        // For example because the headphones were unplugged
        let fail = move || failed.lock().unwrap().playing = false;
        let stream = open(fill, fail);
        if stream.is_err() {
            self.pause();
        }
        self.stream = Some(stream?);
        Ok(())
    }
}

/// Starts to play on the default device of the system. `fill` gets the samples per second and has
/// to write the next samples, and `fail` is called when the device is gone.
pub fn open(
    fill: impl FnMut(u32, &mut [[f32; 2]]) + Send + 'static,
    fail: impl FnMut() + Send + 'static,
) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_output_device();
    let device = device.ok_or("there is no audio device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let format = config.sample_format();
    let config = config.config();
    let stream = match format {
        SampleFormat::F32 => stream::<f32>(&device, &config, fill, fail),
        SampleFormat::I16 => stream::<i16>(&device, &config, fill, fail),
        SampleFormat::U16 => stream::<u16>(&device, &config, fill, fail),
        SampleFormat::I32 => stream::<i32>(&device, &config, fill, fail),
        _ => return Err(format!("the audio device uses the unknown format {format}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut fill: impl FnMut(u32, &mut [[f32; 2]]) + Send + 'static,
    mut fail: impl FnMut() + Send + 'static,
) -> Result<cpal::Stream, String> {
    let channels = config.channels.max(1) as usize;
    let rate = config.sample_rate.0;
    // Scripted test runs are silent.
    let volume = if cfg!(feature = "script") { 0.0 } else { 1.0 };
    let mut samples = vec![];
    let fill = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        samples.resize(out.len().div_ceil(channels), [0.0; 2]);
        fill(rate, &mut samples);
        for (frame, sample) in out.chunks_mut(channels).zip(&samples) {
            let [left, right] = sample.map(|v| (v * volume).clamp(-1.0, 1.0));
            for (i, out) in frame.iter_mut().enumerate() {
                *out = T::from_sample(match (channels, i) {
                    (1, _) => (left + right) / 2.0,
                    (_, 0) => left,
                    (_, 1) => right,
                    _ => 0.0,
                });
            }
        }
    };
    let stream = device.build_output_stream(config, fill, move |_| fail(), None);
    stream.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogg::{PacketWriteEndInfo, PacketWriter};
    use unsafe_libopus::{
        OPUS_APPLICATION_AUDIO, opus_encode, opus_encoder_create, opus_encoder_destroy,
    };

    const SKIP: usize = 312;

    /// A tone of `length` samples whose right side is silent
    fn tone(channels: usize, length: usize) -> Vec<u8> {
        let mut file = vec![];
        let mut writer = PacketWriter::new(&mut file);
        let mut head = b"OpusHead\x01".to_vec();
        head.push(channels as u8);
        head.extend((SKIP as u16).to_le_bytes());
        head.extend(RATE.to_le_bytes());
        head.extend([0; 3]);
        let page = PacketWriteEndInfo::EndPage;
        writer.write_packet(head, 1, page, 0).unwrap();
        let tags = b"OpusTags\0\0\0\0\0\0\0\0".to_vec();
        writer.write_packet(tags, 1, page, 0).unwrap();
        let mut error = 0;
        let encoder = unsafe {
            opus_encoder_create(
                RATE as i32,
                channels as i32,
                OPUS_APPLICATION_AUDIO,
                &mut error,
            )
        };
        assert_eq!(error, 0);
        let packets = (length + SKIP).div_ceil(960);
        for packet in 0..packets {
            let samples: Vec<i16> = (0..960 * channels)
                .map(|i| match i % channels {
                    0 => (((packet * 960 + i / channels) as f32 * 0.05).sin() * 9000.0) as i16,
                    _ => 0,
                })
                .collect();
            let mut data = vec![0; 4000];
            let size =
                unsafe { opus_encode(encoder, samples.as_ptr(), 960, data.as_mut_ptr(), 4000) };
            data.truncate(size as usize);
            let (end, position) = match packet + 1 == packets {
                true => (PacketWriteEndInfo::EndStream, length + SKIP),
                false => (page, (packet + 1) * 960),
            };
            writer.write_packet(data, 1, end, position as u64).unwrap();
        }
        unsafe { opus_encoder_destroy(encoder) };
        file
    }

    fn loudness(samples: &Samples, side: usize) -> f64 {
        let sum: f64 = samples.iter().map(|s| (s[side] as f64).powi(2)).sum();
        (sum / samples.len() as f64).sqrt()
    }

    #[test]
    fn sounds_are_decoded_with_their_exact_length() {
        for channels in [1, 2] {
            let file = tone(channels, 20_000);
            check(&file).unwrap();
            let samples = decode(&file).unwrap();
            assert_eq!(samples.len(), 20_000);
            let expected = 9000.0 / 2f64.sqrt();
            assert!((loudness(&samples, 0) / expected - 1.0).abs() < 0.05);
            let right = loudness(&samples, 1);
            match channels {
                1 => assert_eq!(right, loudness(&samples, 0)),
                _ => assert!(right < 100.0),
            }
        }
    }

    #[test]
    fn broken_sounds_do_no_harm() {
        let file = tone(1, 5_000);
        assert!(check(b"").is_err() && check(b"OpusHead").is_err());
        for end in (0..file.len()).step_by(37) {
            let _ = decode(&file[..end]);
        }
        for at in (0..file.len()).step_by(5) {
            let mut file = file.clone();
            file[at] ^= 0x55;
            let _ = decode(&file);
        }
        // Pages with wrong checksums are left out, so the decoder is also tested without them.
        let mut decoder = Decoder::new(2).unwrap();
        let mut samples = vec![];
        let mut value = 1u32;
        for length in 0..600 {
            let packet: Vec<u8> = (0..length)
                .map(|_| {
                    value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (value >> 24) as u8
                })
                .collect();
            decoder.decode(&packet, &mut samples);
        }
    }

    #[test]
    fn playing_ends_at_the_start() {
        let mut voice = Voice {
            samples: Arc::new(vec![[16384, 0], [0, 16384]]),
            position: 0.0,
            playing: true,
        };
        let played: Vec<_> = (0..5).map(|_| voice.next(0.5)).collect();
        let expected = [[0.5, 0.0], [0.25, 0.25], [0.0, 0.5], [0.0, 0.5], [0.0, 0.0]];
        assert_eq!(played, expected);
        assert!(!voice.playing && voice.position == 0.0);
    }
}
