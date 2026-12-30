//! Background worker that loads Lomasub-open once and serves transcription requests in order.

use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use talk_to_text::transcribe::{self, TranscribeError, Transcriber};

// ── Engine worker ──────────────────────────────────────────────────────────────
pub(super) enum EngineRequest {
    Transcribe(Vec<f32>),
    TranscribePartial { generation: u64, pcm: Vec<f32> },
}

#[derive(Debug)]
pub(super) enum EngineEvent {
    Ready,
    LoadFailed(String),
    Transcript(String),
    Partial { generation: u64, text: String },
    PartialFailed { generation: u64 },
    Failed(String),
}

pub(super) fn spawn_engine(ctx: &egui::Context) -> (Sender<EngineRequest>, Receiver<EngineEvent>) {
    let (request_tx, request_rx) = mpsc::channel::<EngineRequest>();
    let (event_tx, event_rx) = mpsc::channel::<EngineEvent>();
    let repaint = ctx.clone();
    let worker_tx = event_tx.clone();
    let spawned = std::thread::Builder::new()
        .name("lomasub-engine".to_owned())
        .spawn(move || {
            let Some(model_path) = transcribe::find_model() else {
                let error = TranscribeError::ModelNotFound {
                    searched: transcribe::model_candidates(),
                };
                let _ = worker_tx.send(EngineEvent::LoadFailed(error.to_string()));
                repaint.request_repaint();
                return;
            };
            let engine = match Transcriber::load(&model_path) {
                Ok(engine) => engine,
                Err(error) => {
                    let _ = worker_tx.send(EngineEvent::LoadFailed(error.to_string()));
                    repaint.request_repaint();
                    return;
                }
            };
            if worker_tx.send(EngineEvent::Ready).is_err() {
                return;
            }
            repaint.request_repaint();
            while let Ok(request) = request_rx.recv() {
                let event = match request {
                    EngineRequest::Transcribe(pcm) => match engine.transcribe(&pcm) {
                        Ok(text) => EngineEvent::Transcript(text),
                        Err(error) => EngineEvent::Failed(error.to_string()),
                    },
                    EngineRequest::TranscribePartial { generation, pcm } => {
                        match engine.transcribe(&pcm) {
                            Ok(text) => EngineEvent::Partial { generation, text },
                            Err(_) => EngineEvent::PartialFailed { generation },
                        }
                    }
                };
                if worker_tx.send(event).is_err() {
                    break;
                }
                repaint.request_repaint();
            }
        });
    if let Err(error) = spawned {
        let _ = event_tx.send(EngineEvent::LoadFailed(format!(
            "เริ่มตัวถอดเสียงไม่สำเร็จ: {error}"
        )));
    }
    (request_tx, event_rx)
}
