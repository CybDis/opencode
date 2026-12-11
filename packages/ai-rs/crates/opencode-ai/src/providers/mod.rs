//! Built-in AI providers, each behind its own Cargo feature flag and standalone file so
//! parallel provider PRs do not conflict.

#[cfg(feature = "amazon-bedrock")]
pub mod amazon_bedrock;
#[cfg(feature = "azure")]
pub mod azure;
#[cfg(feature = "openai-compatible")]
pub mod openai_compatible;
#[cfg(feature = "opencode")]
pub mod opencode;
