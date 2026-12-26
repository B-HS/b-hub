use std::sync::atomic::{AtomicI32, Ordering};

use tokio::{sync::oneshot, time::timeout};

use super::*;
use crate::{
    error::error_number,
    rbms::{
        browse::testing::{impatient, seed_crowd},
        error::{Code, RbmsError},
        testing::GameServer,
    },
};

const QUERY_INTERRUPTED: u16 = 3024;

#[tokio::test]
async fn stays_as_it_was_when_nothing_new_can_be_read() {
    let (kept, background) = (Arc::<Kept<i32>>::default(), Background::default());
    let fail = async || {
        kept.get(&background, async { Err(RbmsError::internal("the database is slow")) })
            .await
    };
    let read = async |value| *kept.get(&background, async move { Ok(value) }).await.unwrap();
    // The log is told what has happened, although others could have waited for the same.
    let error = fail().await.unwrap_err();
    assert_eq!(error.code(), Code::InternalError);
    assert!(format!("{error:?}").contains("the database is slow"));
    assert_eq!(read(1).await, 1);
    assert_eq!(read(2).await, 1);
    kept.current.invalidate(&()).await;
    assert_eq!(*fail().await.unwrap(), 1);
    // The next minute begins, so that not everybody tries again.
    assert_eq!(read(2).await, 1);
    kept.current.invalidate(&()).await;
    assert_eq!(read(2).await, 2);
}

#[tokio::test]
async fn reads_once_and_to_the_end() {
    let (kept, background) = (Arc::<Kept<i32>>::default(), Background::default());
    let reads = Arc::new(AtomicI32::new(0));
    let (begin, begun) = oneshot::channel();
    let (finish, finished) = oneshot::channel::<()>();
    let slow = {
        let reads = reads.clone();
        async move {
            begin.send(()).unwrap();
            finished.await.unwrap();
            Ok(reads.fetch_add(1, Ordering::SeqCst))
        }
    };
    // The first visitor leaves while the second one waits.
    let first = async { timeout(Duration::from_millis(50), kept.get(&background, slow)).await.is_err() };
    let second = async {
        begun.await.unwrap();
        kept.get(&background, async { panic!("somebody reads this already") }).await
    };
    let finish = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        finish.send(()).unwrap();
    };
    let (is_gone, second, ()) = tokio::join!(first, second, finish);
    assert!(is_gone);
    assert_eq!((*second.unwrap(), reads.load(Ordering::SeqCst)), (0, 1));
}

#[tokio::test]
async fn has_more_time_than_other_queries() {
    let server = GameServer::start("rbms_browse_patience").await;
    seed_crowd(server.database()).await;
    let database = impatient(&server).await;
    let hurried = SELECT_PLAYERS.replace(patiently!(), "");
    let hurried = sqlx::query(sqlx::AssertSqlSafe(hurried))
        .bind(FIRST_CLEAR.id())
        .bind(FIRST_CLEAR.id());
    let error = hurried.fetch_all(&database).await.unwrap_err();
    assert_eq!(error_number(&error), Some(QUERY_INTERRUPTED));
    let players = count_everybody(&database).await.unwrap();
    assert_eq!(
        players
            .iter()
            .filter(|player| player.plays == 1000 && player.cleared == 1000)
            .count(),
        20
    );
    database.close().await;
    server.stop().await;
}
