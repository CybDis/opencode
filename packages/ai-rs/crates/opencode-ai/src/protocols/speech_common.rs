//! Shared helpers for streaming speech protocols mirroring `packages/ai/src/protocols/utils/speech-stream.ts`.

use bytes::Bytes;

use crate::error::{AiError, Result};
use crate::media::speech::{SpeechEvent, SpeechFinishEvent, SpeechTimestamp};
use crate::schema::events::{ExperimentalUsage, Usage};
use crate::schema::media::{MediaAsset, MediaInfo};
use crate::schema::options::NativeMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmEncoding {
    PcmS16le,
    PcmF32le,
    PcmMulaw,
    PcmAlaw,
}

impl PcmEncoding {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PcmS16le => "pcm_s16le",
            Self::PcmF32le => "pcm_f32le",
            Self::PcmMulaw => "pcm_mulaw",
            Self::PcmAlaw => "pcm_alaw",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "pcm_s16le" => Some(Self::PcmS16le),
            "pcm_f32le" => Some(Self::PcmF32le),
            "pcm_mulaw" => Some(Self::PcmMulaw),
            "pcm_alaw" => Some(Self::PcmAlaw),
            _ => None,
        }
    }

    pub fn default_media_type(&self) -> &'static str {
        match self {
            Self::PcmS16le | Self::PcmF32le => "audio/pcm",
            Self::PcmMulaw => "audio/mulaw",
            Self::PcmAlaw => "audio/alaw",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioOutputDesc {
    pub media_type: Option<String>,
    pub info: MediaInfo,
}

pub fn container(format: &str, sample_rate: Option<u32>) -> AudioOutputDesc {
    let media_type = match format {
        "mp3" => Some("audio/mpeg".to_owned()),
        "wav" => Some("audio/wav".to_owned()),
        "opus" => Some("audio/ogg".to_owned()),
        "aac" => Some("audio/aac".to_owned()),
        "flac" => Some("audio/flac".to_owned()),
        _ => None,
    };
    AudioOutputDesc {
        media_type,
        info: MediaInfo {
            format: Some(format.to_owned()),
            sample_rate,
            ..MediaInfo::default()
        },
    }
}

pub fn pcm(
    encoding: PcmEncoding,
    sample_rate: Option<u32>,
    media_type: Option<String>,
) -> AudioOutputDesc {
    AudioOutputDesc {
        media_type: Some(media_type.unwrap_or_else(|| encoding.default_media_type().to_owned())),
        info: MediaInfo {
            format: Some("pcm".to_owned()),
            encoding: Some(encoding.as_str().to_owned()),
            sample_rate,
            channels: Some(1),
            ..MediaInfo::default()
        },
    }
}

/// Extract `rate=<digits>` from a media type parameter string (e.g. `audio/L16;codec=pcm;rate=24000`).
pub fn parse_sample_rate(media_type: Option<&str>) -> Option<u32> {
    let mt = media_type?;
    let lower = mt.to_ascii_lowercase();
    let idx = lower.find("rate=")?;
    let digits: String = lower[idx + 5..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u32>().ok()
}

pub fn timestamps_event(texts: &[String], starts: &[f64], ends: &[f64]) -> Option<SpeechEvent> {
    if texts.is_empty() {
        return None;
    }
    let items = texts
        .iter()
        .enumerate()
        .map(|(i, text)| SpeechTimestamp {
            text: text.clone(),
            start_seconds: starts.get(i).copied().unwrap_or(0.0),
            end_seconds: ends.get(i).copied().unwrap_or(0.0),
        })
        .collect();
    Some(SpeechEvent::Timestamps { items })
}

pub fn header_plan_credits(value: Option<&str>) -> Option<Usage> {
    let amount = value?.trim().parse::<f64>().ok()?;
    if !amount.is_finite() {
        return None;
    }
    Some(Usage {
        experimental: Some(ExperimentalUsage {
            plan_credits: Some(amount),
            ..ExperimentalUsage::default()
        }),
        ..Usage::default()
    })
}

pub fn header_input_characters(value: Option<&str>) -> Option<Usage> {
    let amount = value?.trim().parse::<f64>().ok()?;
    if !amount.is_finite() || amount < 0.0 {
        return None;
    }
    Some(Usage {
        experimental: Some(ExperimentalUsage {
            input_characters: Some(amount as u64),
            ..ExperimentalUsage::default()
        }),
        ..Usage::default()
    })
}

pub fn concat_chunks(chunks: &[Bytes]) -> Bytes {
    let total: usize = chunks.iter().map(Bytes::len).sum();
    let mut out = Vec::with_capacity(total);
    for chunk in chunks {
        out.extend_from_slice(chunk);
    }
    Bytes::from(out)
}

pub fn finish_audio(
    route_id: &str,
    chunks: &[Bytes],
    output: AudioOutputDesc,
    usage: Option<Usage>,
    native: Option<NativeMetadata>,
    detail: Option<&str>,
) -> Result<SpeechEvent> {
    if chunks.is_empty() {
        let suffix = detail.map_or_else(String::new, |d| format!(" ({d})"));
        return Err(AiError::invalid_output(
            route_id,
            format!("The provider returned no audio{suffix}"),
            None,
        ));
    }
    let audio = MediaAsset::bytes_sniffed(concat_chunks(chunks), output.media_type.as_deref())
        .with_info(output.info);
    Ok(SpeechEvent::Finish(Box::new(SpeechFinishEvent {
        audio,
        usage,
        native,
    })))
}
