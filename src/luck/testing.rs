//! A stand-in for the lottery, and results for tests.

use std::{
    collections::BTreeSet,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    extract::{OriginalUri, State},
    http::{HeaderMap, StatusCode},
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::watch, time::timeout};

use super::store::{self, LuckResult, NOT_STORED};
use crate::{ai::Keys, outbound::Outbound, services::Services, testing::TestServer};

const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub struct Lottery {
    published: Arc<Mutex<BTreeSet<i32>>>,
    fixed_answer: Arc<Mutex<Option<(StatusCode, String)>>>,
    requests: Arc<watch::Sender<Vec<(String, HeaderMap)>>>,
    is_held: Arc<watch::Sender<bool>>,
    port: u16,
}

impl Lottery {
    /// Starts without any result.
    pub async fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let lottery = Self {
            published: Arc::default(),
            fixed_answer: Arc::default(),
            requests: Arc::default(),
            is_held: Arc::default(),
            port: listener.local_addr().unwrap().port(),
        };
        let router = Router::new().fallback(answer).with_state(lottery.clone());
        tokio::spawn(axum::serve(listener, router).into_future());
        lottery
    }

    /// Where requests to other services have to go so that they arrive here.
    pub fn address(&self) -> url::Url {
        format!("http://127.0.0.1:{}", self.port).parse().unwrap()
    }

    pub fn outbound(&self) -> Outbound {
        Outbound::new(Some(self.address()))
    }

    pub fn publish(&self, episode: i32) {
        self.published.lock().unwrap().insert(episode);
    }

    /// Answers everything the same way from now on.
    pub fn answer_with(&self, status: u16, body: &str) {
        *self.fixed_answer.lock().unwrap() = Some((StatusCode::from_u16(status).unwrap(), body.to_owned()));
    }

    /// Lets requests wait for their answers.
    pub fn hold(&self) {
        self.is_held.send_replace(true);
    }

    pub fn release(&self) {
        self.is_held.send_replace(false);
    }

    pub fn last_request(&self) -> (String, HeaderMap) {
        self.requests.borrow().last().unwrap().clone()
    }

    /// The draws that were asked for, in this order.
    pub fn questions(&self) -> Vec<i32> {
        let requests = self.requests.borrow();
        requests.iter().map(|(address, _)| episode_of(address)).collect()
    }

    pub async fn wait_for_questions(&self, count: usize) {
        let mut requests = self.requests.subscribe();
        let arrived = requests.wait_for(|requests| requests.len() >= count);
        timeout(PATIENCE, arrived).await.expect("the questions arrive").unwrap();
    }
}

fn episode_of(address: &str) -> i32 {
    address.rsplit_once('=').unwrap().1.parse().unwrap()
}

async fn answer(State(lottery): State<Lottery>, OriginalUri(uri): OriginalUri, headers: HeaderMap) -> (StatusCode, String) {
    let address = uri.to_string();
    let episode = episode_of(&address);
    lottery.requests.send_modify(|requests| requests.push((address, headers)));
    lottery.is_held.subscribe().wait_for(|is_held| !is_held).await.unwrap();
    if let Some(answer) = lottery.fixed_answer.lock().unwrap().clone() {
        return answer;
    }
    let is_published = lottery.published.lock().unwrap().contains(&episode);
    let draws: Vec<_> = is_published.then(|| draw(episode)).into_iter().collect();
    (StatusCode::OK, json!({ "data": { "list": draws } }).to_string())
}

/// What an application gets from the hub, except that other services are somewhere else.
pub fn services(server: &TestServer, outbound: Outbound) -> Services {
    Services {
        database: server.database.clone(),
        background: server.state.background.clone(),
        outbound,
        logs: server.state.logs.clone(),
        ai_keys: Keys::new(server.database.clone(), None),
    }
}

pub async fn store_results(server: &TestServer, episodes: impl IntoIterator<Item = i32>) {
    for episode in episodes {
        store::save(&server.database, &result(episode)).await.unwrap();
    }
}

/// A draw as the lottery describes it.
pub fn draw(episode: i32) -> Value {
    json!({
        "ltEpsd": episode, "ltRflYmd": "20260207",
        "tm1WnNo": 1, "tm2WnNo": 7, "tm3WnNo": 9, "tm4WnNo": 17, "tm5WnNo": 27, "tm6WnNo": 38, "bnsWnNo": 31,
        "rnk1WnNope": 24, "rnk1WnAmt": 1_102_298_407, "rnk1SumWnAmt": 26_455_161_768_i64,
        "rnk2WnNope": 153, "rnk2WnAmt": 28_818_259, "rnk2SumWnAmt": 4_409_193_627_i64,
        "rnk3WnNope": 4649, "rnk3WnAmt": 948_418, "rnk3SumWnAmt": 4_409_195_282_i64,
        "rnk4WnNope": 211_663, "rnk4WnAmt": 50_000, "rnk4SumWnAmt": 10_583_150_000_i64,
        "rnk5WnNope": 3_139_766, "rnk5WnAmt": 5000, "rnk5SumWnAmt": 15_698_830_000_i64,
        "wholEpsdSumNtslAmt": 123_111_058_000_i64, "rlvtEpsdSumNtslAmt": 123_111_058_000_i64,
        "winType0": 0, "winType1": 20, "winType2": 2, "winType3": 2, "sumWnNope": 3_356_255, "gmSqNo": 1,
    })
}

/// The same draw as this server stores it.
pub fn result(episode: i32) -> LuckResult {
    LuckResult {
        id: NOT_STORED,
        episode_id: episode,
        num1: 1,
        num2: 7,
        num3: 9,
        num4: 17,
        num5: 27,
        num6: 38,
        bonus_num: 31,
        draw_date: "20260207".to_owned(),
        rank1_winners: 24,
        rank1_prize: 1_102_298_407,
        rank1_total_prize: 26_455_161_768,
        rank2_winners: 153,
        rank2_prize: 28_818_259,
        rank2_total_prize: 4_409_193_627,
        rank3_winners: 4649,
        rank3_prize: 948_418,
        rank3_total_prize: 4_409_195_282,
        rank4_winners: 211_663,
        rank4_prize: 50_000,
        rank4_total_prize: 10_583_150_000,
        rank5_winners: 3_139_766,
        rank5_prize: 5000,
        rank5_total_prize: 15_698_830_000,
        total_sales: 123_111_058_000,
        related_sales: 123_111_058_000,
        win_type0: Some(0),
        win_type1: Some(20),
        win_type2: Some(2),
        win_type3: Some(2),
        total_winners: Some(3_356_255),
        game_seq_no: Some(1),
    }
}
