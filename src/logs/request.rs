use std::{
    mem,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use serde::Serialize;
use sqlx::{FromRow, QueryBuilder};

use super::{Logs, event::HOUR};
use crate::time::Timestamp;

/// How long requests wait for others, so that all of them are stored at once.
const DELAY: Duration = Duration::from_secs(1);
const MAX_WAITING: usize = 200;

/// A request to the API that was answered.
#[derive(Clone, Debug)]
pub struct NewRequest {
    /// The part of the server that answered.
    pub service: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub user_id: Option<String>,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    pub duration_ms: i32,
    pub error_code: Option<&'static str>,
    pub created_at: Timestamp,
}

/// Requests that are not stored yet.
#[derive(Default)]
pub struct WaitingRequests(Mutex<Vec<NewRequest>>);

/// What there is to do after a request has joined the others.
#[derive(Debug)]
enum Joined {
    /// It is the first one, so somebody has to come back for it later.
    First,
    Waiting,
    /// There are enough of them now.
    Complete(Vec<NewRequest>),
}

impl WaitingRequests {
    fn join(&self, request: NewRequest) -> Joined {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.push(request);
        match waiting.len() {
            1 => Joined::First,
            MAX_WAITING => Joined::Complete(mem::take(&mut waiting)),
            _ => Joined::Waiting,
        }
    }

    fn take(&self) -> Vec<NewRequest> {
        mem::take(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HourlyRequests {
    hour: String,
    count: i64,
    error_count: i64,
}

impl Logs {
    /// Records a request without delaying its response. A task that never ends would keep the server from stopping, so there is
    /// only one while requests are waiting.
    pub fn record_request(&self, request: NewRequest) {
        let logs = self.clone();
        match self.requests.join(request) {
            Joined::First => self.background.write("requests", async move {
                tokio::time::sleep(DELAY).await;
                logs.store_requests(logs.requests.take()).await
            }),
            Joined::Complete(requests) => self
                .background
                .write("requests", async move { logs.store_requests(requests).await }),
            Joined::Waiting => {}
        }
    }

    async fn store_requests(&self, requests: Vec<NewRequest>) -> sqlx::Result<()> {
        if requests.is_empty() {
            return Ok(());
        }
        let mut query = QueryBuilder::new(
            "INSERT INTO api_request_log (service, method, path, status_code, user_id, ip, user_agent, duration_ms, \
             error_code, created_at) ",
        );
        query.push_values(requests, |mut row, request| {
            row.push_bind(request.service)
                .push_bind(request.method)
                .push_bind(request.path)
                .push_bind(request.status)
                .push_bind(request.user_id)
                .push_bind(request.ip)
                .push_bind(request.user_agent)
                .push_bind(request.duration_ms)
                .push_bind(request.error_code)
                .push_bind(request.created_at);
        });
        // The number of rows differs each time. Remembering all of these statements would push out the others.
        query.build().persistent(false).execute(&self.database).await?;
        Ok(())
    }

    /// Counts the requests of the current hour and the 23 hours before it. Hours without any are left out.
    pub async fn requests_by_hour(&self) -> sqlx::Result<Vec<HourlyRequests>> {
        let mut query = QueryBuilder::new("SELECT ");
        query.push(HOUR).push(
            " AS hour, COUNT(*) AS count, CAST(SUM(status_code >= 400) AS SIGNED) AS error_count FROM api_request_log \
             WHERE created_at >= DATE_FORMAT(NOW() - INTERVAL 23 HOUR, '%Y-%m-%d %H:00:00') GROUP BY hour ORDER BY hour",
        );
        query.build_query_as().fetch_all(&self.database).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(path: &str) -> NewRequest {
        NewRequest {
            service: "b-hub-api".to_owned(),
            method: "GET".to_owned(),
            path: path.to_owned(),
            status: 200,
            user_id: None,
            ip: None,
            user_agent: None,
            duration_ms: 1,
            error_code: None,
            created_at: Timestamp::now(),
        }
    }

    #[test]
    fn stores_requests_together() {
        let waiting = WaitingRequests::default();
        assert!(matches!(waiting.join(request("0")), Joined::First));
        for index in 1..MAX_WAITING - 1 {
            assert!(matches!(waiting.join(request(&index.to_string())), Joined::Waiting), "{index}");
        }
        let Joined::Complete(requests) = waiting.join(request("last")) else {
            panic!("that is enough");
        };
        assert_eq!(requests.len(), MAX_WAITING);
        assert_eq!((requests[0].path.as_str(), requests[MAX_WAITING - 1].path.as_str()), ("0", "last"));
        assert!(waiting.take().is_empty(), "nothing is stored twice");
        assert!(matches!(waiting.join(request("next")), Joined::First));
        assert_eq!(waiting.take().len(), 1);
    }
}
