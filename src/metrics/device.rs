use std::collections::HashMap;

use chrono::TimeDelta;
use futures_util::{TryStreamExt, future::try_join_all};
use mongodb::bson::{Bson, DateTime, Document, doc};
use serde::{Deserialize, Serialize};

use super::{
    Metrics, MetricsToken,
    log::{Report, from_bson_date, to_bson_date},
};
use crate::time::Timestamp;

const DEFAULT_INTERVAL_SECONDS: i32 = 60;
const MISSED_REPORTS_UNTIL_OFFLINE: i32 = 3;
const MIN_SILENCE_UNTIL_OFFLINE: TimeDelta = TimeDelta::minutes(5);

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDocument {
    device_id: String,
    token_id: i32,
    token_alias: String,
    hostname: Option<String>,
    os: Option<String>,
    arch: Option<String>,
    agent_version: Option<String>,
    interval_sec: Option<i32>,
    first_seen_at: DateTime,
    last_seen_at: DateTime,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    device_id: String,
    token_id: i32,
    token_alias: String,
    hostname: Option<String>,
    os: Option<String>,
    arch: Option<String>,
    agent_version: Option<String>,
    interval_sec: Option<i32>,
    first_seen_at: Timestamp,
    last_seen_at: Timestamp,
    online: bool,
}

impl Device {
    fn from_document(document: DeviceDocument, now: Timestamp) -> Self {
        let last_seen_at = from_bson_date(document.last_seen_at);
        let interval = document.interval_sec.unwrap_or(DEFAULT_INTERVAL_SECONDS);
        let tolerated_silence = TimeDelta::seconds(i64::from(interval) * i64::from(MISSED_REPORTS_UNTIL_OFFLINE));
        Self {
            online: now - last_seen_at < tolerated_silence.max(MIN_SILENCE_UNTIL_OFFLINE),
            first_seen_at: from_bson_date(document.first_seen_at),
            last_seen_at,
            device_id: document.device_id,
            token_id: document.token_id,
            token_alias: document.token_alias,
            hostname: document.hostname,
            os: document.os,
            arch: document.arch,
            agent_version: document.agent_version,
            interval_sec: document.interval_sec,
        }
    }
}

impl Metrics {
    pub async fn devices(&self) -> mongodb::error::Result<Vec<Device>> {
        let now = Timestamp::now();
        let documents: Vec<DeviceDocument> = self
            .devices
            .find(doc! {})
            .sort(doc! { "lastSeenAt": -1 })
            .await?
            .try_collect()
            .await?;
        Ok(documents.into_iter().map(|document| Device::from_document(document, now)).collect())
    }

    pub async fn has_device(&self, device_id: &str) -> mongodb::error::Result<bool> {
        Ok(self.devices.count_documents(doc! { "deviceId": device_id }).limit(1).await? > 0)
    }

    /// Updates what is known about the devices that sent the reports. Details a report leaves out are kept.
    pub(super) async fn update_devices(&self, token: &MetricsToken, reports: &[Report], seen_at: Timestamp) -> mongodb::error::Result<()> {
        let latest: HashMap<_, _> = reports.iter().map(|report| (report.device_id.as_str(), report)).collect();
        let updates = latest.into_iter().map(|(device_id, report)| {
            self.devices
                .update_one(doc! { "deviceId": device_id }, device_update(token, report, seen_at))
                .upsert(true)
                .into_future()
        });
        try_join_all(updates).await?;
        Ok(())
    }
}

fn device_update(token: &MetricsToken, report: &Report, seen_at: Timestamp) -> Document {
    let seen_at = to_bson_date(seen_at);
    let mut changes = doc! { "tokenId": token.id, "tokenAlias": &token.alias, "lastSeenAt": seen_at };
    let mut initial = doc! { "deviceId": &report.device_id, "firstSeenAt": seen_at };
    let details = [
        ("hostname", report.hostname.clone().map(Bson::from)),
        ("os", report.os.clone().map(Bson::from)),
        ("arch", report.arch.clone().map(Bson::from)),
        ("agentVersion", report.agent_version.clone().map(Bson::from)),
        ("intervalSec", report.interval_seconds.map(Bson::from)),
    ];
    for (name, value) in details {
        match value {
            Some(value) => changes.insert(name, value),
            None => initial.insert(name, Bson::Null),
        };
    }
    doc! { "$set": changes, "$setOnInsert": initial }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(interval_sec: Option<i32>, silence: TimeDelta) -> Device {
        let now = Timestamp::now();
        let seen_at = to_bson_date(now - silence);
        let document = DeviceDocument {
            device_id: "a".to_owned(),
            token_id: 1,
            token_alias: "t".to_owned(),
            hostname: None,
            os: None,
            arch: None,
            agent_version: None,
            interval_sec,
            first_seen_at: seen_at,
            last_seen_at: seen_at,
        };
        Device::from_document(document, now)
    }

    #[test]
    fn goes_offline_after_missing_reports() {
        assert!(device(None, TimeDelta::minutes(4)).online);
        assert!(!device(None, TimeDelta::minutes(5)).online);
        assert!(device(Some(600), TimeDelta::minutes(29)).online);
        assert!(!device(Some(600), TimeDelta::minutes(30)).online);
    }
}
