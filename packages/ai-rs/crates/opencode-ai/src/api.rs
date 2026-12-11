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

    /// Compute the endpoint path for a specific encoded request body.
    ///
    /// Protocols whose path embeds request fields (such as Bedrock Converse's
    /// `/model/{modelId}/converse-stream`) override this; all other protocols inherit [`Self::path`].
    fn request_path(&self, _request: &Request, _body: &Map<String, Value>) -> String {
        self.path().to_owned()
    }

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

/// Custom user-defined streaming format (`Api::custom`).
pub type CustomStreamFn = Arc<dyn Fn(Request) -> Result<EventStream> + Send + Sync>;

#[derive(Clone)]
pub(crate) enum ApiImpl {
    Language(Arc<dyn LanguageProtocol>),
    CustomLanguage(CustomStreamFn),
}

/// Dynamic per-model base URL resolver attached to an [`Api`] (e.g. Azure deployment URLs).
pub type BaseUrlResolver = Arc<dyn Fn(&str) -> Result<String> + Send + Sync>;

/// Dynamic per-model native defaults resolver attached to an [`Api`] (e.g. GPT-5 defaults on Azure/Mantle).
pub type NativeDefaultsResolver = Arc<dyn Fn(&str) -> NativeOptions + Send + Sync>;

/// Host-bound overrides attached to an [`Api`] via [`Api::with`].
#[derive(Clone, Default)]
pub struct ApiOverrides {
    pub base_url: Option<String>,
    pub base_url_fn: Option<BaseUrlResolver>,
    pub path: Option<String>,
    pub auth: Option<AuthSource>,
    pub metadata_key: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
    pub http: HttpOptions,
    pub capabilities: Capabilities,
    pub compatibility: Compatibility,
    pub native_defaults: NativeOptions,
    pub native_defaults_fn: Option<NativeDefaultsResolver>,
    pub default_top_p: Option<f64>,
}

impl fmt::Debug for ApiOverrides {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiOverrides")
            .field("base_url", &self.base_url)
            .field("has_base_url_fn", &self.base_url_fn.is_some())
            .field("path", &self.path)
            .field("auth", &self.auth)
            .field("metadata_key", &self.metadata_key)
            .field("headers", &self.headers)
            .field("query", &self.query)
            .field("http", &self.http)
            .field("capabilities", &self.capabilities)
            .field("compatibility", &self.compatibility)
            .field("native_defaults", &self.native_defaults)
            .field("has_native_defaults_fn", &self.native_defaults_fn.is_some())
            .field("default_top_p", &self.default_top_p)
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
