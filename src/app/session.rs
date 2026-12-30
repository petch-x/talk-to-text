//! Recording and transcription state transitions: audio capture, partial results and final paste.

use std::time::Instant;

use eframe::egui;
use talk_to_text::audio::{self, Recorder};
use talk_to_text::shortcut;

use super::theme::*;
use super::*;

impl TalkToTextApp {
    pub(super) fn receive_engine_events(&mut self) {
        while let Ok(event) = self.engine_rx.try_recv() {
            match event {
                EngineEvent::Ready => {
                    self.loading_model = false;
                    self.engine_ready = true;
                }
                EngineEvent::LoadFailed(message) => {
                    self.loading_model = false;
                    self.engine_ready = false;
                    self.engine_error = Some(message);
                }
                EngineEvent::Partial { generation, text } => {
                    self.handle_partial(generation, text);
                }
                EngineEvent::PartialFailed { generation } => {
                    if let Some(session) = self.streaming.as_mut()
                        && session.generation == generation
                        && !session.finalizing
                    {
                        session.in_flight = false;
                        session.paused = true;
                    }
                }
                EngineEvent::Transcript(text) => {
                    self.transcribing = false;
                    if let Some(session) = self.streaming.take() {
                        self.pending_auto_insert = false;
                        self.finish_realtime_transcript(session, text);
                        continue;
                    }
                    let insert = std::mem::take(&mut self.pending_auto_insert);
                    if text.is_empty() {
                        self.result = None;
                        self.error = Some("ไม่ได้ยินเสียงพูด ลองกดปุ่มแล้วพูดใกล้อีกครั้ง".to_owned());
                    } else {
                        self.error = None;
                        self.result = Some(text.clone());
                        if insert {
                            match shortcut::paste_into_frontmost_app(&text) {
                                Ok(()) => self.copied_at = Some(Instant::now()),
                                Err(message) => {
                                    self.error =
                                        Some(format!("ถอดเสียงแล้ว แต่พิมพ์อัตโนมัติไม่สำเร็จ: {message}"));
                                }
                            }
                        }
                    }
                }
                EngineEvent::Failed(message) => {
                    self.transcribing = false;
                    if let Some(session) = self.streaming.take() {
                        self.pending_auto_insert = false;
                        if !session.typed.is_empty() {
                            self.result = Some(session.typed);
                        }
                        self.error = Some(message);
                        continue;
                    }
                    std::mem::take(&mut self.pending_auto_insert);
                    self.error = Some(message);
                }
            }
        }
    }

    pub(super) fn handle_partial(&mut self, generation: u64, text: String) {
        let mut newly_committed = String::new();
        {
            let Some(session) = self.streaming.as_mut() else {
                return;
            };
            if session.generation != generation || session.finalizing {
                return;
            }
            session.in_flight = false;
            if session.paused {
                return;
            }
            if !text.is_empty() {
                newly_committed = session.agreement.observe(&text);
            }
        }
        if !text.is_empty() {
            self.result = Some(text);
        }
        if newly_committed.is_empty() {
            return;
        }
        match shortcut::insert_text(&newly_committed, &newly_committed) {
            Ok(()) => {
                if let Some(session) = self.streaming.as_mut() {
                    session.typed.push_str(&newly_committed);
                }
            }
            Err(_) => {
                // Stop typing this take but keep recording. At release the remaining suffix
                // (including the chunk that failed to paste) is attempted once with the final text.
                if let Some(session) = self.streaming.as_mut() {
                    session.paused = true;
                }
            }
        }
    }

    pub(super) fn finish_realtime_transcript(
        &mut self,
        session: RealtimeSession,
        final_text: String,
    ) {
        let typed = session.typed;
        if final_text.is_empty() {
            if typed.is_empty() {
                self.result = None;
                self.error = Some("ไม่ได้ยินเสียงพูด ลองกดปุ่มแล้วพูดใกล้อีกครั้ง".to_owned());
            } else {
                let _ = shortcut::set_clipboard_text(&typed);
                self.result = Some(typed);
            }
            return;
        }
        if final_text.starts_with(&typed) {
            let tail = &final_text[typed.len()..];
            match shortcut::insert_text(tail, &final_text) {
                Ok(()) => {
                    self.result = Some(final_text);
                    self.error = None;
                    self.copied_at = Some(Instant::now());
                }
                Err(message) => {
                    self.result = Some(if typed.is_empty() { final_text } else { typed });
                    self.error = Some(format!("ถอดเสียงแล้ว แต่พิมพ์อัตโนมัติไม่สำเร็จ: {message}"));
                }
            }
        } else {
            // Already-typed text can never be retracted safely in an arbitrary target app.
            let _ = shortcut::set_clipboard_text(&final_text);
            self.result = Some(final_text);
            self.error = Some(
                "ข้อความเรียลไทม์บางส่วนต่างจากข้อความสุดท้าย ข้อความเต็มอยู่ในคลิปบอร์ดแล้ว กรุณาตรวจสอบ"
                    .to_owned(),
            );
        }
    }

    pub(super) fn tick_recording(&mut self) {
        let limit = self.max_record_seconds();
        let Some(active) = &self.recording else {
            return;
        };
        if let Some(error) = active.recorder.stream_error() {
            self.recording = None;
            self.streaming = None;
            self.hotkey_owns_recording = false;
            self.pending_auto_insert = false;
            self.error = Some(error);
            return;
        }
        if active.started_at.elapsed().as_secs_f32() >= limit {
            self.stop_and_transcribe();
        }
    }

    pub(super) fn max_record_seconds(&self) -> f32 {
        // Only hotkey dictation in realtime mode streams inside one 30 s Whisper window.
        // The window button remains the original single-shot flow with a 60 s limit.
        if self.streaming.is_some() {
            REALTIME_MAX_RECORD_SECONDS
        } else {
            audio::MAX_RECORD_SECONDS
        }
    }

    /// Sends the next partial decode while a realtime hotkey take is in progress. Only one
    /// partial is allowed in flight at a time so the model worker never builds a backlog.
    pub(super) fn pump_realtime(&mut self) {
        let (generation, duration, snapshot) = {
            let Some(active) = &self.recording else {
                return;
            };
            let Some(session) = &self.streaming else {
                return;
            };
            if session.finalizing || session.in_flight || session.paused {
                return;
            }
            if let Some(last_request) = session.last_request_at
                && last_request.elapsed() < REALTIME_MIN_INTERVAL
            {
                return;
            }
            let duration = active.recorder.duration_secs();
            if duration < REALTIME_START_SECONDS
                || duration - session.last_decoded_duration < REALTIME_MIN_NEW_AUDIO_SECONDS
            {
                return;
            }
            (session.generation, duration, active.recorder.snapshot())
        };
        let captured = match snapshot {
            Ok(captured) => captured,
            Err(_) => {
                if let Some(session) = self.streaming.as_mut() {
                    session.paused = true;
                }
                return;
            }
        };
        let pcm = match audio::prepare_audio(&captured) {
            Ok(pcm) => pcm,
            Err(_) => {
                if let Some(session) = self.streaming.as_mut() {
                    session.paused = true;
                }
                return;
            }
        };
        if !audio::has_speech(&pcm) {
            if let Some(session) = self.streaming.as_mut() {
                session.last_decoded_duration = duration;
            }
            return;
        }
        let Some(session) = self.streaming.as_mut() else {
            return;
        };
        if session.finalizing || session.in_flight || session.paused {
            return;
        }
        session.in_flight = true;
        session.last_request_at = Some(Instant::now());
        session.last_decoded_duration = duration;
        if self
            .engine_tx
            .send(EngineRequest::TranscribePartial { generation, pcm })
            .is_err()
        {
            session.in_flight = false;
            session.paused = true;
        }
    }

    pub(super) fn visual_state(&self) -> VisualState {
        if self.loading_model {
            VisualState::Loading
        } else if self.engine_error.is_some() {
            VisualState::EngineError
        } else if self.recording.is_some() {
            VisualState::Recording
        } else if self.transcribing {
            VisualState::Transcribing
        } else {
            VisualState::Idle
        }
    }

    pub(super) fn toggle_recording(&mut self, ctx: &egui::Context) {
        if !self.engine_ready || self.transcribing || self.capturing_shortcut.is_some() {
            return;
        }
        if self.recording.is_some() {
            self.stop_and_transcribe();
        } else {
            self.hotkey_owns_recording = false;
            self.start_recording(false);
        }
        ctx.request_repaint();
    }

    pub(super) fn start_recording(&mut self, auto_insert: bool) -> bool {
        match Recorder::start() {
            Ok(recorder) => {
                let streaming = if auto_insert && self.realtime_typing {
                    let generation = self.next_stream_generation;
                    self.next_stream_generation =
                        self.next_stream_generation.wrapping_add(1).max(1);
                    Some(RealtimeSession::new(generation))
                } else {
                    None
                };
                self.streaming = streaming;
                self.recording = Some(ActiveRecording {
                    recorder,
                    started_at: Instant::now(),
                });
                self.result = None;
                self.error = None;
                self.copied_at = None;
                self.pending_auto_insert = auto_insert;
                true
            }
            Err(message) => {
                self.error = Some(message);
                self.pending_auto_insert = false;
                self.streaming = None;
                false
            }
        }
    }

    pub(super) fn fail_capture(&mut self, message: String) {
        self.error = Some(message);
        self.streaming = None;
        if std::mem::take(&mut self.pending_auto_insert) {
            self.hotkey_owns_recording = false;
        }
    }

    pub(super) fn stop_and_transcribe(&mut self) {
        let Some(active) = self.recording.take() else {
            return;
        };
        let captured = match active.recorder.stop() {
            Ok(captured) => captured,
            Err(message) => {
                self.fail_capture(message);
                return;
            }
        };
        if captured.duration_secs() < 0.3 {
            self.fail_capture("เสียงสั้นเกินไป กรุณากดปุ่มแล้วพูดอีกครั้ง".to_owned());
            return;
        }
        let pcm = match audio::prepare_audio(&captured) {
            Ok(pcm) => pcm,
            Err(message) => {
                self.fail_capture(message);
                return;
            }
        };
        if !audio::has_speech(&pcm) {
            self.fail_capture("ไม่ได้ยินเสียงพูด ลองกดปุ่มแล้วพูดใกล้อีกครั้ง".to_owned());
            return;
        }
        if let Some(session) = self.streaming.as_mut() {
            session.finalizing = true;
        }
        self.transcribing = true;
        self.error = None;
        if self.engine_tx.send(EngineRequest::Transcribe(pcm)).is_err() {
            self.transcribing = false;
            self.fail_capture("ตัวถอดเสียงหยุดทำงาน กรุณาเปิดแอปอีกครั้ง".to_owned());
        }
    }
}
