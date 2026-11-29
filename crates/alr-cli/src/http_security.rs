//! V5 HTTP service hardening middleware.
//!
//! The implementation moved to `alr-serving` so the full runtime and the
//! headless runtime share one set of limits, one rate limiter and one timeout
//! behaviour. This module keeps the historical `alr_cli::http_security` path
//! working for the full runtime and its tests.

pub use alr_serving::security::*;
