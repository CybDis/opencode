//! `opencode-ai` — Schema-first multi-provider AI SDK for Rust (Rust port of `@opencode/ai`).
//!
//! # Core guarantees
//! - **Plain data:** `Message`, content parts, `StreamEvent`, `Usage`, `FinishDetails`, and `Model`
//!   are plain serializable values.
//! - **Models come only from providers:** build models via `provider.model(id)` or
//!   `provider.model_with(id, definition)`.
//! - **One error type:** every failure is an [`AiError`] with a typed [`AiErrorReason`],
//!   [`AiError::is_retryable`], [`AiError::retry_after_ms`], and optional [`AiError::partial`].
//! - **Open by default:** unknown `native` keys pass through unchanged on every API.

pub mod api;
pub mod classify;
pub mod client;
pub mod error;
#[cfg(feature = "experimental")]
pub mod experimental;
pub mod media;
pub mod protocols;
pub mod provider;
pub mod providers;
pub mod response;
pub mod schema;
pub mod secret;
pub mod transport;

/// Public API constructors (`apis::chat_completions()`, ...).
pub mod apis {
    #[cfg(feature = "decision")]
    pub use crate::protocols::cloudflare_run_decisions::api as cloudflare_run_decisions;
    #[cfg(feature = "decision")]
    pub use crate::protocols::google_decisions::api as google_decisions;
    #[cfg(feature = "embedding")]
    pub use crate::protocols::google_embed_content::api as google_embed_content;
    #[cfg(feature = "embedding")]
    pub use crate::protocols::google_vertex_embed_content::api as google_vertex_embed_content;
    #[cfg(feature = "embedding")]
    pub use crate::protocols::google_vertex_predict_embeddings::api as google_vertex_predict_embeddings;
    pub use crate::protocols::openai_chat::api as chat_completions;
    #[cfg(feature = "decision")]
    pub use crate::protocols::openai_decisions::api as openai_decisions;
    #[cfg(feature = "embedding")]
    pub use crate::protocols::openai_embeddings::api as openai_embeddings;
    #[cfg(feature = "decision")]
    pub use crate::protocols::system_one::api as system_one;
}

/// Top-level convenience verbs backed by a lazy default HTTP [`Client`].
#[cfg(feature = "reqwest-transport")]
pub mod ai {
    use std::sync::LazyLock;

    use crate::client::{Client, RunOptions};
    use crate::error::Result;
    use crate::schema::events::{EventStream, TextResponse};
    use crate::schema::request::Request;

    static DEFAULT_CLIENT: LazyLock<Client> = LazyLock::new(Client::default_http);

    /// Return the shared default HTTP client.
    pub fn client() -> &'static Client {
        &DEFAULT_CLIENT
    }

    /// Run one model call and return its answer text; fails with `Incomplete` unless finish is `stop`.
    pub async fn text(request: Request) -> Result<String> {
        DEFAULT_CLIENT.text(request).await
    }

    /// Run [`text`] with per-call [`RunOptions`].
    pub async fn text_with(request: Request, options: RunOptions) -> Result<String> {
        DEFAULT_CLIENT.text_with(request, options).await
    }

    /// Run one model call and fold its events into a [`TextResponse`].
    pub async fn generate(request: Request) -> Result<TextResponse> {
        DEFAULT_CLIENT.generate(request).await
    }

    /// Run [`generate`] with per-call [`RunOptions`].
    pub async fn generate_with(request: Request, options: RunOptions) -> Result<TextResponse> {
        DEFAULT_CLIENT.generate_with(request, options).await
    }

    /// Stream provider-neutral [`StreamEvent`]s for one model call.
    pub async fn stream(request: Request) -> Result<EventStream> {
        DEFAULT_CLIENT.stream(request).await
    }

    /// Run [`stream`] with per-call [`RunOptions`].
    pub async fn stream_with(request: Request, options: RunOptions) -> Result<EventStream> {
        DEFAULT_CLIENT.stream_with(request, options).await
    }

    /// Fold an [`EventStream`] into a [`TextResponse`].
    pub async fn collect(stream: EventStream) -> Result<TextResponse> {
        DEFAULT_CLIENT.collect(stream).await
    }

    /// Read a local media file into a [`MediaAsset`](crate::MediaAsset).
    pub fn file(path: impl AsRef<std::path::Path>) -> Result<crate::schema::media::MediaAsset> {
        crate::schema::media::MediaAsset::from_file(path)
    }

    /// Embed one or more values with an embedding model.
    #[cfg(feature = "embedding")]
    pub async fn embed(
        request: crate::media::embedding::EmbeddingRequest,
    ) -> Result<crate::media::embedding::EmbeddingResponse> {
        DEFAULT_CLIENT.embed(request).await
    }

    /// Run [`embed`] with per-call [`RunOptions`].
    #[cfg(feature = "embedding")]
    pub async fn embed_with(
        request: crate::media::embedding::EmbeddingRequest,
        options: RunOptions,
    ) -> Result<crate::media::embedding::EmbeddingResponse> {
        DEFAULT_CLIENT.embed_with(request, options).await
    }

    /// Answer typed predicate, choice, and score questions with a decision model.
    #[cfg(feature = "decision")]
    pub async fn decide(
        request: crate::media::decision::DecisionRequest,
    ) -> Result<crate::media::decision::DecisionResponse> {
        DEFAULT_CLIENT.decide(request).await
    }

    /// Run [`decide`] with per-call [`RunOptions`].
    #[cfg(feature = "decision")]
    pub async fn decide_with(
        request: crate::media::decision::DecisionRequest,
        options: RunOptions,
    ) -> Result<crate::media::decision::DecisionResponse> {
        DEFAULT_CLIENT.decide_with(request, options).await
    }

    /// Experimental: extract typed fields from text with an extraction model.
    #[cfg(feature = "experimental")]
    pub async fn extract(
        request: crate::media::extraction::ExtractionRequest,
    ) -> Result<crate::media::extraction::ExtractionResponse> {
        DEFAULT_CLIENT.extract(request).await
    }

    /// Experimental: run [`extract`] with per-call [`RunOptions`].
    #[cfg(feature = "experimental")]
    pub async fn extract_with(
        request: crate::media::extraction::ExtractionRequest,
        options: RunOptions,
    ) -> Result<crate::media::extraction::ExtractionResponse> {
        DEFAULT_CLIENT.extract_with(request, options).await
    }
}

#[cfg(feature = "decision")]
pub use api::DecisionProtocol;
#[cfg(feature = "embedding")]
pub use api::EmbeddingProtocol;
#[cfg(feature = "experimental")]
pub use api::ExtractionProtocol;
pub use api::{Api, ApiKind, ApiOverrides, CompiledRequest, LanguageProtocol, MaxValues};
pub use client::{Client, ClientBuilder, RunOptions};
pub use error::{
    AiError, AiErrorReason, HttpContext, HttpRateLimitDetails, JobIncompleteState, NetworkDelivery,
    NetworkPhase, NetworkRecovery, ProviderProblem, Result, StructuredOutputProblem, TimeoutScope,
    TransportOperation, TransportType,
};
#[cfg(feature = "decision")]
pub use media::decision::{
    ChoiceOption, ChoiceProbability, ChoiceValue, DecisionAnswer, DecisionErrorReason,
    DecisionPart, DecisionQuestion, DecisionRequest, DecisionResponse, PredicateCriteria,
    ScoreLevel, ScoreProbability,
};
#[cfg(feature = "embedding")]
pub use media::embedding::{
    EmbeddingInputType, EmbeddingRequest, EmbeddingResponse, EmbeddingValue,
};
pub use provider::{AuthSource, Model, ModelDefinition, Provider, ProviderBuilder};
pub use schema::events::{
    AudioMeter, EventStream, FinishEvent, ImageMeter, StreamEvent, TextResponse, Usage, UsageCost,
    UsageCostSource, UsageFlow, VideoMeter,
};
pub use schema::finish::{FinishDetails, FinishReason, PartialResponse};
pub use schema::media::{MediaAsset, MediaKind, MediaSource, detect_media_type, file_media_type};
pub use schema::messages::{
    AssistantContentPart, AssistantMessage, CompactionPart, EffortPart, MediaPart, Message,
    ReasoningPart, SystemMessage, SystemPart, TextPart, ToolCallPart, ToolMessage, ToolResultPart,
    UserContentPart, UserMessage,
};
pub use schema::options::{
    CacheHint, CachePolicy, Capabilities, ClientTls, Compatibility, DEFAULT_CHUNK_TIMEOUT,
    DEFAULT_HEADERS_TIMEOUT, HttpOptions, MaxTokensField, MediaInput, NativeMetadata,
    NativeOptions, ReasoningEffort, RequestEncoding, Timeout, TimeoutConfig,
};
pub use schema::request::Request;
pub use schema::tools::{
    ToolChoice, ToolDefinition, ToolEntry, ToolNamespace, ToolResultContentPart, ToolResultValue,
};
pub use secret::Secret;
pub use transport::{
    HttpMiddleware, HttpRequest, HttpResponse, Next, Transport, TransportError, WebSocketChannel,
    WebSocketConnector, WebSocketFrame, WebSocketHandshake, WebSocketOptions, middleware_fn,
};
