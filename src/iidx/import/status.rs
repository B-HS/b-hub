use serde::Serialize;

use super::{
    Channel,
    input::{NotesRadar, Player},
};
use crate::{
    iidx::{Iidx, error::Result},
    time::Timestamp,
};

/// The last import of somebody, or nothing.
#[derive(Debug, Serialize)]
pub struct ImportStatus {
    latest: Option<LatestImport>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestImport {
    received_count: i32,
    matched_count: i32,
    changed_count: i32,
    imported_at: Timestamp,
    channel: Channel,
    player: Player,
    notes_radar: Option<NotesRadar>,
}

impl NotesRadar {
    /// Without a single value there is nothing to draw.
    pub fn known(self) -> Option<Self> {
        let values = [self.notes, self.chord, self.peak, self.charge, self.scratch, self.soflan];
        values.iter().any(Option::is_some).then_some(self)
    }
}

impl Iidx {
    /// Tells when somebody last imported records. The player is from the last import that knew them, which can be an older one.
    pub async fn import_status(&self, account_id: &str) -> Result<ImportStatus> {
        let row = sqlx::query!(
            r#"SELECT latest.received_count, latest.matched_count, latest.changed_count, latest.created_at,
                      latest.channel AS "channel: Channel",
                      known.dj_name, known.iidx_id, known.dan_rank, known.dj_point, known.play_count_sp, known.play_count_dp,
                      known.radar_notes, known.radar_chord, known.radar_peak, known.radar_charge, known.radar_scratch, known.radar_soflan
               FROM (SELECT * FROM iidx_import WHERE account_id = ? ORDER BY id DESC LIMIT 1) AS latest
               JOIN iidx_import AS known ON known.id = COALESCE(
                   (SELECT id FROM iidx_import WHERE account_id = ? AND dj_name IS NOT NULL ORDER BY id DESC LIMIT 1), latest.id)"#,
            account_id,
            account_id
        );
        let row = row.fetch_optional(&self.services.database).await?;
        let latest = row.map(|row| LatestImport {
            received_count: row.received_count,
            matched_count: row.matched_count,
            changed_count: row.changed_count,
            imported_at: row.created_at,
            channel: row.channel,
            player: Player {
                dj_name: row.dj_name,
                iidx_id: row.iidx_id,
                dan_rank: row.dan_rank,
                dj_point: row.dj_point,
                play_count_sp: row.play_count_sp,
                play_count_dp: row.play_count_dp,
            },
            notes_radar: NotesRadar {
                notes: row.radar_notes,
                chord: row.radar_chord,
                peak: row.radar_peak,
                charge: row.radar_charge,
                scratch: row.radar_scratch,
                soflan: row.radar_soflan,
            }
            .known(),
        });
        Ok(ImportStatus { latest })
    }
}
