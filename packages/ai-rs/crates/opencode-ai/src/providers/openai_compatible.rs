//! OpenAI-compatible provider (`openai_compatible::provider(base_url)`).

use crate::protocols::openai_chat;
#[cfg(feature = "speech")]
use crate::protocols::openai_speech;
#[cfg(feature = "transcription")]
use crate::protocols::openai_transcription;
use crate::provider::{AuthSource, Provider};

/// Build a configurable OpenAI-compatible provider targeting `base_url`.
///
/// Defaults to `provider_id = "openai-compatible"` and keyless auth until `.api_key(...)`
/// or `.api_key_env(...)` is set. Use [`provider_with_id`] to bind a custom diagnostic/metadata id.
pub fn provider(base_url: impl Into<String>) -> Provider {
    provider_with_id("openai-compatible", base_url)
}

/// Build an OpenAI-compatible provider with an explicit provider/metadata ID.
pub fn provider_with_id(id: impl Into<String>, base_url: impl Into<String>) -> Provider {
    let pb = Provider::builder(id)
        .base_url(base_url)
        .auth(AuthSource::None)
        .api(openai_chat::api());

    #[cfg(feature = "speech")]
    let pb = pb.api(openai_speech::api());
    #[cfg(feature = "transcription")]
    let pb = pb.api(openai_transcription::api());

    pb.build()
        .expect("openai-compatible provider definition is valid")
}
