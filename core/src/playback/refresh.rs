//! The refresher contract between playback and the resolve chain.
//!
//! Spec: `1 Streaming Playback` → "expired URL", DECISION #6.
//!
//! A resolved stream URL dies eventually (YouTube invalidates early, and the
//! cache trusts a URL for four hours). When the stream refuses mid-download the
//! spool needs a fresh URL, and only the code that owns [`ResolveChain`] can
//! produce one.
//!
//! Three rules make this safe:
//!
//! - The refresher is **mandatory** on [`crate::playback::Player::start`], so a
//!   future UI cannot build a player that forgets the chain.
//! - It returns **only a URL**. The engine owns resume: continuing at the next
//!   unwritten byte is its decision, not a caller's.
//! - It is **synchronous**. The engine thread has no runtime (E-009), so the
//!   adapter that implements this runs the async resolve itself and waits with
//!   a deadline.
//!
//! [`ResolveChain`]: crate::streaming::ResolveChain

use crate::error::AppError;

/// Supplies a fresh URL for a track whose stream was refused.
///
/// Implementations must not block forever: the engine cannot cancel a call in
/// progress, so the adapter applies its own deadline and returns a transient
/// error when it expires.
pub trait StreamRefresher: Send + Sync {
    /// `track_id` is the same namespaced id the caller resolved with
    /// (`yt:<video_id>`). Returns the fresh, playable URL.
    fn refresh(&self, track_id: &str) -> Result<String, AppError>;
}
