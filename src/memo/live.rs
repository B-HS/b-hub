//! Tells the devices of a user at once what others have changed. Nothing here is stored: a device that was away asks for the changes.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_stream::stream;
use base64::{Engine, prelude::BASE64_STANDARD};
use futures_util::Stream;
use garde::Validate;
use serde::{Deserialize, Serialize};
use tokio::{
    select,
    sync::mpsc::{Receiver, Sender, channel},
    time::interval,
};
use uuid::Uuid;

use super::{Memo, courier::Courier, page::Page};
use crate::error::Result;

/// How many devices and tabs of one user may listen. The one that has listened for longest makes room.
const MAX_LISTENERS: usize = 20;
/// A device that is so far behind gets nothing anymore. It comes back and asks for the changes.
const MAX_WAITING: usize = 64;
/// What a place in a text takes, as Yjs writes it.
const MAX_STATE_BYTES: usize = 4096;
/// How often it is checked whether the user is still signed in.
const RECHECK: Duration = Duration::from_mins(5);

/// Everybody who listens now.
#[derive(Clone, Default)]
pub struct Live {
    /// Hears of the same changes. Missing only in tests.
    courier: Option<Courier>,
    listeners: Arc<Mutex<HashMap<String, Vec<Listener>>>>,
    count: Arc<AtomicU64>,
}

struct Listener {
    number: u64,
    /// The pages that are open there. Only for these it gets the text and who else is there.
    pages: HashSet<Uuid>,
    client_id: Option<Uuid>,
    sender: Sender<LiveEvent>,
}

/// Ends the listening when a device is gone.
struct Listening {
    live: Live,
    user_id: String,
    number: u64,
    receiver: Receiver<LiveEvent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum LiveEvent {
    /// The number of the last change in the space.
    Changed {
        seq: u64,
    },
    /// Something that was written on a page, as [`super::NewUpdate`] has it.
    Document {
        page_id: Uuid,
        revision: u32,
        update: String,
    },
    Presence(Presence),
    /// Something that the user has to know of has come, or somebody has looked at it on another device.
    Notified {
        #[serde(skip_serializing_if = "Option::is_none")]
        notification_id: Option<u64>,
    },
    /// The hub ends the connection.
    Bye {},
}

/// How many others were told of something. Whoever is alone does not have to say more.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heard {
    heard_by: usize,
}

/// Where somebody is in a text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Presence {
    /// Every tab makes up a name for itself.
    client_id: Uuid,
    page_id: Uuid,
    /// The place as the editor writes it, in base64. Without one, nobody is there anymore.
    #[garde(inner(length(bytes, max = MAX_STATE_BYTES)))]
    state: Option<String>,
}

impl LiveEvent {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Changed { .. } => "changed",
            Self::Document { .. } => "document",
            Self::Presence(_) => "presence",
            Self::Notified { .. } => "notification",
            Self::Bye {} => "bye",
        }
    }

    fn is_for(&self, listener: &Listener) -> bool {
        match self {
            Self::Changed { .. } | Self::Notified { .. } | Self::Bye {} => true,
            Self::Document { page_id, .. } => listener.pages.contains(page_id),
            Self::Presence(presence) => listener.pages.contains(&presence.page_id) && listener.client_id != Some(presence.client_id),
        }
    }
}

impl Live {
    pub fn new(courier: Courier) -> Self {
        Self {
            courier: Some(courier),
            ..Self::default()
        }
    }

    fn listeners(&self) -> MutexGuard<'_, HashMap<String, Vec<Listener>>> {
        self.listeners.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn listen(&self, user_id: &str, pages: HashSet<Uuid>, client_id: Option<Uuid>) -> Listening {
        let (sender, receiver) = channel(MAX_WAITING);
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        let mut listeners = self.listeners();
        let of_user = listeners.entry(user_id.to_owned()).or_default();
        if of_user.len() >= MAX_LISTENERS {
            of_user.remove(0);
        }
        of_user.push(Listener {
            number,
            pages,
            client_id,
            sender,
        });
        Listening {
            live: self.clone(),
            user_id: user_id.to_owned(),
            number,
            receiver,
        }
    }

    /// Tells everybody whom something concerns, and returns how many that are. Nobody waits for a device that does not listen anymore.
    fn send(&self, user_id: &str, event: &LiveEvent) -> usize {
        let mut count = 0;
        if let Some(of_user) = self.listeners().get_mut(user_id) {
            of_user.retain(|listener| {
                if !event.is_for(listener) {
                    return true;
                }
                let is_there = listener.sender.try_send(event.clone()).is_ok();
                count += usize::from(is_there);
                is_there
            });
        }
        count
    }

    pub fn changed(&self, user_id: &str, seq: u64) {
        self.send(user_id, &LiveEvent::Changed { seq });
        if let Some(courier) = &self.courier {
            courier.call(user_id);
        }
    }

    pub fn notified(&self, user_id: &str, notification_id: Option<u64>) {
        self.send(user_id, &LiveEvent::Notified { notification_id });
    }

    pub fn written(&self, user_id: &str, page_id: Uuid, revision: u32, update: &[u8]) {
        let is_open = |listener: &Listener| listener.pages.contains(&page_id);
        // Mostly nobody else has the page open.
        if self.listeners().get(user_id).is_some_and(|of_user| of_user.iter().any(is_open)) {
            let update = BASE64_STANDARD.encode(update);
            self.send(user_id, &LiveEvent::Document { page_id, revision, update });
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        let mut listeners = self.live.listeners();
        if let Some(of_user) = listeners.get_mut(&self.user_id) {
            of_user.retain(|listener| listener.number != self.number);
            if of_user.is_empty() {
                listeners.remove(&self.user_id);
            }
        }
    }
}

impl Memo {
    /// Everything that happens from now on, beginning with the number of the last change. It ends when the server does, when the user is
    /// not signed in anymore, and when the device cannot keep up.
    pub async fn events<F, W>(
        &self,
        user_id: &str,
        pages: HashSet<Uuid>,
        client_id: Option<Uuid>,
        is_signed_in: F,
    ) -> Result<impl Stream<Item = LiveEvent> + Send + use<F, W>>
    where
        F: Fn() -> W + Send + 'static,
        W: Future<Output = bool> + Send,
    {
        // What changes in between arrives twice rather than not at all.
        let mut listening = self.live.listen(user_id, pages, client_id);
        let seq = self.space(user_id).await?.seq;
        let background = self.background.clone();
        Ok(stream! {
            yield LiveEvent::Changed { seq };
            let mut recheck = interval(RECHECK);
            recheck.tick().await;
            loop {
                select! {
                    event = listening.receiver.recv() => match event {
                        Some(event) => yield event,
                        None => break,
                    },
                    _ = recheck.tick() => if !is_signed_in().await { break },
                    _ = background.closed_at() => break,
                }
            }
            yield LiveEvent::Bye {};
        })
    }

    /// Shows the other devices where somebody is. Clients repeat it, because those that open the page later do not know of it.
    pub async fn show_presence(&self, user_id: &str, presence: Presence) -> Result<Heard> {
        let space = self.space(user_id).await?;
        let mut connection = self.database.acquire().await?;
        Page::find(&mut connection, &space.id, &presence.page_id.to_string()).await?;
        let heard_by = self.live.send(user_id, &LiveEvent::Presence(presence));
        Ok(Heard { heard_by })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn keeps_nobody_who_does_not_listen() {
        let live = Live::default();
        let mut slow = live.listen("user", HashSet::new(), None);
        for seq in 0..=MAX_WAITING as u64 {
            live.changed("user", seq);
        }
        assert!(live.listeners()["user"].is_empty());
        for seq in 0..MAX_WAITING as u64 {
            assert_eq!(slow.receiver.recv().await, Some(LiveEvent::Changed { seq }));
        }
        assert_eq!(slow.receiver.recv().await, None);

        let mut first = live.listen("user", HashSet::new(), None);
        let others: Vec<_> = (0..MAX_LISTENERS).map(|_| live.listen("user", HashSet::new(), None)).collect();
        assert_eq!(first.receiver.recv().await, None, "makes room");
        live.changed("somebody else", 1);
        drop(others);
    }
}
