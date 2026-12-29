use std::{collections::HashSet, convert::Infallible, time::Duration};

use axum::{
    extract::State,
    http::{HeaderMap, HeaderName},
    response::{
        IntoResponse,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::StreamExt;
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    auth::Auth,
    error::Result,
    extract::{CurrentUser, Reason, ValidJson, ValidQuery},
    memo::{Heard, Memo, Presence},
    response::Success,
};

/// Keeps the reverse proxy from holding back what happens.
const UNBUFFERED: (HeaderName, &str) = (HeaderName::from_static("x-accel-buffering"), "no");
/// How often something is sent when nothing happens. Proxies end a connection that is silent for a minute.
const KEEP_ALIVE: Duration = Duration::from_secs(20);
const MAX_OPEN_PAGES: usize = 20;

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct EventQuery {
    /// The pages that are open there, with commas between them.
    #[garde(custom(are_pages))]
    #[serde(default)]
    pages: String,
    /// The name of the tab in [`Presence`], which does not hear of itself.
    #[garde(skip)]
    client_id: Option<Uuid>,
}

impl EventQuery {
    fn pages(&self) -> Option<HashSet<Uuid>> {
        let pages = self.pages.split(',').filter(|id| !id.is_empty());
        pages.map(|id| Uuid::parse_str(id).ok()).collect()
    }
}

fn are_pages(pages: &str, (): &()) -> garde::Result {
    let query = EventQuery {
        pages: pages.to_owned(),
        client_id: None,
    };
    match query.pages() {
        None => Err(Reason::InvalidFormat.into()),
        Some(pages) if pages.len() > MAX_OPEN_PAGES => Err(Reason::TooLong.with_limit(MAX_OPEN_PAGES)),
        Some(_) => Ok(()),
    }
}

/// Tells what others change, for as long as the client listens.
pub async fn events(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    State(auth): State<Auth>,
    ValidQuery(query): ValidQuery<EventQuery>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let is_signed_in = move || {
        let (auth, headers) = (auth.clone(), headers.clone());
        // A database that does not answer signs nobody out.
        async move { !matches!(auth.session(&headers).await, Ok(None)) }
    };
    let pages = query.pages().unwrap_or_default();
    let events = memo.events(&user.id, pages, query.client_id, is_signed_in).await?;
    let events = events.map(|event| Event::default().event(event.name()).json_data(event).map(Ok::<_, Infallible>));
    let events = events.filter_map(|event| std::future::ready(event.ok()));
    Ok(([UNBUFFERED], Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE))))
}

pub async fn show_presence(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(presence): ValidJson<Presence>,
) -> Result<Success<Heard>> {
    memo.show_presence(&user.id, presence).await.map(Success)
}

#[cfg(test)]
mod tests {
    use futures_util::{FutureExt, Stream};
    use serde_json::{Value, json};
    use tokio::time::timeout;

    use super::*;
    use crate::{
        memo::LiveEvent,
        routes::memo::tests::{create, post, start},
    };

    /// The user whose requests the tests send.
    const USER_ID: &str = "compare-user-normal";

    async fn next(events: &mut (impl Stream<Item = LiveEvent> + Unpin)) -> Value {
        let event = timeout(Duration::from_secs(5), events.next()).await.unwrap().unwrap();
        json!([event.name(), event])
    }

    #[tokio::test]
    async fn tells_other_devices_at_once() {
        let server = start("memo_live").await;
        let page = create(&server, json!({ "title": "장보기" })).await;
        let page_id = Uuid::parse_str(&page).unwrap();
        let memo = &server.state.memo;
        let (phone, laptop) = (Uuid::new_v4(), Uuid::new_v4());
        let listen = async |pages: &[Uuid], client: Uuid| {
            let pages = pages.iter().copied().collect();
            Box::pin(memo.events(USER_ID, pages, Some(client), || async { true }).await.unwrap())
        };
        let mut on_page = listen(&[page_id], phone).await;
        let mut elsewhere = listen(&[], laptop).await;
        let first = next(&mut on_page).await;
        assert_eq!(first[0], "changed");
        assert_eq!(next(&mut elsewhere).await, first);

        let request = json!({ "markdown": "우유" });
        let written = post(&server, &format!("/pages/{page}/blocks"), request).await;
        let document = next(&mut on_page).await;
        assert_eq!(
            (&document[0], &document[1]["pageId"], &document[1]["revision"]),
            (&json!("document"), &json!(page), &json!(1))
        );
        assert_eq!(document[1]["schemaVersion"], 2);
        assert_ne!(document[1]["update"], "");
        let changed = json!(["changed", { "seq": written["seq"] }]);
        assert_eq!(next(&mut on_page).await, changed);
        assert_eq!(next(&mut elsewhere).await, changed, "the text only goes where the page is open");
        // The beginning of the text follows.
        assert!(next(&mut elsewhere).await[1]["seq"].as_u64() > written["seq"].as_u64());
        next(&mut on_page).await;

        for client in [phone, laptop] {
            let presence = json!({ "clientId": client, "pageId": page, "state": "AAAA" });
            let heard = post(&server, "/presence", presence).await;
            assert_eq!(heard["heardBy"], usize::from(client == laptop));
        }
        let presence = json!(["presence", { "userId": "compare-user-normal", "clientId": laptop, "pageId": page, "state": "AAAA" }]);
        assert_eq!(next(&mut on_page).await, presence, "nobody hears of themselves");
        assert_eq!(elsewhere.next().now_or_never(), None);

        server.state.background.close();
        assert_eq!(next(&mut on_page).await, json!(["bye", {}]));
        assert_eq!(on_page.next().await, None);
        drop(elsewhere);
        drop(on_page);
        let presence = json!({ "clientId": phone, "pageId": page, "state": null });
        assert_eq!(post(&server, "/presence", presence).await["heardBy"], 0);
        server.stop().await;
    }
}
