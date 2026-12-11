//! Shared Gemini `generateContent` / `streamGenerateContent` helpers for Google Speech and
//! Google Transcription, mirroring `packages/ai/src/protocols/utils/gemini-generate-content.ts`.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::classify::reported_code;
use crate::error::{AiError, AiErrorReason, Result};
use crate::media::MediaMode;
use crate::schema::events::{AudioMeter, ImageMeter, MeterFlow, Usage, VideoMeter};
use crate::schema::finish::{FinishDetails, FinishReason, PartialResponse};
use crate::schema::media::{MediaAsset, MediaKind, MediaSource};
use crate::schema::options::NativeMetadata;

const CONTENT_FILTER_REASONS: &[&str] = &[
    "IMAGE_SAFETY",
    "RECITATION",
    "SAFETY",
    "BLOCKLIST",
    "PROHIBITED_CONTENT",
    "SPII",
    "MODEL_ARMOR",
    "IMAGE_PROHIBITED_CONTENT",
    "IMAGE_RECITATION",
    "LANGUAGE",
];

#[derive(Debug, Clone, Deserialize)]
pub struct ModalityTokenCount {
    pub modality: String,
    #[serde(rename = "tokenCount")]
    pub token_count: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct GeminiUsageMetadata {
    #[serde(rename = "promptTokenCount")]
    pub prompt_token_count: Option<u64>,
    #[serde(rename = "candidatesTokenCount")]
    pub candidates_token_count: Option<u64>,
    #[serde(rename = "totalTokenCount")]
    pub total_token_count: Option<u64>,
    #[serde(rename = "promptTokensDetails", default)]
    pub prompt_tokens_details: Option<Vec<Value>>,
    #[serde(rename = "candidatesTokensDetails", default)]
    pub candidates_tokens_details: Option<Vec<Value>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PromptFeedback {
    #[serde(rename = "blockReason")]
    pub block_reason: Option<String>,
    #[serde(rename = "blockReasonMessage")]
    pub block_reason_message: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct GeminiMetadata {
    pub usage: Option<Value>,
    pub finish_reason: Option<String>,
    pub model_version: Option<String>,
    pub response_id: Option<String>,
}

impl GeminiMetadata {
    pub fn track_from_chunk(&mut self, value: &Value) {
        if let Some(u) = value.get("usageMetadata")
            && u.is_object()
        {
            self.usage = Some(u.clone());
        }
        if let Some(fr) = value
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("finishReason"))
            .and_then(Value::as_str)
        {
            self.finish_reason = Some(fr.to_owned());
        }
        if let Some(mv) = value.get("modelVersion").and_then(Value::as_str) {
            self.model_version = Some(mv.to_owned());
        }
        if let Some(rid) = value.get("responseId").and_then(Value::as_str) {
            self.response_id = Some(rid.to_owned());
        }
    }

    pub fn native_metadata(&self, metadata_key: &str) -> NativeMetadata {
        let mut inner = Map::new();
        if let Some(fr) = &self.finish_reason {
            inner.insert("finishReason".into(), Value::String(fr.clone()));
        }
        if let Some(mv) = &self.model_version {
            inner.insert("modelVersion".into(), Value::String(mv.clone()));
        }
        if let Some(rid) = &self.response_id {
            inner.insert("responseId".into(), Value::String(rid.clone()));
        }
        let mut out = BTreeMap::new();
        out.insert(metadata_key.to_owned(), inner);
        out
    }

    pub fn to_usage(&self, metadata_key: &str) -> Option<Usage> {
        let raw = self.usage.as_ref()?;
        let parsed: GeminiUsageMetadata = serde_json::from_value(raw.clone()).ok()?;
        let input = parsed.prompt_token_count;
        let output = parsed.candidates_token_count;
        let total = parsed.total_token_count.or_else(|| match (input, output) {
            (None, None) => None,
            (i, o) => Some(i.unwrap_or(0).saturating_add(o.unwrap_or(0))),
        });

        let prompt_details = parse_modality_details(parsed.prompt_tokens_details.as_deref());
        let cand_details = parse_modality_details(parsed.candidates_tokens_details.as_deref());

        let image = image_flow(
            modality_sum(&prompt_details, "image"),
            modality_sum(&cand_details, "image"),
        );
        let audio = audio_flow(
            modality_sum(&prompt_details, "audio"),
            modality_sum(&cand_details, "audio"),
        );
        let video = video_flow(
            modality_sum(&prompt_details, "video"),
            modality_sum(&cand_details, "video"),
        );

        let mut native = BTreeMap::new();
        if let Some(obj) = raw.as_object() {
            native.insert(metadata_key.to_owned(), obj.clone());
        }

        Some(Usage {
            input_tokens: input,
            output_tokens: output,
            total_tokens: total,
            image,
            audio,
            video,
            native: if native.is_empty() {
                None
            } else {
                Some(native)
            },
            ..Usage::default()
        })
    }
}

fn parse_modality_details(items: Option<&[Value]>) -> Vec<ModalityTokenCount> {
    items
        .unwrap_or(&[])
        .iter()
        .filter_map(|v| serde_json::from_value::<ModalityTokenCount>(v.clone()).ok())
        .collect()
}

fn modality_sum(items: &[ModalityTokenCount], modality: &str) -> Option<u64> {
    let sum: u64 = items
        .iter()
        .filter(|i| i.modality.eq_ignore_ascii_case(modality))
        .map(|i| i.token_count.unwrap_or(0))
        .sum();
    (sum > 0).then_some(sum)
}

fn image_flow(input: Option<u64>, output: Option<u64>) -> Option<MeterFlow<ImageMeter>> {
    if input.is_none() && output.is_none() {
        return None;
    }
    Some(MeterFlow {
        input: input.map(|tokens| ImageMeter {
            tokens: Some(tokens),
            ..ImageMeter::default()
        }),
        output: output.map(|tokens| ImageMeter {
            tokens: Some(tokens),
            ..ImageMeter::default()
        }),
    })
}

fn audio_flow(input: Option<u64>, output: Option<u64>) -> Option<MeterFlow<AudioMeter>> {
    if input.is_none() && output.is_none() {
        return None;
    }
    Some(MeterFlow {
        input: input.map(|tokens| AudioMeter {
            tokens: Some(tokens),
            ..AudioMeter::default()
        }),
        output: output.map(|tokens| AudioMeter {
            tokens: Some(tokens),
            ..AudioMeter::default()
        }),
    })
}

fn video_flow(input: Option<u64>, output: Option<u64>) -> Option<MeterFlow<VideoMeter>> {
    if input.is_none() && output.is_none() {
        return None;
    }
    Some(MeterFlow {
        input: input.map(|tokens| VideoMeter {
            tokens: Some(tokens),
            ..VideoMeter::default()
        }),
        output: output.map(|tokens| VideoMeter {
            tokens: Some(tokens),
            ..VideoMeter::default()
        }),
    })
}

pub fn check_blocked(name: &str, chunk: &Value, frame: &str) -> Option<AiError> {
    let feedback = chunk.get("promptFeedback")?;
    let reason = feedback.get("blockReason").and_then(Value::as_str)?;
    let detail = feedback
        .get("blockReasonMessage")
        .and_then(Value::as_str)
        .map_or_else(String::new, |m| format!(": {m}"));
    Some(AiError::new(AiErrorReason::ContentFilter {
        message: format!("{name} blocked the request ({reason}){detail}"),
        body: Some(frame.to_owned()),
        http: None,
        code: reported_code(Some(frame), None),
    }))
}

pub fn check_stopped(name: &str, chunk: &Value, frame: &str, partial: &str) -> Option<AiError> {
    let finish_reason = chunk
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("finishReason"))
        .and_then(Value::as_str)?;
    if CONTENT_FILTER_REASONS.contains(&finish_reason) {
        return Some(AiError::new(AiErrorReason::ContentFilter {
            message: format!("{name} withheld its output ({finish_reason})"),
            body: Some(frame.to_owned()),
            http: None,
            code: reported_code(Some(frame), None),
        }));
    }
    if finish_reason == "MAX_TOKENS" {
        return Some(
            AiError::new(AiErrorReason::Incomplete {
                message: format!("{name} stopped at its output token limit ({finish_reason})"),
                body: Some(frame.to_owned()),
                http: None,
                finish: FinishDetails {
                    reason: FinishReason::Length,
                    detail: None,
                    raw: Some(finish_reason.to_owned()),
                },
            })
            .with_partial(Some(PartialResponse {
                text: partial.to_owned(),
            })),
        );
    }
    None
}

pub fn path(model_id: &str, mode: MediaMode) -> String {
    let target = if model_id.starts_with("endpoints/") {
        model_id.to_owned()
    } else {
        format!("models/{model_id}")
    };
    match mode {
        MediaMode::Stream => format!("/{target}:streamGenerateContent?alt=sse"),
        MediaMode::Generate => format!("/{target}:generateContent"),
    }
}

/// Encode a `MediaAsset` as either `fileData` (for `google` refs or HTTP(S) videos) or `inlineData`.
pub fn media_part(route_id: &str, asset: &MediaAsset) -> Result<Value> {
    let file_uri = match &asset.source {
        MediaSource::Url { url }
            if asset.kind() == MediaKind::Video
                && (url.starts_with("http://") || url.starts_with("https://")) =>
        {
            Some(url.clone())
        }
        MediaSource::Ref { provider, id } if provider == "google" => Some(id.clone()),
        _ => None,
    };
    if let Some(uri) = file_uri {
        let mut fd = Map::new();
        fd.insert("mimeType".into(), Value::String(asset.media_type.clone()));
        fd.insert("fileUri".into(), Value::String(uri));
        let mut part = Map::new();
        part.insert("fileData".into(), Value::Object(fd));
        return Ok(Value::Object(part));
    }
    let Some(b64) = asset.inline_base64() else {
        return Err(AiError::invalid_request(format!(
            "{route_id} requires inline media (bytes or base64); remote sources must be materialized first"
        )));
    };
    let mut inline = Map::new();
    inline.insert(
        "mimeType".into(),
        Value::String(asset.media_type.to_ascii_lowercase()),
    );
    inline.insert("data".into(), Value::String(b64));
    let mut part = Map::new();
    part.insert("inlineData".into(), Value::Object(inline));
    Ok(Value::Object(part))
}
