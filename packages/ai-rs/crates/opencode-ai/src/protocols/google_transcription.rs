//! Google Gemini Transcription (`generateContent` / `streamGenerateContent`) protocol mirroring
//! `packages/ai/src/protocols/google-transcription.ts`.

use std::sync::Arc;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::api::Api;
use crate::error::{AiError, Result};
use crate::media::transcription::{
    TranscriptionEvent, TranscriptionEventStream, TranscriptionFinishEvent, TranscriptionKind,
    TranscriptionProtocol, TranscriptionRequest, TranscriptionSegment, TranscriptionTimestamps,
    TranscriptionWord,
};
use crate::media::{MediaBody, MediaMode, read_document};
use crate::protocols::google_media::{self, GeminiMetadata};
use crate::schema::options::{NativeOptions, deep_merge_json};
use crate::transport::ExecutedResponse;
use crate::transport::sse::{SseOptions, SseStream};

pub const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

/// Typed provider-native `generationConfig` options for Google Transcription; unknown keys pass through.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoogleTranscriptionOptions {
    #[serde(
        rename = "audioTranscriptionConfig",
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_transcription_config: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl GoogleTranscriptionOptions {
    pub fn extra(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }
}

impl From<GoogleTranscriptionOptions> for NativeOptions {
    fn from(options: GoogleTranscriptionOptions) -> Self {
        match serde_json::to_value(options) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }
}

#[derive(Debug, Default)]
pub struct GoogleTranscriptionProtocol;

#[derive(Debug, Deserialize)]
struct WireGoogleWord {
    word: String,
    #[serde(rename = "startOffset")]
    start_offset: String,
    #[serde(rename = "endOffset")]
    end_offset: String,
    #[serde(rename = "speakerLabel")]
    speaker_label: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireAudioTranscription {
    text: String,
    #[serde(rename = "speakerLabel")]
    speaker_label: Option<String>,
    words: Option<Vec<WireGoogleWord>>,
}

fn parse_seconds(raw: &str) -> Option<f64> {
    let digits = raw.strip_suffix('s')?;
    if digits.is_empty() {
        return None;
    }
    let mut dot_seen = false;
    let mut before_dot = 0usize;
    let mut after_dot = 0usize;
    for ch in digits.chars() {
        if ch == '.' {
            if dot_seen {
                return None;
            }
            dot_seen = true;
        } else if ch.is_ascii_digit() {
            if dot_seen {
                after_dot += 1;
            } else {
                before_dot += 1;
            }
        } else {
            return None;
        }
    }
    if before_dot == 0 || (dot_seen && after_dot == 0) {
        return None;
    }
    digits.parse::<f64>().ok().filter(|v| v.is_finite())
}

impl TranscriptionProtocol for GoogleTranscriptionProtocol {
    fn id(&self) -> &'static str {
        "google-transcription"
    }

    fn name(&self) -> &'static str {
        "Google Transcription"
    }

    fn kind(&self) -> TranscriptionKind {
        TranscriptionKind::Stream
    }

    fn path(&self, request: &TranscriptionRequest, mode: MediaMode) -> String {
        google_media::path(request.model.id(), mode)
    }

    fn validate(&self, request: &TranscriptionRequest, _mode: MediaMode) -> Result<()> {
        let provider = request.model.provider();
        let route = request.model.api().name();
        let mut unsupported = Vec::new();
        if request.prompt.is_some() {
            unsupported.push("prompt");
        }
        if request.speakers.is_some() {
            unsupported.push("speakers");
        }
        if let Some(first) = unsupported.first() {
            return Err(AiError::unsupported_for(
                format!("media.{first}"),
                provider,
                route,
                format!(
                    "{provider}/{route} does not support {}",
                    unsupported.join(", ")
                ),
            ));
        }
        if !request.model.id().contains("transcribe") {
            return Err(AiError::unsupported_for(
                "transcription.model",
                provider,
                route,
                format!(
                    "{} is not a transcription model; use a transcribe model such as gemini-3.5-transcribe",
                    request.model.id()
                ),
            ));
        }
        Ok(())
    }

    fn encode_request(
        &self,
        request: &TranscriptionRequest,
        _mode: MediaMode,
    ) -> Result<MediaBody> {
        let part = google_media::media_part(self.id(), &request.audio)?;

        let mut tx_config = Map::new();
        if let Some(lang) = &request.language {
            tx_config.insert("languageCodes".into(), json!([lang]));
        }
        if request.diarize == Some(true)
            || matches!(
                request.timestamps,
                Some(TranscriptionTimestamps::Word | TranscriptionTimestamps::Segment)
            )
        {
            tx_config.insert("wordTimestamp".into(), Value::Bool(true));
        }
        if request.diarize == Some(true) {
            tx_config.insert("diarization".into(), Value::Bool(true));
        }

        let mut gen_config = Map::new();
        gen_config.insert("audioTranscriptionConfig".into(), Value::Object(tx_config));
        if !request.native.is_empty() {
            deep_merge_json(&mut gen_config, request.native.clone());
        }

        let mut body = Map::new();
        body.insert(
            "contents".into(),
            json!([{ "role": "user", "parts": [part] }]),
        );
        body.insert("generationConfig".into(), Value::Object(gen_config));
        if let Some(overlay) = &request.http.body {
            deep_merge_json(&mut body, overlay.clone());
        }

        Ok(MediaBody::json(body))
    }

    fn decode_stream(
        &self,
        request: &TranscriptionRequest,
        mode: MediaMode,
        _body: &MediaBody,
        response: ExecutedResponse,
    ) -> TranscriptionEventStream {
        let route_id = request.model.api().name().to_owned();
        let route_name = self.name();

        let (tx, rx) = tokio::sync::mpsc::channel::<Result<TranscriptionEvent>>(32);
        tokio::spawn(async move {
            let mut text = String::new();
            let mut segments: Vec<TranscriptionSegment> = Vec::new();
            let mut words: Vec<TranscriptionWord> = Vec::new();
            let mut meta = GeminiMetadata::default();

            if mode == MediaMode::Stream {
                let mut sse = SseStream::new(response.body, SseOptions::default());
                while let Some(item) = sse.next().await {
                    let frame = match item {
                        Ok(ev) => ev.data,
                        Err(err) => {
                            let _ = tx.send(Err(err)).await;
                            return;
                        }
                    };
                    if !process_google_tx_frame(
                        &route_id,
                        route_name,
                        frame,
                        &mut text,
                        &mut segments,
                        &mut words,
                        &mut meta,
                        &tx,
                    )
                    .await
                    {
                        return;
                    }
                }
            } else {
                let doc = match read_document(response.body).await {
                    Ok(d) => d,
                    Err(err) => {
                        let _ = tx.send(Err(err)).await;
                        return;
                    }
                };
                if !process_google_tx_frame(
                    &route_id,
                    route_name,
                    doc,
                    &mut text,
                    &mut segments,
                    &mut words,
                    &mut meta,
                    &tx,
                )
                .await
                {
                    return;
                }
            }

            if meta.finish_reason.is_none() {
                let _ = tx
                    .send(Err(AiError::incomplete_stream(
                        "The provider response ended unexpectedly.",
                    )))
                    .await;
                return;
            }

            let usage = meta.to_usage("google");
            let native = Some(meta.native_metadata("google"));

            let _ = tx
                .send(Ok(TranscriptionEvent::Finish(Box::new(
                    TranscriptionFinishEvent {
                        text,
                        segments: if segments.is_empty() {
                            None
                        } else {
                            Some(segments)
                        },
                        words: if words.is_empty() { None } else { Some(words) },
                        language: None,
                        duration_seconds: None,
                        usage,
                        native,
                    },
                ))))
                .await;
        });

        TranscriptionEventStream::new(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        }))
    }
}

#[allow(clippy::too_many_arguments)]
async fn process_google_tx_frame(
    route_id: &str,
    route_name: &str,
    frame: String,
    full_text: &mut String,
    all_segments: &mut Vec<TranscriptionSegment>,
    all_words: &mut Vec<TranscriptionWord>,
    meta: &mut GeminiMetadata,
    tx: &tokio::sync::mpsc::Sender<Result<TranscriptionEvent>>,
) -> bool {
    let chunk: Value = match serde_json::from_str(&frame) {
        Ok(v) => v,
        Err(err) => {
            let _ = tx
                .send(Err(AiError::invalid_output(
                    route_id,
                    format!("{route_name} sent an invalid stream event: {err}"),
                    Some(frame),
                )))
                .await;
            return false;
        }
    };
    if let Some(err) = google_media::check_blocked(route_name, &chunk, &frame) {
        let _ = tx.send(Err(err)).await;
        return false;
    }

    let mut turn_texts: Vec<String> = Vec::new();
    let mut new_segments: Vec<TranscriptionSegment> = Vec::new();

    if let Some(parts) = chunk
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
    {
        for part in parts {
            if let Some(raw_tx) = part.get("audioTranscription") {
                let wire: WireAudioTranscription = match serde_json::from_value(raw_tx.clone()) {
                    Ok(w) => w,
                    Err(err) => {
                        let _ = tx
                            .send(Err(AiError::invalid_output(
                                route_id,
                                format!(
                                    "{route_name} sent an invalid audioTranscription part: {err}"
                                ),
                                Some(frame),
                            )))
                            .await;
                        return false;
                    }
                };
                let mut turn_words = Vec::new();
                for w in wire.words.unwrap_or_default() {
                    let (Some(start), Some(end)) =
                        (parse_seconds(&w.start_offset), parse_seconds(&w.end_offset))
                    else {
                        let _ = tx
                            .send(Err(AiError::invalid_output(
                                route_id,
                                format!(
                                    "{route_name} sent an invalid word offset: {} / {}",
                                    w.start_offset, w.end_offset
                                ),
                                Some(frame),
                            )))
                            .await;
                        return false;
                    };
                    turn_words.push(TranscriptionWord {
                        text: w.word,
                        start_seconds: start,
                        end_seconds: end,
                        speaker: w.speaker_label.or_else(|| wire.speaker_label.clone()),
                        confidence: None,
                    });
                }
                if let (Some(first), Some(last)) = (turn_words.first(), turn_words.last()) {
                    new_segments.push(TranscriptionSegment {
                        text: wire.text.clone(),
                        start_seconds: first.start_seconds,
                        end_seconds: last.end_seconds,
                        speaker: wire.speaker_label.clone(),
                    });
                }
                all_words.extend(turn_words);
                if !wire.text.is_empty() {
                    turn_texts.push(wire.text);
                }
            }
        }
    }

    let joined = turn_texts.join(" ");
    let delta = if joined.is_empty() || full_text.is_empty() {
        joined
    } else {
        format!(" {joined}")
    };

    let candidate_text = format!("{full_text}{delta}");
    if let Some(err) = google_media::check_stopped(route_name, &chunk, &frame, &candidate_text) {
        let _ = tx.send(Err(err)).await;
        return false;
    }

    *full_text = candidate_text;
    meta.track_from_chunk(&chunk);
    all_segments.extend(new_segments.clone());

    if !delta.is_empty()
        && tx
            .send(Ok(TranscriptionEvent::TextDelta { text: delta }))
            .await
            .is_err()
    {
        return false;
    }
    for segment in new_segments {
        if tx
            .send(Ok(TranscriptionEvent::Segment { segment }))
            .await
            .is_err()
        {
            return false;
        }
    }
    true
}

/// Construct the reusable Google Transcription [`Api`].
pub fn api() -> Api {
    Api::transcription(
        "google-transcription",
        Arc::new(GoogleTranscriptionProtocol),
    )
}
