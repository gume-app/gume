//! Decodes `fixtures/rgb-3s.mp4`: 160x90 at 30 fps, one second each of red,
//! green and blue, with a 440 Hz tone, in H.264 + AAC.

use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rgb-3s.mp4")
}

/// The dominant channel of a BGRA frame's center pixel: 'r', 'g' or 'b'.
fn color(frame: &media::VideoFrame) -> char {
    let center = ((frame.height / 2 * frame.width + frame.width / 2) * 4) as usize;
    let [b, g, r] = [frame.bgra[center], frame.bgra[center + 1], frame.bgra[center + 2]];
    if r > g && r > b {
        'r'
    } else if g > b {
        'g'
    } else {
        'b'
    }
}

#[test]
fn probes_streams_and_duration() {
    let info = media::probe(&fixture()).unwrap();
    assert!((info.duration - 3.0).abs() < 0.1, "{}", info.duration);
    let video = info.video.unwrap();
    assert_eq!((video.width, video.height), (160, 90));
    assert!((video.frame_rate - 30.0).abs() < 0.01);
    assert!(info.has_audio);
}

#[test]
fn frames_follow_time_forward_and_backward() {
    let mut decoder = media::VideoDecoder::open(&fixture(), 80, 80).unwrap();
    let mut at = |time: f64| decoder.frame_at(time).unwrap().unwrap();

    let first = at(0.5);
    assert_eq!((first.width, first.height), (80, 46));
    assert_eq!(first.bgra.len(), 80 * 46 * 4);
    assert_eq!(color(&first), 'r');
    // Playing forward, frame by frame.
    for step in 0..60 {
        let time = 0.6 + step as f64 / 30.0;
        let frame = at(time);
        assert!(frame.time <= time + 1e-3 && frame.time > time - 0.05, "{time} {}", frame.time);
    }
    assert_eq!(color(&at(1.5)), 'g');
    assert_eq!(color(&at(2.5)), 'b');
    // Back to the start, and a jump far ahead: both seek.
    assert_eq!(color(&at(0.1)), 'r');
    assert_eq!(color(&at(2.9)), 'b');
    assert_eq!(color(&at(1.2)), 'g');
}

#[test]
fn playing_backward_shows_the_same_frames() {
    let mut forward = media::VideoDecoder::open(&fixture(), 80, 80).unwrap();
    let mut backward = media::VideoDecoder::open(&fixture(), 80, 80).unwrap().with_backward();
    let steps = (0..90).rev().chain([20, 40, 41, 89, 3, 0]);
    for time in steps.map(|step| step as f64 / 30.0) {
        let (a, b) = (forward.frame_at(time).unwrap().unwrap(), backward.frame_at(time).unwrap().unwrap());
        assert_eq!(a.time, b.time, "at {time}");
        // Scaled down before its colors are converted, not after.
        let off = a.bgra.iter().zip(&b.bgra).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(a.bgra.len() == b.bgra.len() && off <= 4, "at {time}: {off}");
    }
    // Past the end, the last frame stays.
    assert_eq!(color(&backward.frame_at(9.0).unwrap().unwrap()), 'b');
}

/// Moved through by hand, on and back, with more or less time in between to
/// get ready: every frame is the one decoding from the start gives.
#[test]
fn turning_back_shows_the_same_frames() {
    let mut plain = media::VideoDecoder::open(&fixture(), 80, 80).unwrap();
    let frames: Vec<_> = (0..90).map(|n| plain.frame_at(n as f64 / 30.0).unwrap().unwrap()).collect();
    // A little memory, to run out of it, and as much as there is.
    for share in [0.001, 1.0] {
        let mut moved = media::VideoDecoder::open(&fixture(), 80, 80).unwrap().with_turning_back();
        let (mut chance, mut at, mut went_back) = (7u32, 60i32, 0);
        let mut roll = |sides: u32| {
            chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (chance >> 16) % sides
        };
        for step in 0..1500 {
            // Mostly on in one direction for a while, now and then a jump.
            let way = if step / 25 % 3 == 2 { 1 } else { -1 };
            at = if roll(40) == 0 { roll(90) as i32 } else { at + way * roll(4) as i32 };
            if !(0..95).contains(&at) {
                at = roll(90) as i32;
            }
            let expected = &frames[at.min(89) as usize];
            let time = at as f64 / 30.0;
            // In a hurry it may be another at first, but is there soon.
            if roll(2) == 0 {
                let (near, exact) = moved.frame_near(time, std::time::Duration::ZERO).unwrap();
                assert!(near.is_some() && (!exact || near.unwrap().time == expected.time), "step {step}, frame {at}");
                while !moved.is_ready() {
                    assert!(moved.prepare(share), "step {step}, frame {at}: gave up");
                }
                assert!(moved.frame_near(time, std::time::Duration::ZERO).unwrap().1);
            }
            let frame = moved.frame_at(time).unwrap().unwrap();
            assert_eq!(frame.time, expected.time, "step {step}, frame {at}");
            let off = frame.bgra.iter().zip(&expected.bgra).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(off <= 4, "step {step}, frame {at}: {off}");
            went_back += i32::from(moved.goes_back());
            for _ in 0..roll(30) {
                moved.prepare(share);
            }
        }
        assert!(went_back > 500, "{went_back}");
        // It comes to an end.
        assert!((0..400).any(|_| !moved.prepare(share)));
        moved.stop_going_back();
        // Far from there it is as any other.
        for n in [89, 30] {
            assert!(moved.frame_at(n as f64 / 30.0).unwrap().unwrap().bgra == frames[n].bgra);
        }
    }
}

#[test]
fn keyframes_come_by_themselves() {
    let mut decoder = media::VideoDecoder::open(&fixture(), 80, 80).unwrap();
    for time in [2.9, 0.0, 1.5] {
        let key = decoder.keyframe_at(time).unwrap().unwrap();
        assert!(key.time <= time + 1e-3, "{} at {time}", key.time);
        // It is the very picture decoding everything gives there, and
        // decoding on afterwards works.
        let full = decoder.frame_at(key.time).unwrap().unwrap();
        assert!(full.time == key.time && full.bgra == key.bgra);
        assert!((decoder.frame_at(time).unwrap().unwrap().time - time).abs() < 0.05);
    }
}

/// Reading on from any moment gives the samples that are there when the
/// file is read from its start, also when the rate has to change.
#[test]
fn sought_audio_is_in_step_from_its_first_sample() {
    for rate in [48_000, 44_100, 16_000] {
        let read = |time: f64| {
            let mut decoder = media::AudioDecoder::open(&fixture(), rate).unwrap();
            decoder.seek(time).unwrap();
            let mut samples = Vec::new();
            while let Some(more) = decoder.next_samples().unwrap() {
                samples.extend(more);
            }
            samples
        };
        let whole = read(0.0);
        for time in [0.5, 1.2345, 2.0] {
            let from = (time * rate as f64).round() as usize * 2;
            let part = read(time);
            let off = |shift: usize| {
                whole[from + shift..].iter().zip(&part).take(2000).fold(0f32, |most, (a, b)| most.max((a - b).abs()))
            };
            assert!(off(0) < 0.012, "{rate} Hz at {time}: {}", off(0));
        }
    }
}

#[test]
fn audio_decodes_from_any_time() {
    let rate = 48_000;
    let mut decoder = media::AudioDecoder::open(&fixture(), rate).unwrap();
    let mut total = 0;
    while let Some(samples) = decoder.next_samples().unwrap() {
        total += samples.len();
    }
    let seconds = total as f64 / 2.0 / rate as f64;
    assert!((seconds - 3.0).abs() < 0.1, "{seconds}");

    decoder.seek(2.0).unwrap();
    let mut rest = 0;
    let mut peak = 0.0f32;
    while let Some(samples) = decoder.next_samples().unwrap() {
        rest += samples.len();
        peak = samples.iter().fold(peak, |peak, s| peak.max(s.abs()));
    }
    let seconds = rest as f64 / 2.0 / rate as f64;
    assert!((seconds - 1.0).abs() < 0.1, "{seconds}");
    // FFmpeg's sine source plays at 1/8 of full scale.
    assert!(peak > 0.05, "the tone should be audible: {peak}");
}


#[test]
fn peaks_outline_the_sound() {
    let peaks = media::peaks(&fixture(), 50).unwrap();
    assert!((peaks.len() as f64 / 50.0 - 3.0).abs() < 0.1, "{}", peaks.len());
    let loud = peaks.iter().filter(|p| **p > 0.05).count();
    assert!(loud > peaks.len() * 9 / 10, "the tone plays throughout");
}

/// Recorded sideways (128x96, red left, blue right) with a note to show it
/// turned a quarter counterclockwise, as phones do.
#[test]
fn portrait_recordings_stand_upright() {
    let path = fixture().with_file_name("portrait.mp4");
    let video = media::probe(&path).unwrap().video.unwrap();
    assert_eq!((video.width, video.height), (96, 128));
    let mut decoder = media::VideoDecoder::open(&path, 48, 64).unwrap();
    let frame = decoder.frame_at(0.5).unwrap().unwrap();
    assert_eq!((frame.width, frame.height), (48, 64));
    let pixel = |x: usize, y: usize| &frame.bgra[(y * 48 + x) * 4..][..3];
    assert!(pixel(24, 8)[0] > 200, "blue on top");
    assert!(pixel(24, 56)[2] > 200, "red below");
}

/// 128x96, red left and blue right, with a note to show it mirrored.
#[test]
fn mirrored_recordings_are_not_upside_down() {
    let path = fixture().with_file_name("mirrored.mp4");
    let video = media::probe(&path).unwrap().video.unwrap();
    assert_eq!((video.width, video.height), (128, 96));
    let mut decoder = media::VideoDecoder::open(&path, 64, 48).unwrap();
    let frame = decoder.frame_at(0.5).unwrap().unwrap();
    let pixel = |x: usize, y: usize| &frame.bgra[(y * 64 + x) * 4..][..3];
    assert!(pixel(8, 24)[0] > 200, "blue on the left");
    assert!(pixel(56, 24)[2] > 200, "red on the right");
}

/// White at half opacity (QuickTime Animation, 16x16).
#[test]
fn see_through_video_is_premultiplied() {
    let path = fixture().with_file_name("see-through.mov");
    let mut decoder = media::VideoDecoder::open(&path, 16, 16).unwrap();
    let frame = decoder.frame_at(0.0).unwrap().unwrap();
    assert_eq!(frame.bgra[..4], [127, 127, 127, 127]);
}
