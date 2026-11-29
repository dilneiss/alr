//! Canonical `/v1/systemone` engine, re-exported from [`alr_models::systemone_api`].
//!
//! The implementation moved to `alr-models` so that the headless serving runtime
//! can use the canonical decision contract without linking the agent
//! applications. This module keeps the historical `alr_agent::systemone` path
//! working for every existing caller.

pub use alr_models::systemone_api::*;
