//! AssemblyAI provider (`assemblyai::provider()`).

use crate::protocols::assemblyai_transcription;
use crate::provider::{AuthSource, Provider};

pub use crate::protocols::assemblyai_transcription::AssemblyAiTranscriptionOptions;

pub const DEFAULT_BASE_URL: &str = assemblyai_transcription::DEFAULT_BASE_URL;
pub const EU_BASE_URL: &str = "https://api.eu.assemblyai.com";

/// Build the AssemblyAI provider reading `ASSEMBLYAI_API_KEY` lazily as the bare `authorization` header.
///
/// Use `.base_url(assemblyai::EU_BASE_URL)` for the EU region.
pub fn provider() -> Provider {
    Provider::builder("assemblyai")
        .base_url(DEFAULT_BASE_URL)
        .auth(AuthSource::header_env(
            "authorization",
            ["ASSEMBLYAI_API_KEY"],
        ))
        .api(assemblyai_transcription::api())
        .build()
        .expect("assemblyai provider definition is valid")
}
