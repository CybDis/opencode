//! Wire API definitions and the non-conflicting extension seam for protocols and custom formats.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;
use crate::provider::AuthSource;
use crate::schema::events::EventStream;
use crate::schema::options::{Capabilities, Compatibility, HttpOptions, NativeOptions};
use crate::schema::request::Request;
use crate::transport::{ExecutedResponse, HttpRequest};

/// Modality served by an [`Api`].
///
/// All kinds from `@opencode/ai` are declared up front so parallel modality PRs add routes
/// without altering `Api`, `Provider`, or `Model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApiKind {
    Language,
    Image,
    Video,
    Speech,
    Transcription,
    Embedding,
    Decision,
    Extraction,
}

/// A compiled outbound language request before transport execution.
#[derive(Debug, Clone)]
pub struct CompiledRequest {
    pub api: String,
    pub protocol: String,
    pub http_request: HttpRequest,
    pub body: Map<String, Value>,
}

/// Pure wire protocol implemented by every built-in language API (`openai_chat`, `openai_responses`,
/// `anthropic_messages`, `gemini`, `bedrock_converse`, etc.).
pub trait LanguageProtocol: Send + Sync {
    /// Stable protocol identifier (e.g. `"openai-chat"`, `"openai-responses"`, `"anthropic-messages"`).
    fn id(&self) -> &'static str;

    /// Default endpoint path appended to `base_url` (e.g. `"/chat/completions"`).
    fn path(&self) -> &'static str;

    /// Typed `native` keys this protocol maps or consumes; every other key in `request.native`
    /// is merged unchanged into the wire JSON body (`with_native`).
    fn native_keys(&self) -> &'static [&'static str];

    /// Optional body field where unknown `native` keys are nested instead of the top level.
    fn native_field(&self) -> Option<&'static str> {
        None
    }

    /// Fixed headers every host on this protocol requires (e.g. `anthropic-version`).
    fn fixed_headers(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Encode the canonical [`Request`] into the protocol's wire JSON object.
    fn encode_request(&self, request: &Request) -> Result<Map<String, Value>>;

    /// Convert a checked HTTP response stream into provider-neutral [`StreamEvent`]s.
    fn decode_stream(&self, request: &Request, response: ExecutedResponse) -> EventStream;
}

/// Pure wire protocol implemented by every built-in embedding API.
#[cfg(feature = "embedding")]
pub trait EmbeddingProtocol: Send + Sync {
    /// Stable protocol identifier (e.g. `"openai-embeddings"`, `"google-embed-content"`).
    fn id(&self) -> &'static str;

    /// Default endpoint path for `model_id` appended to `base_url`.
    fn path(&self, model_id: &str) -> String;

    /// Maximum values accepted in one HTTP request; larger requests are split automatically.
    fn max_values(&self, _model_id: &str) -> Option<usize> {
        None
    }

    /// Fixed headers every host on this protocol requires.
    fn fixed_headers(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Encode an [`EmbeddingRequest`](crate::media::embedding::EmbeddingRequest) into a wire JSON object.
    fn encode_request(
        &self,
        request: &crate::media::embedding::EmbeddingRequest,
    ) -> Result<Map<String, Value>>;

    /// Decode a checked HTTP JSON response into an [`EmbeddingResponse`](crate::media::embedding::EmbeddingResponse).
    fn decode_response(
        &self,
        request: &crate::media::embedding::EmbeddingRequest,
        body: &str,
    ) -> Result<crate::media::embedding::EmbeddingResponse>;
}

/// Pure wire protocol implemented by every built-in decision API.
#[cfg(feature = "decision")]
pub trait DecisionProtocol: Send + Sync {
    /// Stable protocol identifier (e.g. `"system-one"`, `"openai-decisions"`, `"google-decisions"`).
    fn id(&self) -> &'static str;

    /// Default endpoint path for `model_id` appended to `base_url`.
    fn path(&self, model_id: &str) -> String;

    /// Whether remote URL media parts must be downloaded and inlined before encoding.
    fn inline_media(&self) -> bool {
        false
    }

    /// Fixed headers every host on this protocol requires.
    fn fixed_headers(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Encode a [`DecisionRequest`](crate::media::decision::DecisionRequest) into a wire JSON object.
    fn encode_request(
        &self,
        request: &crate::media::decision::DecisionRequest,
    ) -> Result<Map<String, Value>>;

    /// Decode a checked HTTP JSON response into a [`DecisionResponse`](crate::media::decision::DecisionResponse).
    fn decode_response(
        &self,
        request: &crate::media::decision::DecisionRequest,
        body: &str,
    ) -> Result<crate::media::decision::DecisionResponse>;
}

/// Pure wire protocol implemented by experimental extraction APIs.
#[cfg(feature = "experimental")]
pub trait ExtractionProtocol: Send + Sync {
    /// Stable protocol identifier (e.g. `"cloudflare-run-extraction"`).
    fn id(&self) -> &'static str;

    /// Default endpoint path for `model_id` appended to `base_url`.
    fn path(&self, model_id: &str) -> String;

    /// Fixed headers every host on this protocol requires.
    fn fixed_headers(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Encode an [`ExtractionRequest`](crate::media::extraction::ExtractionRequest) into a wire JSON object.
    fn encode_request(
        &self,
        request: &crate::media::extraction::ExtractionRequest,
    ) -> Result<Map<String, Value>>;

    /// Decode a checked HTTP JSON response into an [`ExtractionResponse`](crate::media::extraction::ExtractionResponse).
    fn decode_response(
        &self,
        request: &crate::media::extraction::ExtractionRequest,
        body: &str,
    ) -> Result<crate::media::extraction::ExtractionResponse>;
}

/// Custom user-defined streaming format (`Api::custom`).
pub type CustomStreamFn = Arc<dyn Fn(Request) -> Result<EventStream> + Send + Sync>;

/// Model-dependent endpoint path resolver attached to [`ApiOverrides`].
pub type PathFn = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Model-dependent base URL resolver attached to [`ApiOverrides`].
pub type BaseUrlFn = Arc<dyn Fn(&str) -> Result<String> + Send + Sync>;

/// Model-dependent maximum batch size resolver attached to [`MaxValues`].
pub type MaxValuesFn = Arc<dyn Fn(&str) -> Option<usize> + Send + Sync>;

/// Per-request maximum batch size for APIs that split large value lists (such as embeddings).
#[derive(Clone)]
pub enum MaxValues {
    Fixed(usize),
    Dynamic(MaxValuesFn),
}

impl MaxValues {
    pub fn resolve(&self, model_id: &str) -> Option<usize> {
        match self {
            Self::Fixed(n) => Some(*n),
            Self::Dynamic(f) => f(model_id),
        }
    }
}

impl fmt::Debug for MaxValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixed(n) => f.debug_tuple("Fixed").field(n).finish(),
            Self::Dynamic(_) => f.write_str("Dynamic(<fn>)"),
        }
    }
}

#[derive(Clone)]
pub(crate) enum ApiImpl {
    Language(Arc<dyn LanguageProtocol>),
    CustomLanguage(CustomStreamFn),
    #[cfg(feature = "embedding")]
    Embedding(Arc<dyn EmbeddingProtocol>),
    #[cfg(feature = "decision")]
    Decision(Arc<dyn DecisionProtocol>),
    #[cfg(feature = "experimental")]
    Extraction(Arc<dyn ExtractionProtocol>),
}

/// Host-bound overrides attached to an [`Api`] via [`Api::with`].
#[derive(Clone, Default)]
pub struct ApiOverrides {
    pub base_url: Option<String>,
    pub base_url_fn: Option<BaseUrlFn>,
    pub path: Option<String>,
    pub path_fn: Option<PathFn>,
    pub auth: Option<AuthSource>,
    pub max_values: Option<MaxValues>,
    pub metadata_key: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
    pub http: HttpOptions,
    pub capabilities: Capabilities,
    pub compatibility: Compatibility,
    pub native_defaults: NativeOptions,
}

impl fmt::Debug for ApiOverrides {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiOverrides")
            .field("base_url", &self.base_url)
            .field("base_url_fn", &self.base_url_fn.as_ref().map(|_| "<fn>"))
            .field("path", &self.path)
            .field("path_fn", &self.path_fn.as_ref().map(|_| "<fn>"))
            .field("auth", &self.auth)
            .field("max_values", &self.max_values)
            .field("metadata_key", &self.metadata_key)
            .field("headers", &self.headers)
            .field("query", &self.query)
            .field("http", &self.http)
            .field("capabilities", &self.capabilities)
            .field("compatibility", &self.compatibility)
            .field("native_defaults", &self.native_defaults)
            .finish()
    }
}

/// Opaque handle to a wire API (`ChatCompletions`, `Responses`, `Messages`, `Gemini`, ...).
///
/// Built-in protocols keep their encode/decode internals modular; users bind them into providers
/// with `Provider::builder(...)` or override per-host settings with [`Api::with`].
#[derive(Clone)]
pub struct Api {
    name: String,
    kind: ApiKind,
    pub(crate) overrides: ApiOverrides,
    pub(crate) implementation: ApiImpl,
}

impl Api {
    /// Construct a language API backed by a built-in or crate-internal [`LanguageProtocol`].
    pub fn language(name: impl Into<String>, protocol: Arc<dyn LanguageProtocol>) -> Self {
        Self {
            name: name.into(),
            kind: ApiKind::Language,
            overrides: ApiOverrides::default(),
            implementation: ApiImpl::Language(protocol),
        }
    }

    /// Construct a custom language API from a single `Request -> EventStream` function.
    pub fn custom_language(
        name: impl Into<String>,
        stream: impl Fn(Request) -> Result<EventStream> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            kind: ApiKind::Language,
            overrides: ApiOverrides::default(),
            implementation: ApiImpl::CustomLanguage(Arc::new(stream)),
        }
    }

    /// Construct an embedding API backed by an [`EmbeddingProtocol`].
    #[cfg(feature = "embedding")]
    pub fn embedding(name: impl Into<String>, protocol: Arc<dyn EmbeddingProtocol>) -> Self {
        Self {
            name: name.into(),
            kind: ApiKind::Embedding,
            overrides: ApiOverrides::default(),
            implementation: ApiImpl::Embedding(protocol),
        }
    }

    /// Construct a decision API backed by a [`DecisionProtocol`].
    #[cfg(feature = "decision")]
    pub fn decision(name: impl Into<String>, protocol: Arc<dyn DecisionProtocol>) -> Self {
        Self {
            name: name.into(),
            kind: ApiKind::Decision,
            overrides: ApiOverrides::default(),
            implementation: ApiImpl::Decision(protocol),
        }
    }

    /// Construct an experimental extraction API backed by an [`ExtractionProtocol`].
    #[cfg(feature = "experimental")]
    pub fn extraction(name: impl Into<String>, protocol: Arc<dyn ExtractionProtocol>) -> Self {
        Self {
            name: name.into(),
            kind: ApiKind::Extraction,
            overrides: ApiOverrides::default(),
            implementation: ApiImpl::Extraction(protocol),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> ApiKind {
        self.kind
    }

    pub fn base_url(&self) -> Option<&str> {
        self.overrides.base_url.as_deref()
    }

    pub fn metadata_key(&self) -> Option<&str> {
        self.overrides.metadata_key.as_deref()
    }

    pub fn capabilities(&self) -> &Capabilities {
        &self.overrides.capabilities
    }

    pub fn compatibility(&self) -> &Compatibility {
        &self.overrides.compatibility
    }

    /// Return a copy of this API with host-specific overrides applied.
    pub fn with(&self, configure: impl FnOnce(&mut ApiOverrides)) -> Self {
        let mut next = self.clone();
        configure(&mut next.overrides);
        next
    }
}

impl fmt::Debug for Api {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Api")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("base_url", &self.overrides.base_url)
            .finish()
    }
}
