use std::collections::HashMap;

use sqlx::{MySql, MySqlConnection, QueryBuilder, query};

use super::{Result, TripError, content::EditedBooking, record::push_list};

/// The pictures that the bookings of a trip show: the upload and its key in the storage, by attachment.
pub type AttachedUploads = HashMap<String, (String, String)>;

/// Takes the keys of uploads that a trip has stopped showing. Their files are only deleted together with the check that nothing else
/// shows them, which belongs to the scheduled purge. Until then they stay.
pub fn release(keys: &[String]) {
    if !keys.is_empty() {
        tracing::debug!(count = keys.len(), "uploads were released");
    }
}

pub async fn find_attached(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<AttachedUploads> {
    let rows = query!(
        "SELECT attachment.id, upload.id AS upload_id, upload.`key` AS upload_key FROM trip_booking_attachment AS attachment
         JOIN trip_booking AS booking ON booking.id = attachment.booking_id
         JOIN trip_upload AS upload ON upload.id = attachment.upload_id
         WHERE booking.trip_id = ?",
        trip_id
    )
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, (row.upload_id, row.upload_key))).collect())
}

/// The keys of the uploads whose attachments were removed or show something else now.
pub fn released(before: AttachedUploads, after: &AttachedUploads) -> Vec<String> {
    let gone = before
        .into_iter()
        .filter(|(id, (upload_id, _))| after.get(id).is_none_or(|(now, _)| now != upload_id));
    gone.map(|(_, (_, key))| key).collect()
}

/// Only takes uploads of the visitor and those that the trip already shows.
pub async fn check_uploads(connection: &mut MySqlConnection, trip_id: &str, user_id: &str, bookings: &[EditedBooking]) -> Result<()> {
    let attachments = bookings.iter().flat_map(|booking| &booking.attachments);
    let ids: Vec<_> = attachments.filter_map(|attachment| attachment.row.upload_id.clone()).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut query: QueryBuilder<MySql> = QueryBuilder::new("SELECT id FROM trip_upload WHERE id IN ");
    push_list(&mut query, &ids);
    query.push(" AND (owner_id = ").push_bind(user_id);
    query.push(" OR id IN (SELECT attachment.upload_id FROM trip_booking_attachment AS attachment JOIN trip_booking AS booking ON booking.id = attachment.booking_id WHERE booking.trip_id = ");
    query.push_bind(trip_id).push("))");
    let usable: Vec<String> = query.build_query_scalar().fetch_all(connection).await?;
    let is_usable = |id: &String| usable.iter().any(|usable| usable.eq_ignore_ascii_case(id));
    if ids.iter().all(is_usable) {
        Ok(())
    } else {
        Err(TripError::invalid("error.uploadNotFound"))
    }
}
