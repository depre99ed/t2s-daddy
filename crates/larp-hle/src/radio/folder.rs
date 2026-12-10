//! The player's own music folder (`LARP_MUSIC_DIR`), for those who have no Spotify: the audio
//! files in it (MP3, FLAC, OGG Vorbis, WAV, M4A / AAC / ALAC) are decoded by symphonia (pure
//! Rust, MPL-2.0) on a thread of ours. By default (`LARP_RADIO_MUSIC_INGAME`) the samples, resampled
//! to the game's mixer rate, go into a ring the mixer's thread adds to the radio's group
//! (`ingame.rs`); with `LARP_RADIO_MUSIC_INGAME=0` they are played through the default output of
//! Windows (WASAPI, shared mode) as any program's sound. The gain is ours (fades, volume, the follow
//! of the game's radio), nothing is fetched from anywhere: only the files the player put in the folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// The file extensions played.
const EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "oga", "wav", "m4a", "aac", "mp4"];
/// Folders are looked into this deep, for this many files at most.
const DEPTH: usize = 4;
const MAX_FILES: usize = 5000;

/// Whether `path` names a file of a kind that is played.
pub(crate) fn is_music(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// The music files in `dir` and its sub-folders, by name (case ignored, so that `02` comes before
/// `10` as the file manager shows them).
pub(crate) fn scan(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            if out.len() >= MAX_FILES {
                return;
            }
            let path = entry.path();
            if path.is_dir() {
                if depth < DEPTH {
                    walk(&path, depth + 1, out);
                }
            } else if is_music(&path) {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, 0, &mut files);
    files.sort_by_key(|p| natural_key(p));
    files
}

/// A name that sorts digits as numbers and letters without case.
fn natural_key(path: &Path) -> Vec<(u8, String, u64)> {
    let name = path.to_string_lossy().to_lowercase();
    let mut key = Vec::new();
    let mut chars = name.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut n = 0u64;
            while let Some(&d) = chars.peek() {
                let Some(v) = d.to_digit(10) else { break };
                n = n.saturating_mul(10).saturating_add(u64::from(v));
                chars.next();
            }
            key.push((0, String::new(), n));
        } else {
            let mut text = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    break;
                }
                text.push(d);
                chars.next();
            }
            key.push((1, text, 0));
        }
    }
    key
}

/// The order the files are played in: the list's, or a shuffle that plays every file once before
/// any is repeated. Going back goes back through what was played.
#[derive(Debug)]
pub(crate) struct Order {
    len: usize,
    order: Vec<usize>,
    pos: usize,
    shuffle: bool,
    seed: u64,
}

impl Order {
    pub(crate) fn new(len: usize, shuffle: bool, seed: u64) -> Self {
        let mut o = Order { len, order: Vec::new(), pos: 0, shuffle, seed: seed | 1 };
        o.refill();
        o
    }

    fn rand(&mut self) -> u64 {
        // xorshift64*
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn refill(&mut self) {
        let last = self.order.last().copied();
        self.order = (0..self.len).collect();
        if self.shuffle {
            for i in (1..self.len).rev() {
                let j = (self.rand() % (i as u64 + 1)) as usize;
                self.order.swap(i, j);
            }
            // The first of a new round is not the last of the one before.
            if self.len > 1 && Some(self.order[0]) == last {
                self.order.swap(0, 1);
            }
        }
        self.pos = 0;
    }

    /// The file playing now.
    pub(crate) fn current(&self) -> Option<usize> {
        self.order.get(self.pos).copied()
    }

    /// The next file (a new round after the last).
    pub(crate) fn next(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        self.pos += 1;
        if self.pos >= self.order.len() {
            self.refill();
        }
        self.current()
    }

    /// The file before (the last of the round from the first).
    pub(crate) fn previous(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        self.pos = if self.pos == 0 { self.order.len() - 1 } else { self.pos - 1 };
        self.current()
    }
}

/// Mixes interleaved frames of any channel count down to left and right (mono on both sides).
pub(crate) fn to_stereo(samples: &[f32], channels: usize, out: &mut std::collections::VecDeque<[f32; 2]>) {
    match channels {
        0 => {}
        1 => out.extend(samples.iter().map(|&s| [s, s])),
        n => out.extend(samples.chunks_exact(n).map(|f| [f[0], f[1]])),
    }
}

/// One linear step of resampling: the stereo frame at `frac` between `a` and `b`.
pub(crate) fn lerp(a: [f32; 2], b: [f32; 2], frac: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac]
}

/// Linear resampling of a stereo stream of unknown length: the frames come from `more`, which
/// pushes what it decodes at the back of the queue and says `false` at the end of the stream.
#[derive(Debug, Default)]
pub(crate) struct Resampler {
    queue: std::collections::VecDeque<[f32; 2]>,
    frac: f32,
}

impl Resampler {
    /// Fills `out` with frames at `step` source frames per output frame (`source rate / output
    /// rate`); the number made (less than `out.len()` only when the stream has ended).
    pub(crate) fn pull(&mut self, step: f32, out: &mut [[f32; 2]], mut more: impl FnMut(&mut std::collections::VecDeque<[f32; 2]>) -> bool) -> usize {
        for (n, slot) in out.iter_mut().enumerate() {
            while self.queue.len() < 2 {
                if !more(&mut self.queue) {
                    break;
                }
            }
            if self.queue.len() < 2 {
                return n;
            }
            *slot = lerp(self.queue[0], self.queue[1], self.frac);
            self.frac += step;
            while self.frac >= 1.0 && self.queue.len() > 1 {
                self.frac -= 1.0;
                self.queue.pop_front();
            }
        }
        out.len()
    }
}

/// What the thread is asked.
enum Cmd {
    Play,
    Pause,
    Next,
    Previous,
    Stop,
}

/// The player: a handle to its thread.
pub(crate) struct Player {
    tx: Sender<Cmd>,
    gain: Arc<AtomicU32>,
    /// The frames given to the output so far (read by the tests).
    #[cfg_attr(not(test), allow(dead_code))]
    played: Arc<AtomicU64>,
    done: Receiver<()>,
    /// What the thread was last told: play (`true`) or pause.
    playing: Arc<AtomicBool>,
    /// The name of the track being played ("Artist — Title" from its tags, else its file's name).
    now: Arc<std::sync::Mutex<Option<String>>>,
}

impl Player {
    /// Starts the thread on `files`, paused.
    /// `in_game`: the samples go to the game's mixer (`ingame.rs`) instead of the system's output.
    pub(crate) fn start(files: Vec<PathBuf>, shuffle: bool, in_game: bool) -> Player {
        let (tx, rx) = channel();
        let (done_tx, done) = channel();
        let gain = Arc::new(AtomicU32::new(0f32.to_bits()));
        let g = Arc::clone(&gain);
        let ring = in_game.then(|| {
            let ring = Arc::new(super::ingame::Ring::new(Arc::clone(&gain)));
            super::ingame::install(Arc::clone(&ring));
            ring
        });
        let now = Arc::new(std::sync::Mutex::new(None));
        let name = Arc::clone(&now);
        let played = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&played);
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        let spawned = std::thread::Builder::new().name("music radio".to_owned()).spawn(move || {
            larp_tracy::thread_name("music radio");
            crate::modules::placement::background_thread();
            #[cfg(windows)]
            os::run(files, OrderSpec { shuffle, seed }, rx, g, counter, name, ring);
            #[cfg(not(windows))]
            let _ = (files, shuffle, seed, rx, g, counter, name, ring);
            let _ = done_tx.send(());
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "music radio: its thread did not start");
        }
        Player { tx, gain, played, done, playing: Arc::new(AtomicBool::new(false)), now }
    }

    /// The name of the track the thread has open (none before the first).
    pub(crate) fn now_playing(&self) -> Option<String> {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The gain the samples are played at, shared with the volume thread (`drive.rs`).
    pub(crate) fn gain_handle(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.gain)
    }

    /// The gain the samples are played at (0 to 1).
    #[cfg(test)]
    pub(crate) fn set_gain(&self, gain: f32) {
        self.gain.store(gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// The frames given to the output so far (for the tests).
    #[cfg(test)]
    pub(crate) fn frames_played(&self) -> u64 {
        self.played.load(Ordering::Relaxed)
    }

    /// Whether the thread was last told to play (its own state follows every command).
    pub(crate) fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    pub(crate) fn play(&self) {
        self.playing.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Play);
    }

    pub(crate) fn pause(&self) {
        self.playing.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Pause);
    }

    pub(crate) fn next(&self) {
        let _ = self.tx.send(Cmd::Next);
    }

    pub(crate) fn previous(&self) {
        let _ = self.tx.send(Cmd::Previous);
    }

    /// Ends the thread (waits for it a moment).
    pub(crate) fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
        let _ = self.done.recv_timeout(Duration::from_millis(500));
    }
}

/// How the thread builds its [`Order`] once it knows how many files there are.
struct OrderSpec {
    shuffle: bool,
    seed: u64,
}

#[cfg(windows)]
mod os {
    use std::collections::VecDeque;
    use std::fs::File;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::time::Duration;

    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::{FormatOptions, FormatReader};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows::core::GUID;

    use super::{Cmd, Order, OrderSpec, Receiver, RecvTimeoutError, Resampler, to_stereo};
    use crate::radio::ingame::{self, Ring};

    const BUFFER_HNS: i64 = 2_000_000;
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;

    /// One file being decoded and resampled.
    struct Track {
        format: Box<dyn FormatReader>,
        decoder: Box<dyn Decoder>,
        track_id: u32,
        rate: f32,
        resampler: Resampler,
        buf: Option<SampleBuffer<f32>>,
        ended: bool,
        /// "Artist — Title" from the file's tags, else the file's name.
        name: Option<String>,
    }

    /// The artist and the title a revision of the file's tags gives.
    fn tags_of(rev: &symphonia::core::meta::MetadataRevision, artist: &mut Option<String>, title: &mut Option<String>) {
        use symphonia::core::meta::StandardTagKey;
        for tag in rev.tags() {
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) if title.is_none() => *title = Some(tag.value.to_string()),
                Some(StandardTagKey::Artist) if artist.is_none() => *artist = Some(tag.value.to_string()),
                _ => {}
            }
        }
    }

    impl Track {
        fn open(path: &std::path::Path) -> Result<Track, String> {
            let file = File::open(path).map_err(|e| e.to_string())?;
            let stream = MediaSourceStream::new(Box::new(file), Default::default());
            let mut hint = Hint::new();
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                hint.with_extension(ext);
            }
            let mut probed = symphonia::default::get_probe()
                .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
                .map_err(|e| e.to_string())?;
            // The tags: those read before the format (ID3 on an mp3), then the format's own.
            let (mut artist, mut title) = (None, None);
            if let Some(meta) = probed.metadata.get()
                && let Some(rev) = meta.current()
            {
                tags_of(rev, &mut artist, &mut title);
            }
            if let Some(rev) = probed.format.metadata().current() {
                tags_of(rev, &mut artist, &mut title);
            }
            let name = crate::radio::title::display(artist.as_deref(), title.as_deref(), Some(path));
            let format = probed.format;
            let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("no audio track")?;
            let decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|e| e.to_string())?;
            let (track_id, rate) = (track.id, track.codec_params.sample_rate.unwrap_or(44_100) as f32);
            Ok(Track { format, decoder, track_id, rate, resampler: Resampler::default(), buf: None, ended: false, name })
        }

        /// Decodes one more packet into the queue; `false` at the end of the file.
        fn decode_more(&mut self, queue: &mut VecDeque<[f32; 2]>) -> bool {
            loop {
                let packet = match self.format.next_packet() {
                    Ok(p) => p,
                    Err(_) => {
                        self.ended = true;
                        return false;
                    }
                };
                if packet.track_id() != self.track_id {
                    continue;
                }
                match self.decoder.decode(&packet) {
                    Ok(decoded) => {
                        let spec = *decoded.spec();
                        self.rate = spec.rate as f32;
                        let need = decoded.capacity() as u64;
                        if self.buf.as_ref().is_none_or(|b| (b.capacity() as u64) < need * spec.channels.count() as u64) {
                            self.buf = Some(SampleBuffer::new(need, spec));
                        }
                        let buf = self.buf.as_mut().unwrap();
                        buf.copy_interleaved_ref(decoded);
                        to_stereo(buf.samples(), spec.channels.count(), queue);
                        return true;
                    }
                    // A bad packet is skipped.
                    Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                    Err(_) => {
                        self.ended = true;
                        return false;
                    }
                }
            }
        }

        /// Fills `out` with frames at `device_rate`; the number made (less than `out.len()` only
        /// at the end of the file).
        fn pull(&mut self, out: &mut [[f32; 2]], device_rate: f32) -> usize {
            let step = self.rate / device_rate;
            let mut resampler = std::mem::take(&mut self.resampler);
            // The rate is the packet's, read as it is decoded: the step follows it from the next call.
            let made = resampler.pull(step, out, |queue| !self.ended && self.decode_more(queue));
            self.resampler = resampler;
            made
        }
    }

    pub(super) fn run(
        files: Vec<std::path::PathBuf>,
        spec: OrderSpec,
        rx: Receiver<Cmd>,
        gain: Arc<AtomicU32>,
        played: Arc<AtomicU64>,
        name: Arc<std::sync::Mutex<Option<String>>>,
        ring: Option<Arc<Ring>>,
    ) {
        if let Some(ring) = ring {
            // The game's mixer plays it: no output of ours is opened.
            play_in_game(files, spec, rx, played, name, &ring);
            return;
        }
        // SAFETY: a thread of ours, once; the COM calls below follow the haptics player's pattern.
        let result = unsafe { play(files, spec, rx, gain, played, name) };
        if let Err(e) = result {
            tracing::warn!(error = %e, "music radio: the output could not be used; no music");
        }
    }

    /// One command of the thread; `true` for a stop. `drop_queued` is told when what is already
    /// decoded must not be heard (a pause, a skip).
    fn apply(c: Cmd, order: &mut Order, track: &mut Option<Track>, paused: &mut bool, drop_queued: &mut bool) -> bool {
        match c {
            Cmd::Stop => return true,
            Cmd::Play => *paused = false,
            Cmd::Pause => {
                *paused = true;
                *drop_queued = true;
            }
            Cmd::Next => {
                order.next();
                *track = None;
                *drop_queued = true;
            }
            Cmd::Previous => {
                order.previous();
                *track = None;
                *drop_queued = true;
            }
        }
        false
    }

    /// Opens the file the order points at (skipping those that cannot be opened); `None` when
    /// none can.
    fn open_current(files: &[std::path::PathBuf], order: &mut Order, name: &std::sync::Mutex<Option<String>>) -> Option<Track> {
        let mut tries = 0;
        while tries < files.len() {
            let index = order.current()?;
            match Track::open(&files[index]) {
                Ok(t) => {
                    tracing::info!(track = index + 1, of = files.len(), "music radio: playing");
                    *name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = t.name.clone();
                    return Some(t);
                }
                Err(e) => {
                    tracing::warn!(track = index + 1, %e, "music radio: a file could not be opened, skipped");
                    order.next();
                    tries += 1;
                }
            }
        }
        None
    }

    /// The player for the game's mixer: decodes and resamples to its rate ahead of the mixer
    /// (150 ms of frames queued in the ring), which reads the ring and applies the gain.
    fn play_in_game(
        files: Vec<std::path::PathBuf>,
        spec: OrderSpec,
        rx: Receiver<Cmd>,
        played: Arc<AtomicU64>,
        name: Arc<std::sync::Mutex<Option<String>>>,
        ring: &Ring,
    ) {
        tracing::info!(files = files.len(), "music radio: playing in the game's mixer");
        let mut order = Order::new(files.len(), spec.shuffle, spec.seed);
        let mut track: Option<Track> = None;
        let mut paused = true;
        let mut frames = vec![[0f32; 2]; 2048];
        loop {
            let wait = if paused || track.is_none() { Duration::from_millis(30) } else { Duration::from_millis(15) };
            let mut cmd = match rx.recv_timeout(wait) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(Cmd::Stop),
            };
            let mut drop_queued = false;
            while let Some(c) = cmd.take() {
                if apply(c, &mut order, &mut track, &mut paused, &mut drop_queued) {
                    ring.flush();
                    return;
                }
                cmd = rx.try_recv().ok();
            }
            if drop_queued {
                ring.flush();
            }
            if paused || files.is_empty() {
                continue;
            }
            if track.is_none() {
                track = open_current(&files, &mut order, &name);
            }
            let Some(current) = track.as_mut() else {
                // Nothing can be played: wait for a command.
                std::thread::sleep(Duration::from_millis(200));
                continue;
            };
            let room = ingame::AHEAD.saturating_sub(ring.queued()).min(frames.len());
            if room < 256 {
                continue;
            }
            let got = current.pull(&mut frames[..room], ingame::MIXER_RATE);
            if got < room {
                // The file ended: the next one carries on in the following round.
                order.next();
                track = None;
            }
            let pushed = ring.push(&frames[..got]);
            played.fetch_add(pushed as u64, Ordering::Relaxed);
        }
    }

    unsafe fn play(
        files: Vec<std::path::PathBuf>,
        spec: OrderSpec,
        rx: Receiver<Cmd>,
        gain: Arc<AtomicU32>,
        played: Arc<AtomicU64>,
        name: Arc<std::sync::Mutex<Option<String>>>,
    ) -> windows::core::Result<()> {
        // SAFETY: COM calls with parameters built here; the render buffer is written only between
        // `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            if format.is_null() {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(-1)));
            }
            let f = *format;
            let float = f.wFormatTag == FLOAT_TAG
                || (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22 && (format as *const u8).add(24).cast::<GUID>().read_unaligned().data1 == 3);
            let (channels, rate, bits) = (usize::from(f.nChannels), f.nSamplesPerSec as f32, f.wBitsPerSample);
            let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            init?;
            if !float || bits != 32 || channels < 2 {
                tracing::warn!(float, bits, channels, "music radio: the output's mix format is not 32-bit float with two channels or more; no music");
                return Ok(());
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            tracing::info!(channels, rate, files = files.len(), "music radio: the output is open");
            let mut order = Order::new(files.len(), spec.shuffle, spec.seed);
            let mut track: Option<Track> = None;
            let mut paused = true;
            let mut current_gain = 0f32;
            let mut frames = vec![[0f32; 2]; size as usize];
            // The car's acoustics (`cabin.rs`), at the output's rate, starting where the scene is.
            let mut acoustics = crate::radio::cabin::Cabin::new(rate, crate::radio::cabin::target(crate::radio::cabin::place()));
            // A track that starts comes in over a few milliseconds (no click at a skip).
            let ramp_len = ((rate * 0.03) as usize).max(1);
            let mut ramp = ramp_len;
            loop {
                // The commands: wait for one while there is nothing to play.
                // While it plays it wakes about 65 times a second to keep about 70 ms in the output.
                let wait = if paused || track.is_none() { Duration::from_millis(30) } else { Duration::from_millis(15) };
                let mut cmd = match rx.recv_timeout(wait) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => Some(Cmd::Stop),
                };
                // The output's own buffer keeps what it holds: only the in-game ring is cut short.
                let mut drop_queued = false;
                while let Some(c) = cmd.take() {
                    if apply(c, &mut order, &mut track, &mut paused, &mut drop_queued) {
                        let _ = client.Stop();
                        return Ok(());
                    }
                    cmd = rx.try_recv().ok();
                }
                if paused || files.is_empty() {
                    continue;
                }
                // The file to play.
                if track.is_none() {
                    track = open_current(&files, &mut order, &name);
                    ramp = 0;
                }
                let Some(current) = track.as_mut() else {
                    // Nothing can be played: wait for a command.
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                };
                let padding = client.GetCurrentPadding()?;
                // About 70 ms queued: enough at a wake every 15 ms, short so that the car's direction
                // and the fades follow the game closely.
                let fill = ((rate * 0.07) as u32).min(size);
                let room = fill.saturating_sub(padding).min(2048) as usize;
                if room < 256 {
                    continue;
                }
                let got = current.pull(&mut frames[..room], rate);
                if got < room {
                    // The file ended: the next one carries on in the following round.
                    order.next();
                    track = None;
                }
                if got == 0 {
                    continue;
                }
                for f in frames[..got].iter_mut() {
                    if ramp >= ramp_len {
                        break;
                    }
                    let g = (ramp as f32 / ramp_len as f32).powi(2);
                    f[0] *= g;
                    f[1] *= g;
                    ramp += 1;
                }
                if crate::radio::cabin::enabled() {
                    acoustics.process(&mut frames[..got], crate::radio::cabin::target(crate::radio::cabin::place()));
                }
                let target = f32::from_bits(gain.load(Ordering::Relaxed));
                let data = render.GetBuffer(got as u32)? as *mut f32;
                let out = std::slice::from_raw_parts_mut(data, got * channels);
                for (i, frame) in frames[..got].iter().enumerate() {
                    let g = current_gain + (target - current_gain) * (i + 1) as f32 / got as f32;
                    let o = &mut out[i * channels..(i + 1) * channels];
                    o.fill(0.0);
                    o[0] = (frame[0] * g).clamp(-1.0, 1.0);
                    o[1] = (frame[1] * g).clamp(-1.0, 1.0);
                }
                current_gain = target;
                render.ReleaseBuffer(got as u32, 0)?;
                played.fetch_add(got as u64, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_known_audio_kinds_are_music() {
        for yes in ["a.mp3", "B.FLAC", "c.Ogg", "d.wav", "e.m4a", "f.aac"] {
            assert!(is_music(Path::new(yes)), "{yes}");
        }
        for no in ["a.txt", "cover.jpg", "mp3", "a.mp3.part", "dir/"] {
            assert!(!is_music(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn the_folder_is_scanned_in_natural_order_into_its_sub_folders() {
        let dir = std::env::temp_dir().join(format!("larp-music-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("album")).unwrap();
        for name in ["10 b.mp3", "2 a.mp3", "Z.flac", "notes.txt", "album/01.ogg"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let found: Vec<String> = scan(&dir).iter().map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/")).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found, vec!["2 a.mp3", "10 b.mp3", "album/01.ogg", "Z.flac"]);
        assert!(scan(Path::new("D:/this/folder/does/not/exist")).is_empty());
    }

    #[test]
    fn natural_order_puts_2_before_10() {
        assert!(natural_key(Path::new("2 a.mp3")) < natural_key(Path::new("10 b.mp3")));
        assert!(natural_key(Path::new("a.mp3")) < natural_key(Path::new("B.mp3")));
    }

    #[test]
    fn in_order_the_list_goes_round_and_back() {
        let mut o = Order::new(3, false, 7);
        assert_eq!(o.current(), Some(0));
        assert_eq!((o.next(), o.next(), o.next(), o.next()), (Some(1), Some(2), Some(0), Some(1)));
        assert_eq!(o.previous(), Some(0));
        assert_eq!(o.previous(), Some(2), "back from the first goes to the last");
        assert_eq!(Order::new(0, false, 1).next(), None);
    }

    #[test]
    fn shuffled_every_file_plays_once_per_round_and_a_round_never_begins_with_the_last_file() {
        let mut o = Order::new(6, true, 12345);
        let mut last = None;
        for _ in 0..8 {
            let mut round = vec![o.current().unwrap()];
            for _ in 0..5 {
                round.push(o.next().unwrap());
            }
            if let Some(l) = last {
                assert_ne!(round[0], l);
            }
            last = round.last().copied();
            let mut sorted = round.clone();
            sorted.sort();
            assert_eq!(sorted, vec![0, 1, 2, 3, 4, 5], "{round:?}");
            o.next();
        }
    }

    #[test]
    fn channels_are_mixed_down_to_two() {
        let mut q = std::collections::VecDeque::new();
        to_stereo(&[0.5, -0.5], 1, &mut q);
        to_stereo(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], 3, &mut q);
        assert_eq!(q.iter().copied().collect::<Vec<_>>(), vec![[0.5, 0.5], [-0.5, -0.5], [0.1, 0.2], [0.4, 0.5]]);
        assert_eq!(lerp([0.0, 1.0], [1.0, 0.0], 0.25), [0.25, 0.75]);
    }

    /// A source of `total` stereo frames that rise by 0.001 each, given 100 at a time.
    fn ramp_source(total: usize) -> impl FnMut(&mut std::collections::VecDeque<[f32; 2]>) -> bool {
        let mut next = 0usize;
        move |q| {
            if next >= total {
                return false;
            }
            for _ in 0..100.min(total - next) {
                q.push_back([next as f32 * 0.001, -(next as f32) * 0.001]);
                next += 1;
            }
            true
        }
    }

    #[test]
    fn the_same_rate_gives_the_same_frames() {
        let mut r = Resampler::default();
        let mut out = vec![[0.0f32; 2]; 50];
        assert_eq!(r.pull(1.0, &mut out, ramp_source(1000)), 50);
        for (i, f) in out.iter().enumerate() {
            assert!((f[0] - i as f32 * 0.001).abs() < 1e-6 && (f[1] + i as f32 * 0.001).abs() < 1e-6, "{i}: {f:?}");
        }
    }

    #[test]
    fn a_rate_of_44100_is_brought_to_48000_without_changing_the_signal() {
        // A ramp stays a ramp under linear resampling: output frame n is at 44100/48000 * n.
        let step = 44_100.0 / 48_000.0;
        let mut r = Resampler::default();
        let mut more = ramp_source(5000);
        let mut out = vec![[0.0f32; 2]; 480];
        assert_eq!(r.pull(step, &mut out, &mut more), 480);
        for (n, f) in out.iter().enumerate() {
            let want = n as f32 * step * 0.001;
            assert!((f[0] - want).abs() < 1e-4, "{n}: {} vs {want}", f[0]);
        }
        // The next call carries on where this one stopped (no gap, no repeat).
        let mut next = vec![[0.0f32; 2]; 10];
        r.pull(step, &mut next, &mut more);
        let want = 480.0 * step * 0.001;
        assert!((next[0][0] - want).abs() < 1e-4, "{} vs {want}", next[0][0]);
    }

    #[test]
    fn a_stream_that_ends_gives_what_it_had_and_a_count_below_the_request() {
        let mut r = Resampler::default();
        let mut out = vec![[0.0f32; 2]; 400];
        // 48 kHz material resampled to 24 kHz-like step 2: 300 source frames give about 150.
        let made = r.pull(2.0, &mut out, ramp_source(300));
        assert!((148..=150).contains(&made), "{made}");
        assert_eq!(r.pull(2.0, &mut out, ramp_source(0)), 0, "nothing more once it has ended");
    }

    #[test]
    fn a_rate_of_96000_is_brought_down_to_48000() {
        let mut r = Resampler::default();
        let mut out = vec![[0.0f32; 2]; 100];
        assert_eq!(r.pull(2.0, &mut out, ramp_source(1000)), 100);
        assert!((out[10][0] - 0.020).abs() < 1e-5, "{}", out[10][0]);
    }

    /// Plays a two-second tone (a WAV the test writes) on the real output at a very low gain, to
    /// see that decoding, resampling and the output work, and that a pause stops the output. By
    /// hand: `cargo test -p larp-hle plays_a_wav -- --ignored --nocapture` (it is faintly heard).
    #[cfg(windows)]
    #[test]
    #[ignore = "plays a tone on the default output"]
    fn plays_a_wav_file_on_the_default_output() {
        let dir = std::env::temp_dir().join(format!("larp-music-play-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rate = 44_100u32;
        let samples: Vec<i16> = (0..rate * 2).flat_map(|i| {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12000.0) as i16;
            [v, v]
        }).collect();
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + samples.len() as u32 * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0002_0001, rate, rate * 4, 0x0010_0004] {
            wav.extend_from_slice(&v.to_le_bytes());
        }
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(samples.len() as u32 * 2).to_le_bytes());
        for s in &samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(dir.join("tone.wav"), &wav).unwrap();
        let files = scan(&dir);
        assert_eq!(files.len(), 1);
        let player = Player::start(files, false, false);
        player.set_gain(0.03);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(player.frames_played(), 0, "paused until told to play");
        player.play();
        std::thread::sleep(Duration::from_millis(1500));
        let playing = player.frames_played();
        player.pause();
        std::thread::sleep(Duration::from_millis(300));
        let paused = player.frames_played();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(player.frames_played(), paused, "a pause stops the output");
        player.stop();
        let _ = std::fs::remove_dir_all(&dir);
        println!("frames given to the output: {playing} in 1.5 s");
        assert!(playing > 40_000, "{playing}");
    }
}
