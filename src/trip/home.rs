//! What pages show that are about the whole site: the first one and the map for search engines.

use chrono::NaiveDate;
use serde::Serialize;
use sqlx::query_as;

use super::{
    Result, Trip,
    board::BoardKind,
    explore::Card,
    post::{PostFilter, PostItem},
};
use crate::time::Timestamp;

const POSTS_FOR_VISITORS: u32 = 6;
const POSTS_FOR_USERS: u32 = 8;
const REVIEWS: u32 = 4;
/// How many addresses of each kind search engines hear of.
const SITEMAP_LIMIT: i32 = 2000;

/// The first page of the site.
#[derive(Debug, Serialize)]
pub struct Home {
    recent: Vec<Card>,
    posts: Vec<PostItem>,
    /// Missing for those who are not signed in. Their page introduces the site instead.
    #[serde(flatten)]
    community: Option<Community>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Community {
    this_week: Vec<Card>,
    this_month: Vec<Card>,
    popular: Vec<Card>,
    reviews: Vec<PostItem>,
}

/// Everything public that has an address of its own, from what changed last.
#[derive(Debug, Serialize)]
pub struct Sitemap {
    boards: Vec<BoardEntry>,
    trips: Vec<TripEntry>,
    posts: Vec<PostEntry>,
    profiles: Vec<ProfileEntry>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BoardEntry {
    key: String,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TripEntry {
    share_slug: String,
    updated_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PostEntry {
    id: String,
    board_key: String,
    updated_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileEntry {
    username: String,
    updated_at: Timestamp,
}

impl Trip {
    pub async fn home(&self, viewer_id: Option<&str>, today: NaiveDate) -> Result<Home> {
        let post_count = if viewer_id.is_some() { POSTS_FOR_USERS } else { POSTS_FOR_VISITORS };
        let community = if viewer_id.is_some() {
            Some(Community {
                this_week: self.trips_of_week(today).await?,
                this_month: self.trips_of_month(today).await?,
                popular: self.popular_trips().await?,
                reviews: self
                    .latest_posts(REVIEWS, PostFilter::of_kind(BoardKind::Review), viewer_id)
                    .await?,
            })
        } else {
            None
        };
        Ok(Home {
            recent: self.recent_trips().await?,
            posts: self.latest_posts(post_count, PostFilter::default(), viewer_id).await?,
            community,
        })
    }

    /// Lists what search engines may find. People who are banned are left out with their posts.
    pub async fn sitemap(&self) -> Result<Sitemap> {
        let boards = self.boards().await?.into_iter().map(|board| BoardEntry {
            key: board.key,
            created_at: board.created_at,
        });
        let trips = query_as!(
            TripEntry,
            r#"SELECT share_slug AS "share_slug!", updated_at FROM trip_trip WHERE is_public AND share_slug IS NOT NULL
               ORDER BY updated_at DESC, id LIMIT ?"#,
            SITEMAP_LIMIT
        );
        let posts = query_as!(
            PostEntry,
            "SELECT post.id, board.`key` AS board_key, post.updated_at FROM trip_post AS post
             JOIN trip_board AS board ON board.id = post.board_id JOIN trip_profile AS author ON author.user_id = post.author_id
             WHERE post.deleted_at IS NULL AND NOT author.banned ORDER BY post.updated_at DESC, post.id LIMIT ?",
            SITEMAP_LIMIT
        );
        let profiles = query_as!(
            ProfileEntry,
            r#"SELECT username AS "username!", updated_at FROM trip_profile WHERE username IS NOT NULL AND NOT banned
               ORDER BY updated_at DESC, user_id LIMIT ?"#,
            SITEMAP_LIMIT
        );
        Ok(Sitemap {
            boards: boards.collect(),
            trips: trips.fetch_all(self.database()).await?,
            posts: posts.fetch_all(self.database()).await?,
            profiles: profiles.fetch_all(self.database()).await?,
        })
    }
}
