mod account;
mod admin;
mod connect;
mod key;
mod player;
mod widget;

use std::{sync::Arc, time::Duration};

use axum::body::Bytes;
use moka::future::Cache;
use sqlx::{MySql, MySqlPool, Transaction};

use crate::{PublicUrl, auth::ProviderCredentials, background::Background, console::Console, outbound::Outbound};

pub use account::{AccountChanges, SpotifyAccount};
pub use admin::{AccountQuery, KeyQuery, OwnedAccount, OwnedKey, OwnedWidgetToken, WidgetTokenQuery};
pub use key::{CreatedKey, CreatedWidgetToken, KeySummary, NewKey, NewWidgetToken, WidgetTokenSummary};
pub use player::{Access, NowPlaying, Playlists};
pub use widget::{Theme, ThemeQuery};

const MAX_CACHED_COVERS: u64 = 200;
const COVER_LIFETIME: Duration = Duration::from_mins(5);

/// Connects Spotify accounts and shows what they are playing.
#[derive(Clone)]
pub struct Spotify {
    database: MySqlPool,
    background: Background,
    outbound: Outbound,
    credentials: Option<Arc<ProviderCredentials>>,
    state_secret: Arc<str>,
    public_url: PublicUrl,
    console: Console,
    /// Album covers as they are embedded in widgets, by address.
    covers: Cache<String, Bytes>,
}

impl Spotify {
    pub fn new(
        database: MySqlPool,
        background: Background,
        outbound: Outbound,
        credentials: Option<ProviderCredentials>,
        state_secret: &str,
        public_url: PublicUrl,
        console: Console,
    ) -> Self {
        Self {
            database,
            background,
            outbound,
            credentials: credentials.map(Arc::new),
            state_secret: state_secret.into(),
            public_url,
            console,
            covers: Cache::builder()
                .max_capacity(MAX_CACHED_COVERS)
                .time_to_live(COVER_LIFETIME)
                .build(),
        }
    }

    /// Begins a transaction that the other requests of a user wait for. They would not notice the accounts and keys that it adds.
    async fn begin_for(&self, user_id: &str) -> sqlx::Result<Transaction<'static, MySql>> {
        let mut transaction = self.database.begin().await?;
        sqlx::query!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_one(&mut *transaction)
            .await?;
        Ok(transaction)
    }

    /// Whether accounts can be connected.
    #[allow(dead_code, reason = "the overview of a user uses it")]
    pub fn is_configured(&self) -> bool {
        self.credentials.is_some()
    }
}
