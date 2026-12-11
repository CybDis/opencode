//! Experimental APIs that may change without compatibility guarantees.
//!
//! Mirrors `@opencode/ai/experimental`. Enabled via the opt-in `experimental` Cargo feature.

pub use crate::media::extraction::{
    ExtractionAnswer, ExtractionEstimateAnswer, ExtractionField, ExtractionForecastAnswer,
    ExtractionListAnswer, ExtractionListItem, ExtractionRequest, ExtractionResponse,
    ExtractionValueAnswer, NumberOrDate, Span,
};
pub use crate::protocols::cloudflare_run_extraction::{
    CloudflareExtractionSettings, api as cloudflare_run_extraction_api,
    cloudflare_workers_ai_extraction_model,
};
