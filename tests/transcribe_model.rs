//! Real-model checks. These are ignored by default because they load the ~103 MB model.
//! Run with: cargo test --release --test transcribe_model -- --ignored --nocapture

use std::path::PathBuf;
use talk_to_text::audio::{CapturedAudio, TARGET_RATE, has_speech, prepare_audio};
use talk_to_text::transcribe::{Transcriber, find_model};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn read_wav(path: &PathBuf) -> (Vec<f32>, u32, u16) {
    let mut reader = hound::WavReader::open(path).expect("open fixture wav");
    let spec = reader.spec();
    assert_eq!(spec.sample_format, hound::SampleFormat::Int);
    let samples: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| s.expect("valid sample") as f32 / 32768.0)
        .collect();
    (samples, spec.sample_rate, spec.channels)
}

#[test]
#[ignore = "loads the Lomasub-open model and runs real inference"]
fn transcribes_thai_tts_fixtures() {
    let model = find_model().expect("model missing: run ./scripts/setup.sh first");
    let engine = Transcriber::load(&model).expect("load Lomasub-open");

    for (name, expected_phrases) in [
        ("thai-greeting.wav", &["สวัสดี", "ภาษาไทย"][..]),
        ("thai-meeting.wav", &["ประชุม", "เที่ยง"][..]),
    ] {
        let (samples, rate, channels) = read_wav(&fixture(name));
        let captured = CapturedAudio {
            samples,
            channels,
            sample_rate: rate,
        };
        let pcm = prepare_audio(&captured).expect("prepare audio");
        assert_eq!(rate, TARGET_RATE);
        assert!(has_speech(&pcm));

        let started = std::time::Instant::now();
        let text = engine.transcribe(&pcm).expect("transcribe");
        let elapsed = started.elapsed();
        println!(
            "{name}: {text}  ({elapsed:.2?} for {:.2}s audio)",
            captured.duration_secs()
        );

        assert!(!text.is_empty(), "empty transcript for {name}");
        for phrase in expected_phrases {
            assert!(
                text.contains(phrase),
                "expected {phrase:?} in {name} transcript: {text:?}"
            );
        }
    }
}

#[test]
#[ignore = "runs real inference on a resampled 48 kHz recording"]
fn transcribes_resampled_48k_capture() {
    let model = find_model().expect("model missing: run ./scripts/setup.sh first");
    let engine = Transcriber::load(&model).expect("load Lomasub-open");
    let (samples, _, _) = read_wav(&fixture("thai-greeting-48k.wav"));
    let captured = CapturedAudio {
        samples,
        channels: 1,
        sample_rate: 48_000,
    };
    let pcm = prepare_audio(&captured).expect("resample 48 kHz to 16 kHz");
    assert!((pcm.len() as i32 - 90_000).abs() < 300, "len={}", pcm.len());
    let started = std::time::Instant::now();
    let text = engine.transcribe(&pcm).expect("transcribe");
    let elapsed = started.elapsed();
    println!(
        "thai-greeting-48k.wav: {text}  ({elapsed:.2?} for {:.2}s audio)",
        captured.duration_secs()
    );
    assert!(text.contains("สวัสดี"), "transcript: {text:?}");
}
