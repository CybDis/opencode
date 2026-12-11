//! Amazon Bedrock provider: Converse (`bedrock-runtime`) and Mantle (`bedrock-mantle`).
//!
//! Port of `packages/ai/src/providers/amazon-bedrock.ts` and `amazon-bedrock/mantle/*`.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::auth::aws_sigv4::{
    AwsAuthMode, AwsCredentialProvider, AwsCredentialSource, AwsCredentials, bedrock_auth,
    resolve_bearer_token, resolve_region,
};
use crate::error::{AiError, AiErrorReason, Result};
use crate::protocols::bedrock_converse::{
    self, BedrockConverseOptions, BedrockGuardrail, BedrockOutputFormat, BedrockThinking,
};
use crate::protocols::openai_chat;
use crate::protocols::shared::openai_default_options;
use crate::provider::{Model, ModelDefinition, Provider};
use crate::schema::options::{HttpOptions, NativeOptions, deep_merge_json};
use crate::secret::Secret;

pub use crate::auth::aws_sigv4::{
    AwsAuthMode as AuthMode, AwsCredentialProvider as CredentialProvider,
    AwsCredentials as Credentials,
};
pub use crate::protocols::bedrock_converse::{
    BedrockConverseOptions as ConverseOptions, BedrockGuardrail as Guardrail,
    BedrockOutputFormat as OutputFormat, BedrockThinking as Thinking,
};

/// Start building an Amazon Bedrock [`Provider`] with explicit region, credentials, or auth mode.
pub fn builder() -> AmazonBedrockBuilder {
    AmazonBedrockBuilder::default()
}

/// Build an Amazon Bedrock [`Provider`] using ambient AWS settings (`AWS_REGION`, `AWS_BEARER_TOKEN_BEDROCK`,
/// or the AWS default credential chain).
pub fn provider() -> Provider {
    builder()
        .build()
        .expect("default amazon-bedrock provider configuration is valid")
}

/// Hand-written builder for the Amazon Bedrock provider (Converse + Mantle).
#[derive(Default)]
pub struct AmazonBedrockBuilder {
    api_key: Option<Secret>,
    auth_mode: AwsAuthMode,
    base_url: Option<String>,
    credentials: Option<AwsCredentials>,
    credential_provider: Option<AwsCredentialProvider>,
    profile: Option<String>,
    region: Option<String>,
    top_p: Option<f64>,
    headers: BTreeMap<String, String>,
    http: HttpOptions,
    native_defaults: NativeOptions,
}

impl AmazonBedrockBuilder {
    /// Set a Bedrock bearer API key (takes precedence over SigV4 unless `auth_mode(AwsAuthMode::SigV4)`).
    pub fn api_key(mut self, key: impl Into<Secret>) -> Self {
        self.api_key = Some(key.into());
        self
    }

    /// Select auth mode (`Auto`, `Bearer`, or `SigV4`).
    pub fn auth_mode(mut self, mode: AwsAuthMode) -> Self {
        self.auth_mode = mode;
        self
    }

    /// Override the computed regional base URL for Converse and Mantle.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    /// Supply static AWS credentials for SigV4 signing.
    pub fn credentials(mut self, credentials: AwsCredentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Supply a dynamic credential resolver invoked fresh on every SigV4-signed request.
    pub fn credential_provider(
        mut self,
        provider: impl Fn() -> Result<AwsCredentials> + Send + Sync + 'static,
    ) -> Self {
        self.credential_provider = Some(Arc::new(provider));
        self
    }

    /// Select an AWS shared config/credentials profile for the default credential chain.
    pub fn profile(mut self, profile: impl Into<String>) -> Self {
        self.profile = Some(profile.into());
        self
    }

    /// Set the AWS region used for both the endpoint URL and the SigV4 signing scope.
    pub fn region(mut self, region: impl Into<String>) -> Self {
        self.region = Some(region.into());
        self
    }

    /// Set a provider-wide default `top_p` sampling value across Converse and Mantle.
    pub fn top_p(mut self, top_p: f64) -> Self {
        self.top_p = Some(top_p);
        self
    }

    /// Add a default HTTP header sent on every request.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers
            .insert(name.into().to_ascii_lowercase(), value.into());
        self
    }

    /// Merge HTTP transport options (headers, timeouts, raw JSON body overlay).
    pub fn http(mut self, http: HttpOptions) -> Self {
        self.http = self.http.merge(&http);
        self
    }

    /// Merge typed or untyped default native options (such as [`BedrockConverseOptions`]).
    pub fn native_defaults(mut self, defaults: impl Into<NativeOptions>) -> Self {
        deep_merge_json(&mut self.native_defaults, defaults.into());
        self
    }

    /// Finalize the Amazon Bedrock [`Provider`], validating region and auth mode constraints.
    pub fn build(self) -> Result<Provider> {
        if self.auth_mode == AwsAuthMode::SigV4 && self.api_key.is_some() {
            return Err(AiError::new(AiErrorReason::ProviderConfiguration {
                provider: "amazon-bedrock".into(),
                message: "Amazon Bedrock SigV4 auth does not accept apiKey".into(),
            }));
        }
        if self.auth_mode == AwsAuthMode::Bearer
            && resolve_bearer_token(self.api_key.as_ref(), None, self.auth_mode).is_none()
        {
            return Err(AiError::new(AiErrorReason::ProviderConfiguration {
                provider: "amazon-bedrock".into(),
                message: "Amazon Bedrock bearer auth requires apiKey".into(),
            }));
        }

        // Capture region once when the provider is built so endpoint host and SigV4 scope always match.
        let region = resolve_region(self.region.as_deref(), self.credentials.as_ref());
        let cred_source = if let Some(provider) = self.credential_provider {
            AwsCredentialSource::Provider(provider)
        } else if let Some(creds) = self.credentials {
            AwsCredentialSource::Static(creds)
        } else {
            AwsCredentialSource::DefaultChain {
                region: region.clone(),
                profile: self.profile,
            }
        };

        let converse_auth = bedrock_auth(
            self.api_key.clone(),
            cred_source.clone(),
            region.clone(),
            "bedrock",
            self.auth_mode,
        );
        let mantle_auth = bedrock_auth(
            self.api_key,
            cred_source,
            region.clone(),
            "bedrock-mantle",
            self.auth_mode,
        );

        let converse_url = self
            .base_url
            .clone()
            .unwrap_or_else(|| format!("https://bedrock-runtime.{region}.amazonaws.com"));
        let mantle_chat_url = self
            .base_url
            .unwrap_or_else(|| format!("https://bedrock-mantle.{region}.api.aws/v1"));

        let top_p = self.top_p;

        let mut pb = Provider::builder("amazon-bedrock")
            .http(self.http)
            .native_defaults(self.native_defaults)
            .api(bedrock_converse::api().with(|o| {
                o.base_url = Some(converse_url);
                o.auth = Some(converse_auth);
                o.metadata_key = Some("bedrock".to_owned());
                o.default_top_p = top_p;
            }))
            .api(openai_chat::api().with(|o| {
                o.base_url = Some(mantle_chat_url);
                o.auth = Some(mantle_auth);
                o.metadata_key = Some("mantle".to_owned());
                o.native_defaults_fn = Some(Arc::new(openai_default_options));
                o.default_top_p = top_p;
            }));

        for (k, v) in self.headers {
            pb = pb.header(k, v);
        }

        pb.build()
    }
}

/// Convenience subpath helpers mirroring `providers/amazon-bedrock/mantle/*` in `@opencode/ai`.
pub mod mantle {
    use super::*;

    /// Build a Bedrock Mantle Chat Completions [`Model`] from an [`AmazonBedrockBuilder`].
    pub fn chat_model(builder: AmazonBedrockBuilder, model_id: impl Into<String>) -> Result<Model> {
        builder
            .build()?
            .model_with(model_id, ModelDefinition::api("chat-completions"))
    }
}

/// Convenience helper for typing Converse native options directly.
pub fn options() -> BedrockConverseOptions {
    BedrockConverseOptions::new()
}

/// Convenience helper for Claude thinking configuration.
pub fn thinking_enabled(budget_tokens: u64) -> BedrockThinking {
    BedrockThinking::enabled(budget_tokens)
}

/// Convenience helper for JSON schema output format.
pub fn output_format(schema: serde_json::Map<String, serde_json::Value>) -> BedrockOutputFormat {
    BedrockOutputFormat::json_schema(schema)
}

/// Convenience helper for Bedrock guardrail configuration.
pub fn guardrail(identifier: impl Into<String>, version: impl Into<String>) -> BedrockGuardrail {
    BedrockGuardrail::new(identifier, version)
}
