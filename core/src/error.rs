//! Error classification.
//!
//! Spec: `8b. The Error Classification System`. Every failure falls into
//! exactly one bucket, and the bucket decides the UI response:
//!
//! | Class     | Retry? | UI                                                |
//! |-----------|--------|---------------------------------------------------|
//! | Transient | yes    | "Retrying…", silent fallback where possible       |
//! | Permanent | no     | "Not available in your region" / "no longer exists"|
//! | Auth      | no     | banner in Settings, reconnect flow                |
//! | NotFound  | no     | calm empty state, not an error                    |
//!
//! Note: the field is called `origin`, not `source`, because `thiserror`
//! treats a field named `source` as an underlying error and demands
//! `std::error::Error` on it.

use std::fmt;
use std::future::Future;
use std::time::Duration;

/// Where a failure came from. Used for log categories and for choosing the
/// fallback chain (streaming, lyrics, metadata all have their own).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorSource {
    Streaming,
    Lyrics,
    Metadata,
    Search,
    Home,
    Account,
    Subsonic,
    Jellyfin,
    Playback,
    Network,
    Storage,
}

impl ErrorSource {
    /// Stable string used as the log category (one word, lowercase).
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorSource::Streaming => "streaming",
            ErrorSource::Lyrics => "lyrics",
            ErrorSource::Metadata => "metadata",
            ErrorSource::Search => "search",
            ErrorSource::Home => "home",
            ErrorSource::Account => "account",
            ErrorSource::Subsonic => "subsonic",
            ErrorSource::Jellyfin => "jellyfin",
            ErrorSource::Playback => "playback",
            ErrorSource::Network => "network",
            ErrorSource::Storage => "storage",
        }
    }
}

impl fmt::Display for ErrorSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the user has to do to clear an `Auth` error. Rendered as the action
/// button on the Settings banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthAction {
    ReconnectSpotify,
    ReconnectYtm,
    ReconnectApple,
    ReconnectTidal,
    ReconnectSubsonic,
    ReconnectJellyfin,
    EnableProxy,
    None,
}

impl AuthAction {
    pub fn as_str(self) -> &'static str {
        match self {
            AuthAction::ReconnectSpotify => "reconnect_spotify",
            AuthAction::ReconnectYtm => "reconnect_ytm",
            AuthAction::ReconnectApple => "reconnect_apple",
            AuthAction::ReconnectTidal => "reconnect_tidal",
            AuthAction::ReconnectSubsonic => "reconnect_subsonic",
            AuthAction::ReconnectJellyfin => "reconnect_jellyfin",
            AuthAction::EnableProxy => "enable_proxy",
            AuthAction::None => "none",
        }
    }
}

/// The one error type crossing the Rust ↔ Kotlin boundary.
#[derive(Debug, Clone, thiserror::Error, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppError {
    /// Retrying can succeed (timeout, 503, expired stream URL, unreachable
    /// self-hosted server).
    #[error("[transient:{origin}] {message}")]
    Transient {
        origin: ErrorSource,
        message: String,
        retry_after_ms: Option<u64>,
    },

    /// Retrying will not succeed (403 geo-block, removed track, disk full).
    #[error("[permanent:{origin}] {message}")]
    Permanent {
        origin: ErrorSource,
        message: String,
        code: Option<u16>,
    },

    /// The platform needs fresh credentials before anything else works.
    #[error("[auth:{origin}] {message}")]
    Auth {
        origin: ErrorSource,
        message: String,
        action: AuthAction,
    },

    /// Expected absence. Rendered as an empty state, never as an error.
    #[error("[not_found:{origin}] {what}")]
    NotFound { origin: ErrorSource, what: String },
}

impl AppError {
    pub fn transient(origin: ErrorSource, message: impl Into<String>) -> Self {
        AppError::Transient {
            origin,
            message: message.into(),
            retry_after_ms: None,
        }
    }

    pub fn permanent(origin: ErrorSource, message: impl Into<String>, code: Option<u16>) -> Self {
        AppError::Permanent {
            origin,
            message: message.into(),
            code,
        }
    }

    pub fn auth(origin: ErrorSource, message: impl Into<String>, action: AuthAction) -> Self {
        AppError::Auth {
            origin,
            message: message.into(),
            action,
        }
    }

    pub fn not_found(origin: ErrorSource, what: impl Into<String>) -> Self {
        AppError::NotFound {
            origin,
            what: what.into(),
        }
    }

    pub fn origin(&self) -> ErrorSource {
        match self {
            AppError::Transient { origin, .. }
            | AppError::Permanent { origin, .. }
            | AppError::Auth { origin, .. }
            | AppError::NotFound { origin, .. } => *origin,
        }
    }

    /// True when `with_retry` should try again.
    pub fn is_transient(&self) -> bool {
        matches!(self, AppError::Transient { .. })
    }

    /// True when the UI should offer a "reconnect" action instead of a retry.
    pub fn is_auth(&self) -> bool {
        matches!(self, AppError::Auth { .. })
    }
}

/// Retry wrapper used by every network-facing call.
///
/// Only `Transient` errors are retried. `Permanent`, `Auth` and `NotFound`
/// return immediately — retrying a geo-block wastes the user's time and quota.
pub async fn with_retry<T, F, Fut>(
    mut operation: F,
    max_retries: u32,
    base_delay: Duration,
) -> Result<T, AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, AppError>>,
{
    let mut last_message = String::new();

    for attempt in 0..max_retries {
        match operation().await {
            Ok(value) => return Ok(value),
            Err(AppError::Transient {
                message,
                retry_after_ms,
                ..
            }) => {
                last_message = message;
                let delay = retry_after_ms
                    .map(Duration::from_millis)
                    .unwrap_or(base_delay * 2u32.pow(attempt));
                tokio::time::sleep(delay).await;
            }
            Err(other) => return Err(other),
        }
    }

    Err(AppError::transient(
        ErrorSource::Network,
        format!("failed after {max_retries} attempts: {last_message}"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn retries_transient_until_success() {
        let attempts = Arc::new(AtomicU32::new(0));

        let result = {
            let attempts = attempts.clone();
            with_retry(
                move || {
                    let attempts = attempts.clone();
                    async move {
                        let n = attempts.fetch_add(1, Ordering::SeqCst) + 1;
                        if n < 3 {
                            Err(AppError::transient(ErrorSource::Network, "timeout"))
                        } else {
                            Ok(42u32)
                        }
                    }
                },
                4,
                Duration::from_millis(1),
            )
            .await
        };

        assert_eq!(result.unwrap(), 42);
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn does_not_retry_permanent_errors() {
        let attempts = Arc::new(AtomicU32::new(0));

        let result = {
            let attempts = attempts.clone();
            with_retry(
                move || {
                    let attempts = attempts.clone();
                    async move {
                        attempts.fetch_add(1, Ordering::SeqCst);
                        Err::<u32, AppError>(AppError::permanent(
                            ErrorSource::Streaming,
                            "geo-blocked",
                            Some(403),
                        ))
                    }
                },
                5,
                Duration::from_millis(1),
            )
            .await
        };

        assert!(matches!(
            result,
            Err(AppError::Permanent { code: Some(403), .. })
        ));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn serializes_with_a_kind_tag() {
        let err = AppError::auth(
            ErrorSource::Account,
            "session expired",
            AuthAction::ReconnectSpotify,
        );
        let json = serde_json::to_string(&err).expect("serializes");
        assert!(json.contains("\"kind\":\"auth\""));
        assert!(json.contains("\"action\":\"reconnect_spotify\""));
    }
}
