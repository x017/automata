//! Decoding the real test clips: 64×64 AV1 at 10 fps, red for 0.5 s then
//! blue for 0.5 s; the `WebM` also has a 440 Hz mono Vorbis tone.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use automata_video::{probe, AudioCodec, Frame, VideoCodec, VideoError, VideoStream};

fn clip(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn bytes(name: &str) -> Arc<[u8]> {
    std::fs::read(clip(name)).unwrap().into()
}

/// The average colour of a frame.
fn average(f: &Frame) -> [u32; 3] {
    let n = (f.width * f.height) as usize;
    let mut sum = [0u64; 3];
    for px in f.rgba.chunks_exact(4) {
        for c in 0..3 {
            sum[c] += u64::from(px[c]);
        }
    }
    sum.map(|s| u32::try_from(s / n as u64).unwrap())
}

fn is_red(f: &Frame) -> bool {
    let [r, g, b] = average(f);
    r > 200 && g < 60 && b < 60
}

fn is_blue(f: &Frame) -> bool {
    let [r, g, b] = average(f);
    b > 200 && r < 60 && g < 60
}

/// Waits (for the worker) until a frame for `time` comes.
fn frame_at(stream: &mut VideoStream, time: f64) -> Frame {
    let start = Instant::now();
    loop {
        if let Some(f) = stream.frame_at(time) {
            return f;
        }
        assert!(stream.error().is_none(), "{:?}", stream.error());
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "no frame for {time}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits until asking for `time` shows the frame stamped `want`. Frames
/// that aren't decoded yet don't hold the caller up, so a worker that's
/// behind hands out an earlier one first.
fn frame_stamped(stream: &mut VideoStream, time: f64, want: f64) -> Frame {
    let start = Instant::now();
    loop {
        let f = frame_at(stream, time);
        if (f.time - want).abs() < 1e-3 {
            return f;
        }
        assert!(
            f.time < want && start.elapsed() < Duration::from_secs(20),
            "got the frame at {} waiting for {want}",
            f.time
        );
    }
}

#[test]
fn probe_reads_webm_and_ivf() {
    let webm = probe(&clip("tiny.webm")).unwrap();
    assert_eq!((webm.width, webm.height), (64, 64));
    assert_eq!(webm.codec, VideoCodec::Av1);
    assert_eq!(webm.sound, Some(AudioCodec::Vorbis));
    assert_eq!(webm.sound_channels, 1);
    assert_eq!(webm.frames, 10);
    assert!((webm.frame_rate - 10.0).abs() < 0.01, "{}", webm.frame_rate);
    assert!((0.95..1.1).contains(&webm.duration), "{}", webm.duration);
    assert!(webm.playable().is_ok());
    assert!(webm.sound_problem().is_none());

    let ivf = probe(&clip("tiny.ivf")).unwrap();
    assert_eq!((ivf.width, ivf.height, ivf.frames), (64, 64, 10));
    assert_eq!(ivf.sound, None);
    assert!((0.95..1.1).contains(&ivf.duration), "{}", ivf.duration);
}

#[test]
fn first_frame_is_red() {
    let f = automata_video::first_frame(&clip("tiny.webm")).unwrap();
    assert_eq!((f.width, f.height, f.rgba.len()), (64, 64, 64 * 64 * 4));
    assert!(f.time.abs() < 1e-6);
    assert!(is_red(&f), "{:?}", average(&f));
}

fn plays_red_then_blue(threaded: bool, name: &str) {
    let mut s = VideoStream::from_bytes(bytes(name), threaded).unwrap();
    let mut times = Vec::new();
    for i in 0..10 {
        let t = f64::from(i) * 0.1;
        let f = frame_at(&mut s, t);
        assert!((f.time - t).abs() < 1e-3, "frame {i} at {}", f.time);
        if i < 5 {
            assert!(is_red(&f), "frame {i}: {:?}", average(&f));
        } else {
            assert!(is_blue(&f), "frame {i}: {:?}", average(&f));
        }
        times.push(f.time);
        // Between frames, nothing new.
        assert!(s.frame_at(t + 0.05).is_none());
    }
    assert!(!s.finished(0.95));
    assert!(s.finished(1.1));
}

#[test]
fn plays_frames_at_their_time_on_a_worker() {
    plays_red_then_blue(true, "tiny.webm");
    plays_red_then_blue(true, "tiny.ivf");
}

#[test]
fn plays_frames_at_their_time_inline() {
    plays_red_then_blue(false, "tiny.webm");
    plays_red_then_blue(false, "tiny.ivf");
}

#[test]
fn late_callers_skip_to_the_newest_frame() {
    for threaded in [false, true] {
        let mut s = VideoStream::from_bytes(bytes("tiny.webm"), threaded).unwrap();
        // Ask for 0.75 s first: frame 7 (blue) comes out, not frame 0.
        let start = Instant::now();
        let mut last = None;
        while start.elapsed() < Duration::from_secs(20) {
            if let Some(f) = s.frame_at(0.75) {
                last = Some(f);
            }
            if last.as_ref().is_some_and(|f| (f.time - 0.7).abs() < 1e-3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let f = last.expect("a frame");
        assert!((f.time - 0.7).abs() < 1e-3, "{}", f.time);
        assert!(is_blue(&f));
    }
}

#[test]
fn seeking_and_looping() {
    for threaded in [false, true] {
        let mut s = VideoStream::from_bytes(bytes("tiny.webm"), threaded).unwrap();
        assert!(is_red(&frame_at(&mut s, 0.0)));
        // Into the blue half, between keyframes (frame 7, keyframe 5).
        s.seek(0.7);
        let f = frame_at(&mut s, 0.7);
        assert!((f.time - 0.7).abs() < 1e-3, "{}", f.time);
        assert!(is_blue(&f));
        // Play to the end, then loop back to the start.
        let f = frame_stamped(&mut s, 0.9, 0.9);
        assert!(is_blue(&f));
        s.seek(0.0);
        let f = frame_at(&mut s, 0.0);
        assert!(f.time.abs() < 1e-3, "{}", f.time);
        assert!(is_red(&f));
        // Back into the red half from the start (frame 3).
        s.seek(0.3);
        let f = frame_at(&mut s, 0.3);
        assert!((f.time - 0.3).abs() < 1e-3 && is_red(&f));
    }
}

#[test]
fn sound_track_is_a_440_hz_tone() {
    for threaded in [false, true] {
        let mut s = VideoStream::from_bytes(bytes("tiny.webm"), threaded).unwrap();
        let start = Instant::now();
        let sound = loop {
            if let Some(sound) = s.take_sound() {
                break sound.unwrap().expect("a sound track");
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(sound.sample_rate, 22050);
        assert!(
            (0.9..1.1).contains(&sound.duration()),
            "{}",
            sound.duration()
        );
        // Mono comes out on both sides.
        assert!(sound.frames.iter().all(|[l, r]| (l - r).abs() < 1e-6));
        // Count rising zero crossings in the middle half second.
        let mid = &sound.frames[5000..16025];
        let crossings = mid
            .windows(2)
            .filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0)
            .count();
        let hz = crossings as f64 / (mid.len() as f64 / 22050.0);
        assert!((430.0..450.0).contains(&hz), "{hz} Hz");
        let peak = mid.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!(peak > 0.1, "{peak}");
        // Taken once.
        assert!(s.take_sound().is_none());
    }
}

#[test]
fn silent_videos_say_so() {
    let mut s = VideoStream::from_bytes(bytes("tiny.ivf"), false).unwrap();
    assert_eq!(s.take_sound(), Some(Ok(None)));
}

#[test]
fn bad_files_give_clear_errors() {
    let e = VideoStream::from_bytes(Arc::from(&b"not a video at all"[..]), false).unwrap_err();
    assert!(matches!(e, VideoError::Format(_)), "{e:?}");
    // A truncated WebM still fails cleanly (or plays what's there).
    let data = bytes("tiny.webm");
    for cut in [10, 40, 200, data.len() / 2] {
        let _ = VideoStream::from_bytes(Arc::from(&data[..cut]), false).map(|mut s| {
            for i in 0..12 {
                let _ = s.frame_at(f64::from(i) * 0.1);
            }
        });
    }
    let e = probe(&clip("missing.webm")).unwrap_err();
    assert!(matches!(e, VideoError::Io(_)), "{e:?}");
}

#[test]
fn dropping_a_playing_stream_stops_its_worker() {
    for _ in 0..20 {
        let mut s = VideoStream::from_bytes(bytes("tiny.webm"), true).unwrap();
        let _ = s.frame_at(0.0);
        drop(s);
    }
}
