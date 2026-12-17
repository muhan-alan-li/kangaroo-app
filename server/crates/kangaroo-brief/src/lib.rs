//! The fit-brief engine: three model stages, a mechanical validator, and the
//! SQLite rows the dashboard reads.

pub mod chain;
mod contracts;
pub mod inference;
pub mod llm;
pub mod stages;
pub mod validate;

pub use chain::generate;
pub use llm::LLMError;
