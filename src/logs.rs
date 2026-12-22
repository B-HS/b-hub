use serde_json::Value;
use sqlx::MySqlPool;

#[derive(Clone, Copy, Debug)]
#[repr(i16)]
pub enum Severity {
    Warn = 30,
    Error = 40,
}

pub struct NewLogEvent<'a> {
    pub service: &'a str,
    pub error_code: &'a str,
    pub error_description: Option<&'a str>,
    pub severity: Severity,
    pub source: &'a str,
    pub correlation_id: Option<&'a str>,
    pub ingest_ip: Option<&'a str>,
    pub details: Value,
}

pub async fn insert(database: &MySqlPool, event: &NewLogEvent<'_>) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO log_events (service, error_code, error_description, severity, source, correlation_id, ingest_ip, details)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        event.service,
        event.error_code,
        event.error_description,
        event.severity as i16,
        event.source,
        event.correlation_id,
        event.ingest_ip,
        event.details,
    )
    .execute(database)
    .await?;
    Ok(())
}
