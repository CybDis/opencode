//! Google Gemini TTS (`generateContent` / `streamGenerateContent`) protocol mirroring
//! `packages/ai/src/protocols/google-speech.ts`.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::api::Api;
use crate::error::{AiError, Result};
use crate::media::speech::{SpeechEvent, SpeechEventStream, SpeechProtocol, SpeechRequest};
use crate::media::{MediaBody, MediaMode, read_document};
use crate::protocols::google_media::{self, GeminiMetadata};
use crate::protocols::speech_common::{
    PcmEncoding, container, finish_audio, parse_sample_rate, pcm,
};
use crate::schema::options::{NativeOptions, deep_merge_json};
use crate::transport::ExecutedResponse;
use crate::transport::sse::{SseOptions, SseStream};

pub const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
const DEFAULT_SAMPLE_RATE: u32 = 24000;

/// Typed provider-native `generationConfig` options for Google Speech; unknown keys pass through.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GoogleSpeechOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(rename = "speechConfig", skip_serializing_if = "Option::is_none")]
    pub speech_config: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl GoogleSpeechOptions {
    pub fn extra(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }
}

impl From<GoogleSpeechOptions> for NativeOptions {
    fn from(options: GoogleSpeechOptions) -> Self {
        match serde_json::to_value(options) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }
}

#[derive(Debug, Default)]
pub struct GoogleSpeechProtocol;

fn is_gemini_38_tts(model_id: &str) -> bool {
    let Some(rest) = model_id.strip_prefix("gemini-3.8-") else {
        return false;
    };
    rest.ends_with("-tts") || rest.contains("-tts-")
}

impl SpeechProtocol for GoogleSpeechProtocol {
    fn id(&self) -> &'static str {
        "google-speech"
    }

    fn name(&self) -> &'static str {
        "Google Speech"
    }

    fn path(&self, request: &SpeechRequest, mode: MediaMode) -> String {
        google_media::path(request.model.id(), mode)
    }

    fn encode_request(&self, request: &SpeechRequest, mode: MediaMode) -> Result<MediaBody> {
        let provider = request.model.provider();
        let route = request.model.api().name();

        let mut unsupported = Vec::new();
        if request.instructions.is_some() {
            unsupported.push("instructions");
        }
        if request.speed.is_some() {
            unsupported.push("speed");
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

        if request.timestamps == Some(true) {
            return Err(AiError::unsupported_for(
                "media.timestamps",
                provider,
                route,
                format!("{} does not return timestamps", self.name()),
            ));
        }
        if request.format.as_deref() == Some("pcm")
            && mode == MediaMode::Generate
            && is_gemini_38_tts(request.model.id())
        {
            return Err(AiError::unsupported_for(
                "media.format",
                provider,
                route,
                format!(
                    "{} returns WAV by default for Gemini 3.8 TTS unary requests; omit the format to accept it",
                    self.name()
                ),
            ));
        }
        if let Some(format) = request.format.as_deref()
            && format != "pcm"
        {
            return Err(AiError::unsupported_for(
                "media.format",
                provider,
                route,
                format!(
                    "{} only accepts raw PCM as an explicit format; omit it to accept the provider's default output",
                    self.name()
                ),
            ));
        }

        let mut speech_config = Map::new();
        if let Some(voice) = &request.voice {
            speech_config.insert(
                "voiceConfig".into(),
                json!({ "prebuiltVoiceConfig": { "voiceName": voice.as_str() } }),
            );
        }
        if let Some(language) = &request.language {
            speech_config.insert("languageCode".into(), Value::String(language.clone()));
        }

        let mut gen_config = Map::new();
        gen_config.insert("responseModalities".into(), json!(["AUDIO"]));
        gen_config.insert("speechConfig".into(), Value::Object(speech_config));

        if !request.native.is_empty() {
            deep_merge_json(&mut gen_config, request.native.clone());
        }

        let mut body = Map::new();
        body.insert(
            "contents".into(),
            json!([{ "role": "user", "parts": [{ "text": request.text }] }]),
        );
        body.insert("generationConfig".into(), Value::Object(gen_config));

        if let Some(overlay) = &request.http.body {
            deep_merge_json(&mut body, overlay.clone());
        }

        Ok(MediaBody::json(body))
    }

    fn decode_stream(
        &self,
        request: &SpeechRequest,
        mode: MediaMode,
        _body: &MediaBody,
        response: ExecutedResponse,
    ) -> SpeechEventStream {
        let route_id = request.model.api().name().to_owned();
        let route_name = self.name();
        let requested_format = request.format.clone();

        let (tx, rx) = tokio::sync::mpsc::channel::<Result<SpeechEvent>>(32);
        tokio::spawn(async move {
            let mut chunks: Vec<Bytes> = Vec::new();
            let mut meta = GeminiMetadata::default();
            let mut mime_type: Option<String> = None;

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
                    if !process_google_speech_frame(
                        &route_id,
                        route_name,
                        frame,
                        &mut chunks,
                        &mut meta,
                        &mut mime_type,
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
                if !process_google_speech_frame(
                    &route_id,
                    route_name,
                    doc,
                    &mut chunks,
                    &mut meta,
                    &mut mime_type,
                    &tx,
                )
                .await
                {
                    return;
                }
            }

            let Some(finish_reason) = meta.finish_reason.clone() else {
                let _ = tx
                    .send(Err(AiError::incomplete_stream(
                        "The provider response ended unexpectedly.",
                    )))
                    .await;
                return;
            };

            let sample_rate =
                parse_sample_rate(mime_type.as_deref()).unwrap_or(DEFAULT_SAMPLE_RATE);
            let is_wav = mime_type
                .as_deref()
                .and_then(|m| m.split(';').next())
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("audio/wav"));
            let output = if is_wav {
                container("wav", Some(sample_rate))
            } else {
                pcm(
                    PcmEncoding::PcmS16le,
                    Some(sample_rate),
                    Some(
                        mime_type
                            .unwrap_or_else(|| format!("audio/L16;codec=pcm;rate={sample_rate}")),
                    ),
                )
            };

            if requested_format.as_deref() == Some("pcm")
                && output.info.format.as_deref() != Some("pcm")
            {
                let got = output.info.format.as_deref().unwrap_or("unknown");
                let _ = tx
                    .send(Err(AiError::invalid_output(
                        &route_id,
                        format!("Google Speech returned {got} instead of the requested raw PCM"),
                        None,
                    )))
                    .await;
                return;
            }

            let usage = meta.to_usage("google");
            let native = Some(meta.native_metadata("google"));
            let detail = format!("finish reason: {finish_reason}");
            let _ = tx
                .send(finish_audio(
                    &route_id,
                    &chunks,
                    output,
                    usage,
                    native,
                    Some(&detail),
                ))
                .await;
        });

        SpeechEventStream::new(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        }))
    }
}

async fn process_google_speech_frame(
    route_id: &str,
    route_name: &str,
    frame: String,
    chunks: &mut Vec<Bytes>,
    meta: &mut GeminiMetadata,
    mime_type: &mut Option<String>,
    tx: &tokio::sync::mpsc::Sender<Result<SpeechEvent>>,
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

    meta.track_from_chunk(&chunk);

    if let Some(parts) = chunk
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
    {
        for part in parts {
            if let Some(inline) = part.get("inlineData") {
                if mime_type.is_none()
                    && let Some(mt) = inline.get("mimeType").and_then(Value::as_str)
                {
                    *mime_type = Some(mt.to_owned());
                }
                if let Some(b64) = inline.get("data").and_then(Value::as_str) {
                    let decoded = match STANDARD.decode(b64) {
                        Ok(b) => Bytes::from(b),
                        Err(err) => {
                            let _ = tx
                                .send(Err(AiError::invalid_output(
                                    route_id,
                                    format!("{route_name} sent invalid audio base64: {err}"),
                                    Some(frame),
                                )))
                                .await;
                            return false;
                        }
                    };
                    if !decoded.is_empty() {
                        chunks.push(decoded.clone());
                        if tx
                            .send(Ok(SpeechEvent::AudioDelta { chunk: decoded }))
                            .await
                            .is_err()
                        {
                            return false;
                        }
                    }
                }
            }
        }
    }

    if let Some(err) = google_media::check_stopped(route_name, &chunk, &frame, "") {
        let _ = tx.send(Err(err)).await;
        return false;
    }
    true
}

/// Construct the reusable Google Speech [`Api`].
pub fn api() -> Api {
    Api::speech("google-speech", Arc::new(GoogleSpeechProtocol))
}
