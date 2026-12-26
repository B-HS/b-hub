//! How often somebody may ask, and how much they may send.
//!
//! The game waits exactly as long between the records that it sends as these numbers need. With lower ones it could not catch up.

use std::{collections::HashMap, time::Duration};

use strum::{EnumIter, IntoEnumIterator};

use super::error::{Code, RbmsError, Result};
use crate::{
    extract::ForwardedFor,
    rate_limit::{RateLimiter, Usage, client_key},
    time::Timestamp,
};

const MINUTE: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);
/// Tells the pages that there were too many wrong passwords, not too many requests of the visitor.
const TOO_MANY_WRONG_PASSWORDS: &str = "account_attempts";

/// What is counted together. Several endpoints can share one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, EnumIter)]
#[allow(dead_code, reason = "the routes that are limited by some of these are not written yet")]
pub enum Limit {
    // For each address.
    /// Signing in from the game and from the pages, and linking a game account.
    SignIn,
    /// Creating game accounts, from anywhere.
    Register,
    RevokeCurrentToken,
    /// Looking up and ending the session of a page.
    Session,
    /// Everything below `/fe` that anybody may read.
    PublicRead,
    TrainingDownload,

    // For each user of the hub.
    LinkAccount,

    // For each game account.
    /// Wrong passwords from the pages. The game is not counted, so that nobody can lock its players out.
    WrongPassword,
    /// The same from a single address, which runs out long before the other one does. The key also has the address.
    WrongPasswordOfClient,
    ScoreSubmit,
    CourseSubmit,
    ReplayUpload,
    TraceUpload,
    TraceShare,
    SettingWrite,
    FolderRead,
    FolderWrite,
    FolderImport,
    RivalOvertakes,
    MatchTicket,
    TableRecords,
    DanRead,
    DanWrite,
    Dashboard,
    AiCredential,
    AiModels,
    AiSettingWrite,
    AiRecordQuery,
    AiRecordQueryRun,
    AiTraining,
    /// Reading what an AI feature said before. The key also has the name of the feature.
    AiFeature,
    /// Asking an AI feature. The key also has the name of the feature.
    AiFeatureRun,

    // For each administrator.
    ChartPatternWrite,
    ChartPatternRecompute,
    TraceRecompute,
    ChartBlocklistWrite,
}

/// The largest bodies in bytes, for `DefaultBodyLimit`.
#[allow(dead_code, reason = "the routes that accept some of these are not written yet")]
pub mod body {
    const KIB: usize = 1024;
    const MIB: usize = 1024 * KIB;

    pub const ACCOUNT: usize = 16 * KIB;
    pub const SCORE: usize = 256 * KIB;
    pub const COURSE: usize = 256 * KIB;
    pub const REPLAY: usize = 4 * MIB;
    pub const TRACE: usize = 2 * MIB;
    pub const SETTING: usize = 256 * KIB;
    pub const RIVALS: usize = 64 * KIB;
    pub const BUILD: usize = 16 * KIB;
    pub const FOLDER: usize = 512 * KIB;
    pub const DAN_DISPLAY: usize = KIB;
    pub const AI: usize = 4 * KIB;
    pub const AI_RECORD_QUERY: usize = 8 * KIB;
    pub const AI_PRACTICE_FOLDER: usize = 32 * KIB;
    pub const TRAINING: usize = KIB;
    pub const CHART_PATTERN: usize = 4 * MIB;
    pub const CHART_PATTERN_RECOMPUTE: usize = KIB;
    pub const CHART_BLOCKLIST: usize = 2 * MIB;
    /// A difficulty table that an administrator stores.
    pub const TABLE: usize = 5 * MIB;
}

impl Limit {
    const fn quota(self) -> (u32, Duration) {
        match self {
            Self::SignIn | Self::Register | Self::RevokeCurrentToken | Self::LinkAccount | Self::AiCredential | Self::AiModels => {
                (5, MINUTE)
            }
            Self::WrongPassword => (200, HOUR),
            Self::WrongPasswordOfClient => (20, HOUR),
            Self::ReplayUpload | Self::TraceShare | Self::FolderImport => (10, MINUTE),
            Self::MatchTicket => (20, MINUTE),
            Self::TrainingDownload
            | Self::TraceUpload
            | Self::SettingWrite
            | Self::TableRecords
            | Self::DanWrite
            | Self::AiSettingWrite
            | Self::AiRecordQuery
            | Self::AiRecordQueryRun
            | Self::AiTraining
            | Self::AiFeature
            | Self::AiFeatureRun
            | Self::ChartPatternRecompute
            | Self::TraceRecompute => (30, MINUTE),
            Self::ScoreSubmit | Self::CourseSubmit | Self::FolderWrite | Self::RivalOvertakes | Self::Dashboard => (60, MINUTE),
            Self::Session | Self::PublicRead | Self::FolderRead | Self::DanRead | Self::ChartBlocklistWrite => (120, MINUTE),
            Self::ChartPatternWrite => (1200, MINUTE),
        }
    }
}

pub struct Limits(HashMap<Limit, RateLimiter>);

/// A password that counts as a wrong one until it turns out not to be. Requests that arrive together could not be told apart otherwise.
pub struct PasswordAttempt<'a> {
    limits: &'a Limits,
    counted: Vec<(Limit, String, Usage)>,
}

impl PasswordAttempt<'_> {
    pub fn forget(self) {
        for (limit, key, usage) in self.counted {
            self.limits.0[&limit].give_back(&key, usage);
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        let limiters = Limit::iter().map(|limit| {
            let (requests, window) = limit.quota();
            (limit, RateLimiter::new(requests, window))
        });
        Self(limiters.collect())
    }
}

impl Limits {
    /// Counts a request of an account, or of whatever else the key stands for, and refuses it if there were too many.
    pub fn count(&self, limit: Limit, key: &str) -> Result<()> {
        self.use_up(limit, key).map(drop)
    }

    fn use_up(&self, limit: Limit, key: &str) -> Result<Usage> {
        let usage = self.0[&limit].count(key);
        if usage.is_exceeded() {
            let seconds = usage.seconds_left(Timestamp::now());
            return Err(RbmsError::from(Code::RateLimited).retry_after(seconds.unsigned_abs()));
        }
        Ok(usage)
    }

    /// Counts a password for an account before it is checked, and refuses it if there were too many wrong ones.
    pub fn count_password(&self, account: &str, client: &ForwardedFor) -> Result<PasswordAttempt<'_>> {
        let mut attempt = PasswordAttempt {
            limits: self,
            counted: Vec::new(),
        };
        let of_client = format!("{account} {}", client_key(client.address()));
        for (limit, key) in [
            (Limit::WrongPasswordOfClient, of_client),
            (Limit::WrongPassword, account.to_owned()),
        ] {
            match self.use_up(limit, &key) {
                Ok(usage) => attempt.counted.push((limit, key, usage)),
                Err(error) => {
                    attempt.forget();
                    return Err(error.with_reason(TOO_MANY_WRONG_PASSWORDS));
                }
            }
        }
        Ok(attempt)
    }

    /// Counts a request by the address that it came from.
    pub fn count_client(&self, limit: Limit, client: &ForwardedFor) -> Result<()> {
        self.count(limit, &client_key(client.address()))
    }

    /// Counts a request of a visitor. The servers of the pages ask without naming one, and would share the quota of a single visitor.
    pub fn count_visitor(&self, limit: Limit, client: &ForwardedFor) -> Result<()> {
        if client.0.is_none() {
            return Ok(());
        }
        self.count_client(limit, client)
    }
}

#[cfg(test)]
mod tests {
    use axum::response::IntoResponse;

    use super::*;

    fn client(address: Option<&str>) -> ForwardedFor {
        ForwardedFor(address.map(str::to_owned))
    }

    #[test]
    fn counts_every_kind_and_every_client_on_its_own() {
        let limits = Limits::default();
        let (first, second) = (client(Some("203.0.113.1")), client(Some("203.0.113.2, 10.0.0.1")));
        for _ in 0..5 {
            limits.count_client(Limit::SignIn, &first).unwrap();
        }
        let refusal = limits.count_client(Limit::SignIn, &first).unwrap_err().into_response();
        assert_eq!(refusal.status(), 429);
        let wait: u64 = refusal.headers()["retry-after"].to_str().unwrap().parse().unwrap();
        assert!((1..=60).contains(&wait));
        limits.count_client(Limit::SignIn, &second).unwrap();
        limits.count_client(Limit::Register, &first).unwrap();
    }

    #[test]
    fn a_single_address_cannot_use_up_the_attempts_for_an_account() {
        let limits = Limits::default();
        let attempts = |address: String, number: u32| {
            let client = client(Some(&address));
            (0..number).filter(|_| limits.count_password("owner", &client).is_ok()).count()
        };
        for number in 0..30 {
            limits
                .count_password("owner", &client(Some("203.0.113.1")))
                .unwrap_or_else(|_| panic!("{number}"))
                .forget();
        }
        // All addresses of a network are the same client.
        assert_eq!(attempts("2001:db8:1:2::1".to_owned(), 15), 15);
        assert_eq!(attempts("2001:db8:1:2::2".to_owned(), 15), 5);
        for number in 1..=9 {
            assert_eq!(attempts(format!("203.0.113.{number}"), 25), 20, "{number}");
        }
        assert_eq!(attempts("203.0.113.10".to_owned(), 1), 0);
        limits
            .count_password("other", &client(Some("203.0.113.10")))
            .unwrap_or_else(|_| panic!());
    }

    #[test]
    fn does_not_count_the_servers_of_the_pages_as_one_visitor() {
        let limits = Limits::default();
        for _ in 0..200 {
            limits.count_visitor(Limit::PublicRead, &client(None)).unwrap();
        }
        let visitor = client(Some("203.0.113.1"));
        let allowed = (0..200).filter(|_| limits.count_visitor(Limit::PublicRead, &visitor).is_ok());
        assert_eq!(allowed.count(), 120);
    }
}
