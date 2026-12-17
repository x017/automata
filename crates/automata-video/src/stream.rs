//! Playing a video: frames decoded ahead on a worker thread (or right
//! away, where there are no threads) and handed out at their time.

use std::collections::VecDeque;
use std::sync::mpsc::{
    self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, TrySendError,
};
use std::sync::Arc;
use std::time::Duration;

use crate::av1::{Av1Decoder, Picture};
use crate::container::Container;
use crate::sound::{self, Sound};
use crate::{VideoError, VideoInfo};

/// A decoded frame, ready to show.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// When it shows, in seconds from the start.
    pub time: f64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// RGBA8 pixels (sRGB), `width * height * 4` bytes, top row first.
    pub rgba: Arc<[u8]>,
}

/// How many decoded frames may wait (a little over 0.1 s at 30 fps).
const AHEAD: usize = 4;

/// Decoding from some packet onwards.
struct Decoding {
    container: Arc<Container>,
    decoder: Av1Decoder,
    threads: u32,
    /// The next packet to feed.
    next: usize,
    /// Pictures out of the decoder, not yet handed on.
    ready: VecDeque<Picture>,
    /// Frames before this time are decoded but not shown (after a seek).
    skip_before: f64,
    flushed: bool,
}

impl Decoding {
    fn new(container: Arc<Container>, threads: u32) -> Result<Self, VideoError> {
        Ok(Self {
            decoder: Av1Decoder::new(threads)?,
            container,
            threads,
            next: 0,
            ready: VecDeque::new(),
            skip_before: f64::NEG_INFINITY,
            flushed: false,
        })
    }

    /// Starts again from the last keyframe at or before `time`.
    fn seek(&mut self, time: f64) -> Result<(), VideoError> {
        let packets = &self.container.video;
        let at = packets
            .iter()
            .enumerate()
            .rev()
            .find(|(_, p)| p.keyframe && p.time <= time + 1e-6)
            .map_or(0, |(i, _)| i);
        self.decoder = Av1Decoder::new(self.threads)?;
        self.next = at;
        self.ready.clear();
        self.flushed = false;
        // Show the frame that covers `time`: anything a frame earlier.
        self.skip_before = time - self.container.frame_time() * 0.5;
        Ok(())
    }

    /// The next frame to show, or `None` at the end.
    fn next_frame(&mut self) -> Result<Option<Frame>, VideoError> {
        loop {
            while let Some(picture) = self.ready.pop_front() {
                let time = picture.timestamp as f64 / 1e9;
                if time + 1e-6 < self.skip_before {
                    continue;
                }
                let planes = &picture.planes;
                return Ok(Some(Frame {
                    time,
                    width: u32::try_from(planes.width).unwrap_or(0),
                    height: u32::try_from(planes.height).unwrap_or(0),
                    rgba: planes.to_rgba().into(),
                }));
            }
            if let Some(packet) = self.container.video.get(self.next).copied() {
                self.next += 1;
                let stamp = nanoseconds(packet.time);
                let out = self.decoder.decode(self.container.bytes(&packet), stamp)?;
                self.ready.extend(out);
            } else if !self.flushed {
                self.flushed = true;
                let out = self.decoder.finish()?;
                self.ready.extend(out);
            } else {
                return Ok(None);
            }
        }
    }
}

/// The first frame of a video's bytes.
pub(crate) fn first_frame(bytes: Arc<[u8]>) -> Result<Frame, VideoError> {
    let container = Arc::new(Container::parse(bytes)?);
    VideoInfo::of(&container).playable()?;
    Decoding::new(container, 1)?
        .next_frame()?
        .ok_or_else(|| VideoError::Decode("no frame decoded".into()))
}

/// Seconds as whole nanoseconds (the decoder's timestamps).
#[allow(clippy::cast_possible_truncation)] // video times are far inside i64's range
fn nanoseconds(seconds: f64) -> i64 {
    (seconds * 1e9).round() as i64
}

/// From the worker.
enum Message {
    Frame(u64, Frame),
    End(u64),
    Failed(VideoError),
}

/// To the worker.
enum Command {
    Seek(u64, f64),
}

enum Engine {
    Thread {
        commands: Sender<Command>,
        messages: Receiver<Message>,
        /// The sound track, decoded on its own thread so a long one
        /// doesn't hold back the first frames.
        sound: Receiver<Result<Option<Sound>, VideoError>>,
    },
    Inline(Box<Decoding>),
}

/// A video being played: ask it for the frame at a time.
///
/// Dropping it stops its worker.
pub struct VideoStream {
    info: VideoInfo,
    engine: Engine,
    /// Bumped by every seek; older frames are dropped.
    generation: u64,
    /// The next frame, held until its time comes.
    upcoming: Option<Frame>,
    sound: Option<Result<Option<Sound>, VideoError>>,
    /// [`Self::take_sound`] handed it out already.
    sound_taken: bool,
    ended: bool,
    error: Option<VideoError>,
    last_time: f64,
}

impl std::fmt::Debug for VideoStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoStream")
            .field("info", &self.info)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

/// Whether this platform decodes on a worker thread.
fn threads_available() -> bool {
    !cfg!(target_os = "emscripten")
}

impl VideoStream {
    /// Opens a video file for playing. Decoding starts at once, on a worker
    /// thread where there are threads.
    ///
    /// # Errors
    ///
    /// The file can't be read, isn't a video the engine knows, or isn't
    /// AV1 (see [`VideoError`]).
    pub fn open(path: &std::path::Path) -> Result<Self, VideoError> {
        let bytes =
            std::fs::read(path).map_err(|e| VideoError::Io(format!("{}: {e}", path.display())))?;
        Self::from_bytes(bytes.into(), threads_available())
    }

    /// Plays a video from its bytes; `threaded` picks the worker thread
    /// over decoding during [`Self::frame_at`].
    ///
    /// # Errors
    ///
    /// As [`Self::open`].
    pub fn from_bytes(bytes: Arc<[u8]>, threaded: bool) -> Result<Self, VideoError> {
        let container = Arc::new(Container::parse(bytes)?);
        let info = VideoInfo::of(&container);
        info.playable()?;
        let engine = if threaded {
            let (commands, command_rx) = mpsc::channel();
            let (message_tx, messages) = mpsc::sync_channel(AHEAD);
            let (sound_tx, sound) = mpsc::channel();
            let worker = container.clone();
            let spawn_error =
                |e: std::io::Error| VideoError::Decode(format!("couldn't start decoding: {e}"));
            std::thread::Builder::new()
                .name("automata-video".into())
                .spawn(move || work(&worker, &command_rx, &message_tx))
                .map_err(spawn_error)?;
            let track = container.clone();
            std::thread::Builder::new()
                .name("automata-video-sound".into())
                .spawn(move || {
                    let _ = sound_tx.send(sound::decode(&track));
                })
                .map_err(spawn_error)?;
            Engine::Thread {
                commands,
                messages,
                sound,
            }
        } else {
            Engine::Inline(Box::new(Decoding::new(container, 1)?))
        };
        let mut stream = Self {
            info,
            engine,
            generation: 0,
            upcoming: None,
            sound: None,
            sound_taken: false,
            ended: false,
            error: None,
            last_time: f64::NEG_INFINITY,
        };
        if let Engine::Inline(d) = &stream.engine {
            stream.sound = Some(sound::decode(&d.container));
        }
        Ok(stream)
    }

    /// What the file is.
    #[must_use]
    pub fn info(&self) -> &VideoInfo {
        &self.info
    }

    /// The sound track, once decoded: `Some(Ok(None))` for a silent
    /// video, `None` while still decoding. Taken once.
    pub fn take_sound(&mut self) -> Option<Result<Option<Sound>, VideoError>> {
        if self.sound_taken {
            return None;
        }
        self.pump();
        let sound = self.sound.take();
        self.sound_taken = sound.is_some();
        sound
    }

    /// A decoding error, if one stopped the video.
    #[must_use]
    pub fn error(&self) -> Option<&VideoError> {
        self.error.as_ref()
    }

    /// The newest frame due at `time` (seconds) that hasn't been handed
    /// out yet: `None` when the one shown last is still current.
    pub fn frame_at(&mut self, time: f64) -> Option<Frame> {
        let mut shown = None;
        loop {
            if self.upcoming.is_none() {
                self.upcoming = self.fetch(time);
            }
            match &self.upcoming {
                Some(f) if f.time <= time + 1e-6 => {
                    self.last_time = f.time;
                    shown = self.upcoming.take();
                }
                _ => break,
            }
        }
        shown
    }

    /// Jumps to `time`: the next [`Self::frame_at`] shows the frame there.
    pub fn seek(&mut self, time: f64) {
        self.generation += 1;
        self.upcoming = None;
        self.ended = false;
        self.last_time = f64::NEG_INFINITY;
        let time = time.clamp(0.0, self.info.duration.max(0.0));
        match &mut self.engine {
            Engine::Thread { commands, .. } => {
                let _ = commands.send(Command::Seek(self.generation, time));
            }
            Engine::Inline(d) => {
                if let Err(e) = d.seek(time) {
                    self.error = Some(e);
                }
            }
        }
    }

    /// Whether `time` is past the last frame.
    #[must_use]
    pub fn finished(&self, time: f64) -> bool {
        let tail = self.info.frame_time();
        time >= self.info.duration
            || self.error.is_some()
            || (self.ended && self.upcoming.is_none() && time >= self.last_time + tail)
    }

    /// Reads what the worker sent, keeping at most one frame.
    fn pump(&mut self) {
        let Engine::Thread { sound, .. } = &self.engine else {
            return;
        };
        if self.sound.is_none() && !self.sound_taken {
            match sound.try_recv() {
                Ok(s) => self.sound = Some(s),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.sound = Some(Err(VideoError::Decode("the sound didn't decode".into())));
                }
            }
        }
        while self.upcoming.is_none() {
            let Engine::Thread { messages, .. } = &self.engine else {
                return;
            };
            match messages.try_recv() {
                Ok(m) => self.receive(m),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    break;
                }
            }
        }
    }

    fn receive(&mut self, message: Message) {
        match message {
            Message::Frame(generation, frame) if generation == self.generation => {
                self.upcoming = Some(frame);
            }
            Message::End(generation) if generation == self.generation => self.ended = true,
            Message::Failed(e) => {
                self.error = Some(e);
                self.ended = true;
            }
            Message::Frame(..) | Message::End(_) => {}
        }
    }

    /// The next frame (not before `time`'s need: inline decoding stops at
    /// the first frame after it).
    fn fetch(&mut self, _time: f64) -> Option<Frame> {
        match &mut self.engine {
            Engine::Thread { .. } => {
                self.pump();
                self.upcoming.take()
            }
            Engine::Inline(d) => {
                if self.ended || self.error.is_some() {
                    return None;
                }
                match d.next_frame() {
                    Ok(Some(f)) => Some(f),
                    Ok(None) => {
                        self.ended = true;
                        None
                    }
                    Err(e) => {
                        self.error = Some(e);
                        None
                    }
                }
            }
        }
    }
}

/// The worker: frames as fast as they're taken.
fn work(container: &Arc<Container>, commands: &Receiver<Command>, out: &SyncSender<Message>) {
    let mut decoding = match Decoding::new(container.clone(), 0) {
        Ok(d) => d,
        Err(e) => {
            let _ = out.send(Message::Failed(e));
            return;
        }
    };
    let mut generation = 0;
    'decode: loop {
        // Seeks that came in.
        loop {
            match commands.try_recv() {
                Ok(Command::Seek(g, time)) => {
                    generation = g;
                    if let Err(e) = decoding.seek(time) {
                        let _ = out.send(Message::Failed(e));
                        return;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        let mut message = match decoding.next_frame() {
            Ok(Some(frame)) => Message::Frame(generation, frame),
            Ok(None) => Message::End(generation),
            Err(e) => {
                let _ = out.send(Message::Failed(e));
                return;
            }
        };
        let at_end = matches!(message, Message::End(_));
        // Hand it over, waiting while the player is full but listening for
        // seeks (which make this frame stale).
        loop {
            match out.try_send(message) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(m)) => {
                    message = m;
                    match commands.recv_timeout(Duration::from_millis(4)) {
                        Ok(Command::Seek(g, time)) => {
                            generation = g;
                            if let Err(e) = decoding.seek(time) {
                                let _ = out.send(Message::Failed(e));
                                return;
                            }
                            continue 'decode;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        }
        if at_end {
            // Nothing more until a seek (looping) or the player goes.
            match commands.recv() {
                Ok(Command::Seek(g, time)) => {
                    generation = g;
                    if let Err(e) = decoding.seek(time) {
                        let _ = out.send(Message::Failed(e));
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }
}
