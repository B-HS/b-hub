//! Lets closed applications look at the reminders again after somebody has changed one elsewhere, because they have set their own alarms.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use tokio::{
    select,
    time::{Instant, sleep},
};

use super::Memo;
use crate::background::{Background, lock};

/// Whoever sets a date often changes it again.
const PATIENCE: Duration = Duration::from_secs(30);
/// Apple wants two or three of these in an hour at most. What would ring in the meantime comes from the hub, which knows better.
const PAUSE: Duration = Duration::from_mins(20);

#[derive(Clone)]
pub struct Nudges {
    background: Background,
    known: Arc<Mutex<HashMap<String, Nudge>>>,
}

#[derive(Default)]
struct Nudge {
    /// The last change that the applications do not know yet, if there is one.
    waiting: Option<u64>,
    last: Option<Instant>,
}

impl Nudges {
    pub fn new(background: Background) -> Self {
        Self {
            background,
            known: Arc::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, Nudge>> {
        lock(&self.known)
    }

    /// Notes a change. Returns how long to wait, unless somebody waits already.
    fn add(&self, user_id: &str, seq: u64, now: Instant) -> Option<Duration> {
        let mut known = self.known();
        known.retain(|_, nudge| nudge.waiting.is_some() || nudge.last.is_some_and(|last| now < last + PAUSE));
        let nudge = known.entry(user_id.to_owned()).or_default();
        let is_first = nudge.waiting.is_none();
        nudge.waiting = nudge.waiting.max(Some(seq));
        let pause = nudge
            .last
            .map_or(Duration::ZERO, |last| (last + PAUSE).saturating_duration_since(now));
        is_first.then(|| pause.max(PATIENCE))
    }

    fn take(&self, user_id: &str, now: Instant) -> Option<u64> {
        let mut known = self.known();
        let nudge = known.get_mut(user_id)?;
        nudge.last = Some(now);
        nudge.waiting.take()
    }
}

impl Memo {
    /// Tells the applications of a user that a reminder is not as it was. They hear of several at once.
    pub(super) fn nudge(&self, user_id: &str, seq: u64) {
        if self.app_sender.is_none() {
            return;
        }
        let Some(wait) = self.nudges.add(user_id, seq, Instant::now()) else {
            return;
        };
        let (memo, user_id) = (self.clone(), user_id.to_owned());
        self.background.spawn("memo-nudge", async move {
            select! {
                () = sleep(wait) => {}
                // Nobody would do it later.
                _ = memo.nudges.background.closed_at() => {}
            }
            memo.nudge_now(&user_id).await;
        });
    }

    /// Does it without waiting any longer.
    pub async fn nudge_now(&self, user_id: &str) {
        let Some(seq) = self.nudges.take(user_id, Instant::now()) else {
            return;
        };
        if let Err(error) = self.wake_devices(user_id, seq).await {
            tracing::warn!(%error, "applications were not told of a change");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn waits_for_more() {
        let nudges = Nudges::new(Background::default());
        let start = Instant::now();
        assert_eq!(nudges.add("one", 5, start), Some(PATIENCE));
        assert_eq!(nudges.add("one", 7, start), None);
        assert_eq!(nudges.add("one", 6, start), None);
        assert_eq!(nudges.add("two", 1, start), Some(PATIENCE));
        assert_eq!(nudges.take("one", start), Some(7));
        assert_eq!(nudges.take("one", start), None);

        let soon = start + Duration::from_mins(5);
        assert_eq!(nudges.add("one", 8, soon), Some(Duration::from_mins(15)));
        assert_eq!(nudges.take("one", soon), Some(8));
        assert_eq!(nudges.add("two", 2, start + Duration::from_hours(1)), None);
        assert_eq!(nudges.known().len(), 1);
    }
}
