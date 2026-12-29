use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{select, time::sleep};
use uuid::Uuid;

use super::{
    Automation, Cause, Occasion,
    run::{read_id, wants},
    waiting_for_rows,
};
use crate::{
    background::Background,
    error::Result,
    memo::{
        Memo,
        source::{Value, Values, values_of},
    },
};

/// How long changes are collected. Whoever takes back a change within this time has changed nothing.
const PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 3000 });
/// How many rows one automation runs for at once. More of them are the work of a program.
const MAX_ROWS: usize = 100;

/// Something that somebody has done to a row.
#[derive(Clone, Debug)]
pub struct Touch {
    pub source_id: String,
    pub page_id: String,
    /// Missing when a stranger has filled in a form.
    pub actor: Option<String>,
    pub is_new: bool,
    /// What the row had before, for every property that has changed.
    pub before: HashMap<Uuid, Option<Value>>,
}

/// Collects what happens to rows until automations look at it. What a server has not looked at when it breaks down is lost.
#[derive(Clone)]
pub struct Watch {
    background: Background,
    touched: Arc<Mutex<HashMap<String, HashMap<String, Touch>>>>,
}

impl Watch {
    pub fn new(background: Background) -> Self {
        Self {
            background,
            touched: Arc::default(),
        }
    }

    fn touched(&self) -> MutexGuard<'_, HashMap<String, HashMap<String, Touch>>> {
        self.touched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn note(&self, memo: &Memo, touches: &[Touch]) {
        for touch in touches {
            let source_id = touch.source_id.clone();
            let mut touched = self.touched();
            let rows = match touched.entry(source_id.clone()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let (watch, memo) = (self.clone(), memo.clone());
                    self.background.spawn("memo-watch", async move {
                        watch.wait().await;
                        let rows = watch.touched().remove(&source_id).unwrap_or_default();
                        if let Err(error) = memo.look_at(&source_id, rows).await {
                            tracing::error!(%error, source_id, "automations have missed something");
                        }
                    });
                    entry.insert(HashMap::new())
                }
            };
            match rows.entry(touch.page_id.clone()) {
                Entry::Occupied(mut entry) => entry.get_mut().go_on(touch),
                Entry::Vacant(entry) => drop(entry.insert(touch.clone())),
            }
        }
    }

    async fn wait(&self) {
        select! {
            () = sleep(PATIENCE) => {}
            // Nobody would do it later.
            _ = self.background.closed_at() => {}
        }
    }
}

impl Touch {
    /// Adds what has happened since. The row still began with what it had first.
    fn go_on(&mut self, later: &Self) {
        self.is_new |= later.is_new;
        self.actor.clone_from(&later.actor);
        for (id, value) in &later.before {
            self.before.entry(*id).or_insert_with(|| value.clone());
        }
    }

    /// The properties that are not what they were.
    fn changed(&self, now: Option<&Values>) -> Vec<Uuid> {
        let is_other = |(id, before): &(&Uuid, &Option<Value>)| now.and_then(|now| now.get(id)) != before.as_ref();
        self.before.iter().filter(is_other).map(|(id, _)| *id).collect()
    }
}

impl Memo {
    /// Runs the automations that have waited for what has happened to some rows of a source.
    async fn look_at(&self, source_id: &str, rows: HashMap<String, Touch>) -> Result<()> {
        let mut connection = self.database.acquire().await?;
        let automations = waiting_for_rows(&mut connection, source_id).await?;
        if automations.is_empty() {
            return Ok(());
        }
        let ids: Vec<_> = rows.keys().map(String::as_str).collect();
        let now = values_of(&mut connection, &ids).await?;
        drop(connection);
        let changed: HashMap<_, _> = rows.iter().map(|(id, touch)| (&**id, touch.changed(now.get(id)))).collect();
        for automation in automations {
            let wanted = rows
                .iter()
                .filter(|(id, touch)| wants(&automation.cause, touch.is_new, &changed[&***id]));
            let wanted: Vec<_> = wanted.map(|(id, _)| id.clone()).collect();
            // The others still do their work when one of them does not get through.
            if let Err(error) = self.run_for(&automation, source_id, wanted, &rows).await {
                tracing::error!(%error, automation_id = %automation.id, "an automation did not get through");
            }
        }
        Ok(())
    }

    async fn run_for(&self, automation: &Automation, source_id: &str, wanted: Vec<String>, rows: &HashMap<String, Touch>) -> Result<()> {
        let fitting = match self.fitting(automation, source_id, wanted).await {
            // What it asks for is gone, or whoever has written it may not see that anymore.
            Err(error) if error.is_lasting() => return self.stop(automation, error.describe()).await,
            fitting => fitting?,
        };
        for id in fitting.into_iter().take(MAX_ROWS) {
            let occasion = Occasion {
                actor: rows[&id].actor.clone(),
                row: read_id(&id),
                source_id: read_id(source_id),
            };
            if !self.run(automation, &occasion).await? {
                break;
            }
        }
        Ok(())
    }

    /// Those rows that fit what an automation asks for.
    async fn fitting(&self, automation: &Automation, source_id: &str, rows: Vec<String>) -> Result<Vec<String>> {
        let Cause::Rows { filter, .. } = &automation.cause.0 else {
            return Ok(Vec::new());
        };
        let Some(source_id) = read_id(source_id).filter(|_| !rows.is_empty()) else {
            return Ok(Vec::new());
        };
        let filters: Vec<_> = filter.iter().cloned().collect();
        let view_id = automation.view_id.as_deref().and_then(read_id);
        self.matching(&automation.created_by, source_id, &filters, view_id, Some(&rows))
            .await
    }
}
