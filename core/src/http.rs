//! The one place an HTTP client is configured.

use std::time::Duration;

/// A blocking client. `status_as_error`: whether a 4xx/5xx answer is an `Err` (callers that read
/// the error body themselves turn it off).
pub(crate) fn agent(timeout: Duration, status_as_error: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(status_as_error)
        .build()
        .into()
}
