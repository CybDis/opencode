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
pub mod media;
pub mod protocols;
pub mod provider;
pub mod providers;
pub mod response;
pub mod schema;
pub mod secret;
pub mod transport;

/// Public API constructors (`apis::chat_completions()`, `apis::messages()`, ...).
pub mod apis {
    pub use crate::protocols::anthropic_messages::api as messages;
    #[cfg(feature = "transcription")]
    pub use crate::protocols::assemblyai_transcription::api as assemblyai_transcription;
    #[cfg(feature = "speech")]
    pub use crate::protocols::cartesia_speech::api as cartesia_speech;
    #[cfg(feature = "speech")]
    pub use crate::protocols::deepgram_speech::api as deepgram_speech;
    #[cfg(feature = "transcription")]
    pub use crate::protocols::deepgram_transcription::api as deepgram_transcription;
    #[cfg(feature = "speech")]
    pub use crate::protocols::elevenlabs_speech::api as elevenlabs_speech;
    #[cfg(feature = "transcription")]
    pub use crate::protocols::elevenlabs_transcription::api as elevenlabs_transcription;
    #[cfg(feature = "speech")]
    pub use crate::protocols::google_speech::api as google_speech;
    #[cfg(feature = "transcription")]
    pub use crate::protocols::google_transcription::api as google_transcription;
    pub use crate::protocols::openai_chat::api as chat_completions;
    #[cfg(feature = "speech")]
    pub use crate::protocols::openai_speech::api as openai_speech;
    #[cfg(feature = "transcription")]
    pub use crate::protocols::openai_transcription::api as openai_transcription;
}

/// Top-level convenience verbs backed by a lazy default HTTP [`Client`].
#[cfg(feature = "reqwest-transport")]
pub mod ai {
    use std::path::Path;
    use std::sync::LazyLock;

    use bytes::Bytes;

    use crate::client::{Client, RunOptions};
    use crate::error::Result;
    use crate::schema::events::{EventStream, TextResponse};
    use crate::schema::media::MediaAsset;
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

    /// Read a local file into a [`MediaAsset`] with sniffed media type.
    pub async fn file(path: impl AsRef<Path>) -> Result<MediaAsset> {
        DEFAULT_CLIENT.file(path).await
    }

    /// Materialize a [`MediaAsset`] into owned bytes.
    pub async fn bytes(asset: &MediaAsset) -> Result<Bytes> {
        DEFAULT_CLIENT.bytes(asset).await
    }

    /// Write a [`MediaAsset`] atomically to disk.
    pub async fn write(asset: &MediaAsset, path: impl AsRef<Path>) -> Result<()> {
        DEFAULT_CLIENT.write(asset, path).await
    }

    /// Speech generation verbs backed by the default client.
    #[cfg(feature = "speech")]
    pub mod speech {
        use super::DEFAULT_CLIENT;
        use crate::client::RunOptions;
        use crate::error::Result;
        use crate::media::speech::{SpeechEventStream, SpeechRequest, SpeechResponse};

        pub async fn generate(request: SpeechRequest) -> Result<SpeechResponse> {
            DEFAULT_CLIENT.speech().generate(request).await
        }

        pub async fn generate_with(
            request: SpeechRequest,
            options: RunOptions,
        ) -> Result<SpeechResponse> {
            DEFAULT_CLIENT
                .speech()
                .generate_with(request, options)
                .await
        }

        pub async fn stream(request: SpeechRequest) -> Result<SpeechEventStream> {
            DEFAULT_CLIENT.speech().stream(request).await
        }

        pub async fn stream_with(
            request: SpeechRequest,
            options: RunOptions,
        ) -> Result<SpeechEventStream> {
            DEFAULT_CLIENT.speech().stream_with(request, options).await
        }

        pub async fn collect(stream: SpeechEventStream) -> Result<SpeechResponse> {
            DEFAULT_CLIENT.speech().collect(stream).await
        }
    }

    /// Transcription verbs backed by the default client.
    #[cfg(feature = "transcription")]
    pub mod transcription {
        use super::DEFAULT_CLIENT;
        use crate::client::RunOptions;
        use crate::error::Result;
        use crate::media::job::{AwaitOptions, Job, JobOptions, JobStatus};
        use crate::media::transcription::{
            TranscriptionEventStream, TranscriptionRequest, TranscriptionResponse,
        };
        use crate::provider::Model;

        pub async fn generate(request: TranscriptionRequest) -> Result<TranscriptionResponse> {
            DEFAULT_CLIENT.transcription().generate(request).await
        }

        pub async fn generate_with(
            request: TranscriptionRequest,
            options: AwaitOptions,
        ) -> Result<TranscriptionResponse> {
            DEFAULT_CLIENT
                .transcription()
                .generate_with(request, options)
                .await
        }

        pub async fn stream(request: TranscriptionRequest) -> Result<TranscriptionEventStream> {
            DEFAULT_CLIENT.transcription().stream(request).await
        }

        pub async fn stream_with(
            request: TranscriptionRequest,
            options: AwaitOptions,
        ) -> Result<TranscriptionEventStream> {
            DEFAULT_CLIENT
                .transcription()
                .stream_with(request, options)
                .await
        }

        pub async fn start(request: TranscriptionRequest) -> Result<Job> {
            DEFAULT_CLIENT.transcription().start(request).await
        }

        pub async fn start_with(request: TranscriptionRequest, options: RunOptions) -> Result<Job> {
            DEFAULT_CLIENT
                .transcription()
                .start_with(request, options)
                .await
        }

        pub async fn status(model: &Model, id: &str) -> Result<JobStatus> {
            DEFAULT_CLIENT.transcription().status(model, id).await
        }

        pub async fn status_with(
            model: &Model,
            id: &str,
            options: JobOptions,
        ) -> Result<JobStatus> {
            DEFAULT_CLIENT
                .transcription()
                .status_with(model, id, options)
                .await
        }

        pub async fn result(model: &Model, id: &str) -> Result<TranscriptionResponse> {
            DEFAULT_CLIENT.transcription().result(model, id).await
        }

        pub async fn result_with(
            model: &Model,
            id: &str,
            options: JobOptions,
        ) -> Result<TranscriptionResponse> {
            DEFAULT_CLIENT
                .transcription()
                .result_with(model, id, options)
                .await
        }

        pub async fn cancel(model: &Model, id: &str) -> Result<()> {
            DEFAULT_CLIENT.transcription().cancel(model, id).await
        }

        pub async fn cancel_with(model: &Model, id: &str, options: JobOptions) -> Result<()> {
            DEFAULT_CLIENT
                .transcription()
                .cancel_with(model, id, options)
                .await
        }

        pub async fn collect(stream: TranscriptionEventStream) -> Result<TranscriptionResponse> {
            DEFAULT_CLIENT.transcription().collect(stream).await
        }
    }
}

pub use api::{Api, ApiKind, ApiOverrides, CompiledRequest, LanguageProtocol};
pub use client::{Client, ClientBuilder, RunOptions};
pub use error::{
    AiError, AiErrorReason, HttpContext, HttpRateLimitDetails, JobIncompleteState, NetworkDelivery,
    NetworkPhase, NetworkRecovery, ProviderProblem, Result, StructuredOutputProblem, TimeoutScope,
    TransportOperation, TransportType,
};
pub use media::job::{
    AwaitOptions, DEFAULT_POLL_INTERVAL, DEFAULT_POLL_TIMEOUT, Job, JobOptions, JobStatus,
    PollConfig, ProgressEvent,
};
#[cfg(feature = "speech")]
pub use media::speech::{
    SpeechClient, SpeechEvent, SpeechEventStream, SpeechFinishEvent, SpeechProtocol, SpeechRequest,
    SpeechResponse, SpeechTimestamp, SpeechVoice,
};
#[cfg(feature = "transcription")]
pub use media::transcription::{
    TranscriptionClient, TranscriptionEvent, TranscriptionEventStream, TranscriptionFinishEvent,
    TranscriptionKind, TranscriptionProtocol, TranscriptionRequest, TranscriptionResponse,
    TranscriptionSegment, TranscriptionTimestamps, TranscriptionWord,
};
pub use provider::{AuthSource, Model, ModelDefinition, Provider, ProviderBuilder};
pub use schema::events::{
    AudioMeter, EventStream, ExperimentalUsage, FinishEvent, ImageMeter, MeterFlow, StreamEvent,
    TextResponse, Usage, UsageCost, UsageCostSource, VideoMeter,
};
pub use schema::finish::{FinishDetails, FinishReason, PartialResponse};
pub use schema::media::{
    MediaAsset, MediaInfo, MediaKind, MediaSource, detect_media_type, file_media_type,
    media_type_extension,
};
pub use schema::messages::{
    AssistantContentPart, AssistantMessage, CompactionPart, EffortPart, MediaPart, Message,
    ReasoningPart, SystemMessage, SystemPart, TextPart, ToolCallPart, ToolMessage, ToolResultPart,
    UserContentPart, UserMessage,
};
pub use schema::options::{
    CacheHint, CacheHintKind, CacheMessagesPolicy, CachePolicy, CachePolicyObject, CacheTarget,
    Capabilities, ClientTls, Compatibility, DEFAULT_CHUNK_TIMEOUT, DEFAULT_HEADERS_TIMEOUT,
    ExplicitCacheCapability, HttpOptions, MaxTokensField, NativeMetadata, NativeOptions,
    ReasoningEffort, RequestEncoding, Timeout, TimeoutConfig, ToolUpdateKind,
};
pub use schema::request::Request;
pub use schema::tools::{
    ToolChanges, ToolChoice, ToolDefinition, ToolEntry, ToolNamespace, ToolResultContentPart,
    ToolResultValue,
};
pub use secret::Secret;
pub use transport::{
    ChannelCheckpoint, Continuation, ContinuationAttempt, HttpMiddleware, HttpRequest,
    HttpResponse, MemoryContinuation, Next, Transport, TransportError, WebSocketChannel,
    WebSocketConnector, WebSocketFrame, WebSocketHandshake, WebSocketOptions, middleware_fn,
};
