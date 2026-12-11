//! Pure wire protocol modules.
//!
//! Parallel PRs add one standalone file per protocol (e.g. `openai_responses.rs`,
//! `anthropic_messages.rs`, `gemini.rs`, `bedrock_converse.rs`) and register a single
//! `pub mod` line here.

pub mod anthropic_messages;
pub mod anthropic_threads;
#[cfg(feature = "transcription")]
pub mod assemblyai_transcription;
#[cfg(feature = "speech")]
pub mod cartesia_speech;
#[cfg(feature = "speech")]
pub mod deepgram_speech;
#[cfg(feature = "transcription")]
pub mod deepgram_transcription;
#[cfg(feature = "speech")]
pub mod elevenlabs_speech;
#[cfg(feature = "transcription")]
pub mod elevenlabs_transcription;
#[cfg(any(feature = "speech", feature = "transcription"))]
pub mod google_media;
#[cfg(feature = "speech")]
pub mod google_speech;
#[cfg(feature = "transcription")]
pub mod google_transcription;
pub mod openai_chat;
#[cfg(feature = "speech")]
pub mod openai_speech;
#[cfg(feature = "transcription")]
pub mod openai_transcription;
pub mod prepare;
pub mod shared;
#[cfg(feature = "transcription")]
pub mod speaker_turns;
#[cfg(feature = "speech")]
pub mod speech_common;
