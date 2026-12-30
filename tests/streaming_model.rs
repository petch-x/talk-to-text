//! Real-model simulation of the live-typing pipeline. Ignored by default because it loads the model.
//! Run with: cargo test --release --test streaming_model -- --ignored --nocapture --test-threads=1

use std::path::PathBuf;
use std::time::Instant;

use talk_to_text::streaming::{FinalizeOutcome, LocalAgreement};
use talk_to_text::transcribe::{Transcriber, find_model};

const PARTIAL_START_SECONDS: f32 = 0.55;
const MIN_NEW_AUDIO_SECONDS: f32 = 0.20;

#[test]
#[ignore = "loads the Lomasub-open model and simulates a real-time decoding schedule"]
fn live_typing_commits_only_a_prefix_of_the_final_transcript() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let engine = Transcriber::load(&find_model().expect("model missing: run ./scripts/setup.sh"))
        .expect("load Lomasub-open");

    for name in ["thai-greeting.wav", "thai-meeting.wav"] {
        let mut reader = hound::WavReader::open(root.join("tests/fixtures").join(name)).unwrap();
        let pcm: Vec<f32> = reader
            .samples::<i16>()
            .map(|sample| sample.unwrap() as f32 / 32768.0)
            .collect();
        let duration = pcm.len() as f32 / 16_000.0;

        // Wall-clock simulation: each partial decode occupies the model for ~0.6 s while the
        // user keeps speaking. Only hypotheses that finish before the key is released can be
        // committed; a partial still running at release is ignored and the final take is decoded.
        let mut clock = PARTIAL_START_SECONDS;
        let mut agreement = LocalAgreement::new();
        let mut typed = String::new();
        let mut first_typed_at: Option<f32> = None;
        let mut partial_decodes = 0usize;

        while clock < duration {
            let end = ((clock.min(duration) * 16_000.0) as usize).min(pcm.len());
            let started = Instant::now();
            let hypothesis = engine.transcribe(&pcm[..end]).expect("partial decode");
            clock += started.elapsed().as_secs_f32();
            partial_decodes += 1;

            if clock <= duration {
                let new_text = agreement.observe(&hypothesis);
                if !new_text.is_empty() && first_typed_at.is_none() {
                    first_typed_at = Some(clock);
                }
                typed.push_str(&new_text);
            }

            let spoken_at_request = end as f32 / 16_000.0;
            let next_possible = spoken_at_request + MIN_NEW_AUDIO_SECONDS;
            clock = clock.max(next_possible);
            if next_possible >= duration {
                break;
            }
        }

        let started = Instant::now();
        let final_text = engine.transcribe(&pcm).expect("final decode");
        let final_decode = started.elapsed();
        let outcome = agreement.finalize(&final_text);
        match outcome {
            FinalizeOutcome::Append { tail } => typed.push_str(&tail),
            FinalizeOutcome::Diverged => panic!(
                "real-time commits diverged from the final transcript for {name}: committed={:?}, final={final_text:?}",
                agreement.committed()
            ),
        }
        println!(
            "{name}: {partial_decodes} partial decodes, first text at {:?}s during {duration:.2}s speech, final decode {final_decode:.2?}",
            first_typed_at.map(|t| (t * 100.0).round() / 100.0)
        );
        println!("  typed: {typed}");
        assert_eq!(
            typed, final_text,
            "incremental text must match final text for {name}"
        );
        assert!(
            first_typed_at.is_some(),
            "expected some text to be typed while speaking for {name}"
        );
        assert!(
            first_typed_at.unwrap() < duration,
            "first live text arrived only after release for {name}"
        );
    }
}
