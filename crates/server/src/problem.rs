//! The one form in which all errors are sent.

use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::http::header::RETRY_AFTER;
use axum::response::{IntoResponse, Response};
use community_pulse_api::ErrorResponse;

/// Sent as an [`ErrorResponse`].
pub struct Problem {
    pub status: StatusCode,
    pub detail: String,
    /// When it makes sense to ask again. Rounded up to a full second.
    pub retry_after: Option<Duration>,
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let body = Json(ErrorResponse {
            detail: self.detail,
        });
        let mut response = (self.status, body).into_response();
        if let Some(wait) = self.retry_after {
            let seconds = wait.as_secs_f64().ceil() as u64;
            response.headers_mut().insert(RETRY_AFTER, seconds.into());
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_rounded_up() {
        for (millis, seconds) in [(1, "1"), (1_000, "1"), (1_001, "2"), (29_400, "30")] {
            let problem = Problem {
                status: StatusCode::TOO_MANY_REQUESTS,
                detail: String::new(),
                retry_after: Some(Duration::from_millis(millis)),
            };
            assert_eq!(problem.into_response().headers()[RETRY_AFTER], seconds);
        }
    }
}
