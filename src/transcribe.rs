//! Local Thai transcription through whisper.cpp and the Lomasub-open 4-bit model.

use std::fmt;
use std::path::{Path, PathBuf};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub const MODEL_FILE: &str = "ggml-lomasub-open-q4_0.bin";
pub const MODEL_REVISION: &str = "a72b343410d960b3cc9698b517345ccd0eefc13c";
pub const MODEL_SHA256: &str = "1f49ca324ccb0cd37fbcee1d3a14f84e77c66bcea3199165d8bf8d8e8a95a4dc";
pub const MODEL_URL: &str = "https://huggingface.co/lomasub/lomasub-open/resolve/a72b343410d960b3cc9698b517345ccd0eefc13c/ggml-lomasub-open-q4_0.bin";

#[derive(Debug)]
pub enum TranscribeError {
    ModelNotFound { searched: Vec<PathBuf> },
    Load(String),
    EmptyAudio,
    Inference(String),
}

impl fmt::Display for TranscribeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModelNotFound { .. } => write!(
                f,
                "ไม่พบไฟล์โมเดล {MODEL_FILE} กรุณารัน ./scripts/setup.sh ก่อนเปิดแอป"
            ),
            Self::Load(reason) => write!(f, "โหลดโมเดลไม่สำเร็จ: {reason}"),
            Self::EmptyAudio => write!(f, "เสียงสั้นเกินไป กรุณากดปุ่มแล้วพูดอีกครั้ง"),
            Self::Inference(reason) => write!(f, "ถอดเสียงไม่สำเร็จ: {reason}"),
        }
    }
}

impl std::error::Error for TranscribeError {}

/// All places the app looks for the bundled/downloaded GGML model, in priority order.
pub fn model_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("LOMASUB_MODEL_PATH") {
        candidates.push(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok();
    let cwd = std::env::current_dir().ok();
    candidates.extend(model_candidates_for(exe.as_deref(), cwd.as_deref()));
    candidates.dedup();
    candidates
}

fn model_candidates_for(exe: Option<&Path>, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = exe.and_then(Path::parent) {
        // Inside a .app: Contents/MacOS/talk-to-text -> Contents/Resources/models/.
        if let Some(contents) = dir.parent() {
            candidates.push(contents.join("Resources/models").join(MODEL_FILE));
        }
        // Development: target/{debug,release}/talk-to-text -> <workspace>/models/.
        let mut ancestor = Some(dir);
        for _ in 0..6 {
            let Some(current) = ancestor else { break };
            candidates.push(current.join("models").join(MODEL_FILE));
            ancestor = current.parent();
        }
    }
    if let Some(cwd) = cwd {
        candidates.push(cwd.join("models").join(MODEL_FILE));
    }
    candidates
}

pub fn find_model() -> Option<PathBuf> {
    model_candidates().into_iter().find(|path| path.is_file())
}

/// A loaded Lomasub-open model. Kept on the UI thread's worker, never shared concurrently.
pub struct Transcriber {
    context: WhisperContext,
    threads: i32,
}

impl Transcriber {
    pub fn load(model_path: &Path) -> Result<Self, TranscribeError> {
        let context =
            WhisperContext::new_with_params(model_path, WhisperContextParameters::default())
                .map_err(|err| TranscribeError::Load(err.to_string()))?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 4) as i32;
        Ok(Self { context, threads })
    }

    /// Transcribes 16 kHz mono f32 speech. The parameters mirror Lomasub's recommended
    /// whisper.cpp command: Thai, no timestamps and no text carried between windows.
    pub fn transcribe(&self, pcm_16k: &[f32]) -> Result<String, TranscribeError> {
        if pcm_16k.len() < 800 {
            return Err(TranscribeError::EmptyAudio);
        }
        let mut state = self
            .context
            .create_state()
            .map_err(|err| TranscribeError::Inference(err.to_string()))?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 5 });
        params.set_n_threads(self.threads);
        params.set_language(Some("th"));
        params.set_translate(false);
        params.set_no_timestamps(true);
        params.set_no_context(true);
        params.set_n_max_text_ctx(0);
        params.set_token_timestamps(false);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        state
            .full(params, pcm_16k)
            .map_err(|err| TranscribeError::Inference(err.to_string()))?;

        let mut text = String::new();
        for segment in state.as_iter() {
            let piece = segment
                .to_str_lossy()
                .map_err(|err| TranscribeError::Inference(err.to_string()))?;
            text.push_str(&piece);
        }
        // whisper.cpp separates chunks with newlines/spaces; keep words apart while removing
        // stray leading and trailing whitespace.
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_candidates_are_unique_and_named_correctly() {
        let candidates = model_candidates();
        assert!(!candidates.is_empty());
        let mut unique = candidates.clone();
        unique.dedup();
        assert_eq!(candidates, unique);
        for path in &candidates {
            if std::env::var_os("LOMASUB_MODEL_PATH").is_none() {
                assert_eq!(path.file_name().unwrap(), MODEL_FILE);
            }
        }
    }

    #[test]
    fn app_bundle_finds_model_in_contents_resources_not_beside_the_binary() {
        let exe = Path::new("/Applications/TalkToText.app/Contents/MacOS/talk-to-text");
        let candidates = model_candidates_for(Some(exe), Some(Path::new("/")));
        assert_eq!(
            candidates.first().unwrap(),
            &PathBuf::from("/Applications/TalkToText.app/Contents/Resources/models")
                .join(MODEL_FILE)
        );
        assert_eq!(
            candidates.last().unwrap(),
            &PathBuf::from("/models").join(MODEL_FILE)
        );
    }
}
