// NexusOS — nexus-ios
// Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.

//! Keeping the sign-in alive while the app runs.
//!
//! The Xbox logins (the cloud and Remote Play stream tokens and the Xbox Live web
//! token) last a few hours. iOS keeps a suspended app in memory for much longer, so
//! the logins fetched at launch go stale and every request gets HTTP 401 until the app
//! is restarted. Here they are renewed from the saved Microsoft refresh token:
//!
//! - when the app comes back to the foreground (`resume`) and they are close to expiry,
//! - before a stream starts, when they are close to expiry,
//! - and once after any request is refused with 401, then the request is repeated.
//!
//! Every step is logged (target `NexusIOS`, prefix "Sign-in:"), without tokens, so a
//! shared log shows what happened.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nexus_proto::auth_types::StreamTokens;
use parking_lot::Mutex;
use serde_json::json;

use crate::{Inner, LOG, api_credentials};

/// Renew this long before the logins expire, so a stream never starts on a login that
/// is about to run out.
pub(crate) const RENEW_BEFORE_S: i64 = 10 * 60;
/// When the service gave no lifetime, renew logins older than this.
pub(crate) const RENEW_UNKNOWN_AFTER_S: u64 = 60 * 60;

/// The wall clock in Unix seconds (what `StreamTokens::expires_at` is measured in).
pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Whether the logins in use need renewing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Freshness {
    Fresh,
    Due(&'static str),
}

/// `expires_at` is 0 when unknown; `age_s` is how long ago the logins were applied.
pub(crate) fn freshness(expires_at: i64, age_s: Option<u64>, now: i64) -> Freshness {
    if expires_at > 0 {
        if now >= expires_at {
            Freshness::Due("expired")
        } else if now >= expires_at - RENEW_BEFORE_S {
            Freshness::Due("expiring soon")
        } else {
            Freshness::Fresh
        }
    } else {
        match age_s {
            Some(age) if age < RENEW_UNKNOWN_AFTER_S => Freshness::Fresh,
            _ => Freshness::Due("lifetime unknown"),
        }
    }
}

/// A request refused because its login is no longer valid.
pub(crate) fn is_unauthorized(error: &nexus_xbox::Error) -> bool {
    matches!(error, nexus_xbox::Error::Status { status: 401, .. })
}

/// Microsoft refused the saved refresh token itself: only a new sign-in helps. Network
/// failures and server errors are not this; the current logins are kept for those.
pub(crate) fn login_refused(error: &nexus_xbox::Error) -> bool {
    match error {
        nexus_xbox::Error::Auth(message) => {
            message.starts_with("Refresh HTTP 400")
                || message.starts_with("Refresh HTTP 401")
                || message == "No stream token available."
        }
        _ => false,
    }
}

/// State of the logins in use.
#[derive(Default)]
pub(crate) struct Renewal {
    /// One renewal at a time; the others wait and reuse its result.
    lock: tokio::sync::Mutex<()>,
    /// Bumped each time new logins are applied.
    generation: AtomicU64,
    /// Unix seconds the logins in use expire (0 = unknown).
    expires_at: AtomicI64,
    applied_at: Mutex<Option<Instant>>,
    /// The Remote Play token in use, to spot a newer one saved by its own 401 recovery.
    applied_home: Mutex<String>,
}

impl Renewal {
    pub(crate) fn note_applied(&self, tokens: &StreamTokens) {
        self.expires_at.store(tokens.expires_at, Ordering::Release);
        *self.applied_at.lock() = Some(Instant::now());
        self.applied_home.lock().clone_from(&tokens.xhome_token);
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn clear(&self) {
        self.expires_at.store(0, Ordering::Release);
        *self.applied_at.lock() = None;
        self.applied_home.lock().clear();
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub(crate) fn freshness(&self) -> Freshness {
        let age = self.applied_at.lock().map(|at| at.elapsed().as_secs());
        freshness(self.expires_at.load(Ordering::Acquire), age, unix_now())
    }

    /// Minutes left on the logins in use, for the log (None when unknown).
    fn minutes_left(&self) -> Option<i64> {
        let expires = self.expires_at.load(Ordering::Acquire);
        (expires > 0).then(|| (expires - unix_now()) / 60)
    }
}

impl Inner {
    fn signed_in_now(&self) -> bool {
        self.signed_in.load(Ordering::Acquire)
    }

    /// Puts renewed logins in place without telling the app it signed in again (the
    /// screens stay as they are).
    fn apply_renewed(&self, tokens: &StreamTokens) {
        let (host, token) = api_credentials(tokens);
        self.api.update_credentials(&host, &token);
        self.home_api
            .update_credentials(&tokens.xhome_host, &tokens.xhome_token);
        if !tokens.web_token.is_empty() {
            *self.web_token.lock() = (tokens.web_token_uhs.clone(), tokens.web_token.clone());
        }
        self.renewal.note_applied(tokens);
    }

    /// Renews the logins, unless another call already did since `seen`. True when
    /// usable logins are in place afterwards.
    pub(crate) async fn renew_tokens(&self, why: &str, seen: u64, resume: bool) -> bool {
        let _one_at_a_time = self.renewal.lock.lock().await;
        if !self.signed_in_now() {
            return false;
        }
        if self.renewal.generation() != seen {
            tracing::info!(target: LOG, "Sign-in: already renewed ({why})");
            return true;
        }
        // Remote Play renews its own login on a 401 and saves the whole new bundle.
        if let Ok(stored) = self.auth.restore_stream_tokens() {
            let newer = !stored.xhome_token.is_empty()
                && stored.xhome_token != *self.renewal.applied_home.lock()
                && freshness(stored.expires_at, Some(0), unix_now()) == Freshness::Fresh;
            if newer {
                self.apply_renewed(&stored);
                tracing::info!(
                    target: LOG,
                    "Sign-in: using the newer saved login ({why}); {} min left",
                    self.renewal.minutes_left().unwrap_or(-1)
                );
                self.host
                    .event(&json!({ "type": "tokensRenewed", "resume": resume }));
                return true;
            }
        }
        tracing::info!(target: LOG, "Sign-in: renewing the Xbox login ({why})");
        let started = Instant::now();
        match self.auth.refresh_stream_tokens().await {
            Ok(tokens) => {
                if !self.signed_in_now() {
                    tracing::info!(target: LOG, "Sign-in: signed out while renewing; dropped");
                    return false;
                }
                self.apply_renewed(&tokens);
                tracing::info!(
                    target: LOG,
                    "Sign-in: renewed in {} ms (cloud {}, Remote Play {}, web {}); {} min left",
                    started.elapsed().as_millis(),
                    if tokens.xcloud_token.is_empty() { "no" } else { "yes" },
                    if tokens.xhome_token.is_empty() { "no" } else { "yes" },
                    if tokens.web_token.is_empty() { "no" } else { "yes" },
                    self.renewal.minutes_left().unwrap_or(-1)
                );
                self.host
                    .event(&json!({ "type": "tokensRenewed", "resume": resume }));
                true
            }
            Err(error) if login_refused(&error) => {
                tracing::warn!(target: LOG, "Sign-in: Microsoft refused the saved login; a new sign-in is needed: {error}");
                self.renewal.clear();
                self.error(
                    "signIn",
                    "Your Microsoft sign-in has expired. Sign in again to carry on.",
                );
                self.signed_out("expired");
                false
            }
            Err(error) => {
                tracing::warn!(target: LOG, "Sign-in: renewal failed after {} ms, keeping the current login: {error}", started.elapsed().as_millis());
                false
            }
        }
    }

    /// Renews the logins first when they are expired or about to expire.
    pub(crate) async fn ensure_fresh(&self, why: &str, resume: bool) -> bool {
        if !self.signed_in_now() {
            return false;
        }
        match self.renewal.freshness() {
            Freshness::Fresh => {
                if resume {
                    tracing::info!(
                        target: LOG,
                        "Sign-in: back in the foreground; login still good ({} min left)",
                        self.renewal.minutes_left().unwrap_or(-1)
                    );
                }
                true
            }
            Freshness::Due(reason) => {
                let seen = self.renewal.generation();
                self.renew_tokens(&format!("{why}, {reason}"), seen, resume)
                    .await
            }
        }
    }

    /// Runs `call` with fresh logins; when it is refused with 401, renews the logins
    /// once and runs it again. `call` must read the logins each time it is called.
    pub(crate) async fn authorized<T, F, Fut>(&self, what: &str, call: F) -> nexus_xbox::Result<T>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = nexus_xbox::Result<T>>,
    {
        if !self.signed_in_now() {
            return call().await;
        }
        self.ensure_fresh(what, false).await;
        let seen = self.renewal.generation();
        match call().await {
            Err(error) if is_unauthorized(&error) => {
                tracing::warn!(target: LOG, "Sign-in: {what} was refused (HTTP 401); renewing and trying once more");
                if !self
                    .renew_tokens(&format!("{what} refused"), seen, false)
                    .await
                {
                    return Err(error);
                }
                let second = call().await;
                match &second {
                    Ok(_) => tracing::info!(target: LOG, "Sign-in: {what} worked after renewing"),
                    Err(e) if is_unauthorized(e) => {
                        tracing::warn!(target: LOG, "Sign-in: {what} still refused after renewing")
                    }
                    Err(_) => {}
                }
                second
            }
            other => other,
        }
    }

    /// Runs `start` now when the logins are fresh, or after renewing them.
    pub(crate) fn with_fresh_tokens(
        self: &Arc<Self>,
        why: &'static str,
        start: impl FnOnce(&Arc<Self>) + Send + 'static,
    ) {
        if !self.signed_in_now() || self.renewal.freshness() == Freshness::Fresh {
            return start(self);
        }
        let this = Arc::clone(self);
        self.runtime.spawn(async move {
            this.ensure_fresh(why, false).await;
            start(&this);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_are_renewed_shortly_before_they_expire() {
        let now = 1_000_000;
        assert_eq!(freshness(now + 3600, Some(10), now), Freshness::Fresh);
        assert_eq!(
            freshness(now + RENEW_BEFORE_S - 1, Some(10), now),
            Freshness::Due("expiring soon")
        );
        assert_eq!(freshness(now, Some(10), now), Freshness::Due("expired"));
        assert_eq!(freshness(now - 7200, None, now), Freshness::Due("expired"));
    }

    #[test]
    fn logins_without_a_lifetime_are_renewed_after_an_hour() {
        let now = 1_000_000;
        assert_eq!(freshness(0, Some(60), now), Freshness::Fresh);
        assert_eq!(
            freshness(0, Some(RENEW_UNKNOWN_AFTER_S), now),
            Freshness::Due("lifetime unknown")
        );
        assert_eq!(freshness(0, None, now), Freshness::Due("lifetime unknown"));
    }

    #[test]
    fn only_401_triggers_a_retry() {
        let refused = nexus_xbox::Error::Status {
            status: 401,
            body: String::new(),
        };
        let forbidden = nexus_xbox::Error::Status {
            status: 403,
            body: String::new(),
        };
        assert!(is_unauthorized(&refused));
        assert!(!is_unauthorized(&forbidden));
        assert!(!is_unauthorized(&nexus_xbox::Error::Http("offline".into())));
    }

    #[test]
    fn only_a_refused_refresh_token_signs_out() {
        let refused = nexus_xbox::Error::Auth("Refresh HTTP 400: invalid_grant".into());
        assert!(login_refused(&refused));
        assert!(login_refused(&nexus_xbox::Error::Auth(
            "No stream token available.".into()
        )));
        assert!(!login_refused(&nexus_xbox::Error::Http(
            "Network error: offline".into()
        )));
        assert!(!login_refused(&nexus_xbox::Error::Timeout("slow".into())));
        assert!(!login_refused(&nexus_xbox::Error::Status {
            status: 500,
            body: String::new()
        }));
    }

    #[test]
    fn renewal_state_tracks_the_logins_in_use() {
        let renewal = Renewal::default();
        assert_eq!(renewal.freshness(), Freshness::Due("lifetime unknown"));
        let start = renewal.generation();
        let tokens = StreamTokens {
            xhome_token: "HOME".into(),
            expires_at: unix_now() + 4 * 3600,
            ..StreamTokens::default()
        };
        renewal.note_applied(&tokens);
        assert_eq!(renewal.freshness(), Freshness::Fresh);
        assert_eq!(renewal.generation(), start + 1);
        assert_eq!(*renewal.applied_home.lock(), "HOME");
        renewal.clear();
        assert_eq!(renewal.generation(), start + 2);
        assert_eq!(renewal.freshness(), Freshness::Due("lifetime unknown"));
    }
}
