//! Pure wire protocol modules.
//!
//! Parallel PRs add one standalone file per protocol (e.g. `openai_responses.rs`,
//! `anthropic_messages.rs`, `gemini.rs`, `bedrock_converse.rs`) and register a single
//! `pub mod` line here.

#[cfg(feature = "amazon-bedrock")]
pub mod bedrock_converse;
pub mod openai_chat;
pub mod shared;
