use std::collections::BTreeMap;

use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlConnection;

use super::{Metrics, MetricsToken, log::Report};
use crate::time::Timestamp;

const DEFAULT_INTERVAL_SECONDS: i32 = 60;
const MISSED_REPORTS_UNTIL_OFFLINE: i32 = 3;
const MIN_SILENCE_UNTIL_OFFLINE: TimeDelta = TimeDelta::minutes(5);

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

/// Whether a device that reports this often is still expected to be running.
fn is_online(interval_sec: Option<i32>, silence: TimeDelta) -> bool {
    let interval = interval_sec.unwrap_or(DEFAULT_INTERVAL_SECONDS);
    let tolerated = TimeDelta::seconds(i64::from(interval) * i64::from(MISSED_REPORTS_UNTIL_OFFLINE));
    silence < tolerated.max(MIN_SILENCE_UNTIL_OFFLINE)
}

impl Metrics {
    pub async fn devices(&self) -> sqlx::Result<Vec<Device>> {
        let now = Timestamp::now();
        let devices = sqlx::query!(
            "SELECT device_id, token_id, token_alias, hostname, os, arch, agent_version, interval_sec, first_seen_at, last_seen_at
             FROM metrics_device ORDER BY last_seen_at DESC, device_id"
        )
        .fetch_all(&self.database)
        .await?;
        let devices = devices.into_iter().map(|device| Device {
            online: is_online(device.interval_sec, now - device.last_seen_at),
            device_id: device.device_id,
            token_id: device.token_id,
            token_alias: device.token_alias,
            hostname: device.hostname,
            os: device.os,
            arch: device.arch,
            agent_version: device.agent_version,
            interval_sec: device.interval_sec,
            first_seen_at: device.first_seen_at,
            last_seen_at: device.last_seen_at,
        });
        Ok(devices.collect())
    }

    pub async fn has_device(&self, device_id: &str) -> sqlx::Result<bool> {
        let found = sqlx::query_scalar!("SELECT EXISTS (SELECT 1 FROM metrics_device WHERE device_id = ?)", device_id)
            .fetch_one(&self.database)
            .await?;
        Ok(found != 0)
    }
}

/// Updates what is known about the devices that sent the reports. Details a report leaves out are kept.
pub(super) async fn update_devices(
    connection: &mut MySqlConnection,
    token: &MetricsToken,
    reports: &[Report],
    seen_at: Timestamp,
) -> sqlx::Result<()> {
    // The order is always the same, so that two batches with the same devices never wait for each other.
    let latest: BTreeMap<_, _> = reports.iter().map(|report| (report.device_id.as_str(), report)).collect();
    for report in latest.into_values() {
        sqlx::query!(
            "INSERT INTO metrics_device
                (device_id, token_id, token_alias, hostname, os, arch, agent_version, interval_sec, first_seen_at, last_seen_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE
                token_id = new.token_id,
                token_alias = new.token_alias,
                hostname = COALESCE(new.hostname, metrics_device.hostname),
                os = COALESCE(new.os, metrics_device.os),
                arch = COALESCE(new.arch, metrics_device.arch),
                agent_version = COALESCE(new.agent_version, metrics_device.agent_version),
                interval_sec = COALESCE(new.interval_sec, metrics_device.interval_sec),
                last_seen_at = new.last_seen_at",
            report.device_id,
            token.id,
            token.alias,
            report.hostname,
            report.os,
            report.arch,
            report.agent_version,
            report.interval_seconds,
            seen_at,
            seen_at
        )
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_offline_after_missing_reports() {
        assert!(is_online(None, TimeDelta::minutes(4)));
        assert!(!is_online(None, TimeDelta::minutes(5)));
        assert!(is_online(Some(600), TimeDelta::minutes(29)));
        assert!(!is_online(Some(600), TimeDelta::minutes(30)));
    }
}
