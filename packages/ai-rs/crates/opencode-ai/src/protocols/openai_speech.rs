//! OpenAI Speech (`/audio/speech`) protocol mirroring `packages/ai/src/protocols/openai-speech.ts`.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::api::Api;
use crate::error::{AiError, Result};
use crate::media::speech::{SpeechEvent, SpeechEventStream, SpeechProtocol, SpeechRequest};
use crate::media::{MediaBody, MediaMode};
use crate::protocols::shared::json_number_f64;
use crate::protocols::speech_common::{PcmEncoding, container, finish_audio, pcm};
use crate::schema::events::{AudioMeter, MeterFlow, Usage};
use crate::schema::options::{NativeOptions, deep_merge_json};
use crate::transport::ExecutedResponse;
use crate::transport::sse::{SseOptions, SseStream};

pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
pub const PATH: &str = "/audio/speech";
const PCM_SAMPLE_RATE: u32 = 24000;
const FORMATS: &[&str] = &["mp3", "opus", "aac", "flac", "wav", "pcm"];

/// Typed provider-native options for OpenAI Speech; unknown keys pass through unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OpenAiSpeechOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_format: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl OpenAiSpeechOptions {
    pub fn stream_format(mut self, format: impl Into<String>) -> Self {
        self.stream_format = Some(format.into());
        self
    }

    pub fn extra(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }
}

impl From<OpenAiSpeechOptions> for NativeOptions {
    fn from(options: OpenAiSpeechOptions) -> Self {
        match serde_json::to_value(options) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }
}

#[derive(Debug, Default)]
pub struct OpenAiSpeechProtocol;

fn supports_sse(model_id: &str) -> bool {
    if model_id == "tts-1" || model_id == "tts-1-hd" {
        return false;
    }
    if model_id.starts_with("tts-1-") || model_id.starts_with("tts-1-hd-") {
        return false;
    }
    true
}

fn is_sse(body: &MediaBody) -> bool {
    body.json_object()
        .and_then(|o| o.get("stream_format"))
        .and_then(Value::as_str)
        == Some("sse")
}

#[derive(Debug, Deserialize)]
struct SpeechDoneUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    total_tokens: Option<u64>,
}

impl SpeechProtocol for OpenAiSpeechProtocol {
    fn id(&self) -> &'static str {
        "openai-speech"
    }

    fn name(&self) -> &'static str {
        "OpenAI Speech"
    }

    fn path(&self, _request: &SpeechRequest, _mode: MediaMode) -> String {
        PATH.to_owned()
    }

    fn encode_request(&self, request: &SpeechRequest, mode: MediaMode) -> Result<MediaBody> {
        let provider = request.model.provider();
        let route = request.model.api().name();

        if request.language.is_some() {
            return Err(AiError::unsupported_for(
                "media.language",
                provider,
                route,
                format!("{provider}/{route} does not support language"),
            ));
        }
        if request.timestamps == Some(true) {
            return Err(AiError::unsupported_for(
                "media.timestamps",
                provider,
                route,
                format!("{} does not return timestamps", self.name()),
            ));
        }
        if let Some(format) = request.format.as_deref()
            && !FORMATS.contains(&format)
        {
            return Err(AiError::unsupported_for(
                "media.format",
                provider,
                route,
                format!(
                    "{} supports the mp3, opus, aac, flac, wav, and pcm formats, not \"{format}\"",
                    self.name()
                ),
            ));
        }

        let mut body = Map::new();
        body.insert("model".into(), Value::String(request.model.id().to_owned()));
        body.insert("input".into(), Value::String(request.text.clone()));
        if let Some(voice) = &request.voice {
            body.insert(
                "voice".into(),
                serde_json::to_value(voice)
                    .unwrap_or_else(|_| Value::String(voice.as_str().to_owned())),
            );
        }
        if let Some(instructions) = &request.instructions {
            body.insert("instructions".into(), Value::String(instructions.clone()));
        }
        if let Some(format) = &request.format {
            body.insert("response_format".into(), Value::String(format.clone()));
        }
        if let Some(speed) = request.speed
            && let Some(num) = json_number_f64(speed)
        {
            body.insert("speed".into(), num);
        }
        if mode == MediaMode::Stream && supports_sse(request.model.id()) {
            body.insert("stream_format".into(), Value::String("sse".into()));
        }

        if !request.native.is_empty() {
            deep_merge_json(&mut body, request.native.clone());
        }
        if let Some(overlay) = &request.http.body {
            deep_merge_json(&mut body, overlay.clone());
        }

        Ok(MediaBody::json(body))
    }

    fn decode_stream(
        &self,
        request: &SpeechRequest,
        _mode: MediaMode,
        body: &MediaBody,
        response: ExecutedResponse,
    ) -> SpeechEventStream {
        let sse_mode = is_sse(body);
        let format = body
            .json_object()
            .and_then(|o| o.get("response_format"))
            .and_then(Value::as_str)
            .unwrap_or("mp3")
            .to_owned();
        let route_id = request.model.api().name().to_owned();
        let metadata_key = request.model.metadata_key().to_owned();

        let (tx, rx) = tokio::sync::mpsc::channel::<Result<SpeechEvent>>(32);
        tokio::spawn(async move {
            let mut chunks: Vec<Bytes> = Vec::new();
            let mut done = false;
            let mut usage: Option<Usage> = None;

            if sse_mode {
                let mut sse = SseStream::new(response.body, SseOptions::default());
                while let Some(item) = sse.next().await {
                    let frame = match item {
                        Ok(ev) => ev.data,
                        Err(err) => {
                            let _ = tx.send(Err(err)).await;
                            return;
                        }
                    };
                    let parsed: Value = match serde_json::from_str(&frame) {
                        Ok(v) => v,
                        Err(err) => {
                            let _ = tx
                                .send(Err(AiError::invalid_output(
                                    &route_id,
                                    format!("OpenAI Speech sent an invalid stream event: {err}"),
                                    Some(frame),
                                )))
                                .await;
                            return;
                        }
                    };
                    let Some(event_type) = parsed.get("type").and_then(Value::as_str) else {
                        let _ = tx
                            .send(Err(AiError::invalid_output(
                                &route_id,
                                "OpenAI Speech sent a stream event missing `type`",
                                Some(frame),
                            )))
                            .await;
                        return;
                    };
                    match event_type {
                        "speech.audio.delta" => {
                            let Some(b64) = parsed.get("audio").and_then(Value::as_str) else {
                                let _ = tx
                                    .send(Err(AiError::invalid_output(
                                        &route_id,
                                        "OpenAI Speech delta missing `audio` string",
                                        Some(frame),
                                    )))
                                    .await;
                                return;
                            };
                            let decoded = match STANDARD.decode(b64) {
                                Ok(bytes) => Bytes::from(bytes),
                                Err(err) => {
                                    let _ = tx
                                        .send(Err(AiError::invalid_output(
                                            &route_id,
                                            format!(
                                                "OpenAI Speech sent an invalid stream event: {err}"
                                            ),
                                            Some(frame),
                                        )))
                                        .await;
                                    return;
                                }
                            };
                            if !decoded.is_empty() {
                                chunks.push(decoded.clone());
                                if tx
                                    .send(Ok(SpeechEvent::AudioDelta { chunk: decoded }))
                                    .await
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        }
                        "speech.audio.done" => {
                            done = true;
                            if let Some(raw_usage) = parsed.get("usage")
                                && !raw_usage.is_null()
                            {
                                let u: SpeechDoneUsage =
                                    match serde_json::from_value(raw_usage.clone()) {
                                        Ok(u) => u,
                                        Err(err) => {
                                            let _ = tx
                                                .send(Err(AiError::invalid_output(
                                                    &route_id,
                                                    format!(
                                                        "OpenAI Speech sent invalid usage: {err}"
                                                    ),
                                                    Some(frame),
                                                )))
                                                .await;
                                            return;
                                        }
                                    };
                                let mut native = BTreeMap::new();
                                if let Some(obj) = raw_usage.as_object() {
                                    native.insert(metadata_key.clone(), obj.clone());
                                }
                                let audio = u.output_tokens.filter(|t| *t > 0).map(|t| MeterFlow {
                                    input: None,
                                    output: Some(AudioMeter {
                                        tokens: Some(t),
                                        seconds: None,
                                    }),
                                });
                                usage = Some(Usage {
                                    input_tokens: u.input_tokens,
                                    output_tokens: u.output_tokens,
                                    total_tokens: u.total_tokens,
                                    audio,
                                    native: if native.is_empty() {
                                        None
                                    } else {
                                        Some(native)
                                    },
                                    ..Usage::default()
                                });
                            }
                        }
                        _ => {
                            // Ignore unknown future OpenAI speech event types.
                        }
                    }
                }
                if !done {
                    let _ = tx
                        .send(Err(AiError::incomplete_stream(
                            "The provider response ended unexpectedly.",
                        )))
                        .await;
                    return;
                }
            } else {
                let mut body_stream = response.body;
                while let Some(item) = body_stream.next().await {
                    let chunk = match item {
                        Ok(b) => b,
                        Err(err) => {
                            let _ = tx.send(Err(err)).await;
                            return;
                        }
                    };
                    if !chunk.is_empty() {
                        chunks.push(chunk.clone());
                        if tx
                            .send(Ok(SpeechEvent::AudioDelta { chunk }))
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                }
            }

            let desc = if format == "pcm" {
                pcm(PcmEncoding::PcmS16le, Some(PCM_SAMPLE_RATE), None)
            } else {
                container(&format, None)
            };
            let _ = tx
                .send(finish_audio(&route_id, &chunks, desc, usage, None, None))
                .await;
        });

        SpeechEventStream::new(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        }))
    }
}

/// Construct the reusable OpenAI Speech [`Api`].
pub fn api() -> Api {
    Api::speech("openai-speech", Arc::new(OpenAiSpeechProtocol))
}
