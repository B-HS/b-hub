use serde::Serialize;
use serde_json::Value;
use sqlx::{MySqlConnection, query};

use super::{
    Result, Trip,
    content::{
        Attachment, Basics, Booking, Destination, EditedBooking, EditedSection, Flight, InfoSection, Lodging, ScheduleKind, SidebarLink,
        Source, check_keys,
    },
    error::retry,
    input::{Checked, Fields, INVALID, Issue, list, uuid},
    kind::{Replacements, save_kinds},
    lock,
    record::{Edited, reconcile, update},
    touch,
    upload::{check_uploads, find_attached, release, released},
};
use crate::time::Timestamp;

const MAX_KINDS: usize = 12;

/// One part of the content of a trip, as a form of the editor submits it.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Change {
    Basics {
        #[serde(flatten)]
        basics: Basics,
        destinations: Vec<Edited<Destination>>,
    },
    Flights(Vec<Edited<Flight>>),
    Lodgings(Vec<Edited<Lodging>>),
    #[serde(rename_all = "camelCase")]
    Sidebar {
        sidebar_note: Option<String>,
        links: Vec<Edited<SidebarLink>>,
    },
    Bookings(Vec<EditedBooking>),
    InfoSections(Vec<EditedSection>),
    ScheduleKinds {
        kinds: Vec<Edited<ScheduleKind>>,
        replacements: Replacements,
    },
}

/// The identifiers of the rows in the order in which they were submitted, which the form needs for its next save.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedIds {
    pub ids: Vec<String>,
    /// Those below each booking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment_ids: Option<Vec<Vec<String>>>,
    /// Those below each section.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_ids: Option<Vec<Vec<String>>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    #[serde(flatten)]
    pub ids: SavedIds,
    pub updated_at: Timestamp,
}

impl From<Vec<String>> for SavedIds {
    fn from(ids: Vec<String>) -> Self {
        Self { ids, ..Self::default() }
    }
}

impl Change {
    pub fn basics(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let basics = Basics::read(fields, Source::Form)?;
        let destinations = fields.required_list("destinations", 20)?;
        basics.check(Source::Form)?;
        Ok(Self::Basics { basics, destinations })
    }

    pub fn flights(value: &Value) -> Checked<Self> {
        list(value, 0..=20).map(Self::Flights)
    }

    pub fn lodgings(value: &Value) -> Checked<Self> {
        list(value, 0..=20).map(Self::Lodgings)
    }

    pub fn sidebar(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self::Sidebar {
            sidebar_note: fields.optional_text("sidebarNote", 500)?,
            links: fields.required_list("links", 30)?,
        })
    }

    pub fn bookings(value: &Value) -> Checked<Self> {
        list(value, 0..=100).map(Self::Bookings)
    }

    pub fn info_sections(value: &Value) -> Checked<Self> {
        list(value, 0..=50).map(Self::InfoSections)
    }

    pub fn schedule_kinds(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let kinds: Vec<Edited<ScheduleKind>> = fields.required_list("kinds", usize::MAX)?;
        if kinds.is_empty() {
            return Err(Issue("validation.kindsMin"));
        }
        if kinds.len() > MAX_KINDS {
            return Err(Issue("validation.kindsMax"));
        }
        check_keys(kinds.iter().map(|kind| &kind.row))?;
        let replacements = match fields.get("replacements") {
            Some(replacements) => {
                let pairs = replacements.as_object().ok_or(INVALID)?.iter();
                let read = |(removed, kept): (&String, &Value)| Ok((uuid(removed)?, uuid(kept.as_str().ok_or(INVALID)?)?));
                pairs.map(read).collect::<Checked<_>>()?
            }
            None => Replacements::new(),
        };
        Ok(Self::ScheduleKinds { kinds, replacements })
    }

    /// Saves the change and returns the keys of uploads that are not shown anymore as well.
    async fn apply(&self, connection: &mut MySqlConnection, trip_id: &str, user_id: &str) -> Result<(SavedIds, Vec<String>)> {
        let ids = match self {
            Self::Basics { basics, destinations } => {
                update(connection, trip_id, basics, None).await?;
                reconcile(connection, trip_id, destinations).await?
            }
            Self::Flights(flights) => reconcile(connection, trip_id, flights).await?,
            Self::Lodgings(lodgings) => reconcile(connection, trip_id, lodgings).await?,
            Self::Sidebar { sidebar_note, links } => {
                query!("UPDATE trip_trip SET sidebar_note = ? WHERE id = ?", sidebar_note, trip_id)
                    .execute(&mut *connection)
                    .await?;
                reconcile(connection, trip_id, links).await?
            }
            Self::Bookings(bookings) => {
                check_uploads(connection, trip_id, user_id, bookings).await?;
                return Ok(save_bookings(connection, trip_id, bookings).await?);
            }
            Self::InfoSections(sections) => return Ok((save_sections(connection, trip_id, sections).await?, Vec::new())),
            Self::ScheduleKinds { kinds, replacements } => save_kinds(connection, trip_id, kinds, replacements).await?,
        };
        Ok((ids.into(), Vec::new()))
    }
}

impl Trip {
    /// Saves one part of a trip while nobody else can change the trip, and raises its revision.
    pub async fn save(&self, trip_id: &str, user_id: &str, change: &Change) -> Result<Saved> {
        let (saved, released) = retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            let (ids, released) = change.apply(&mut transaction, trip_id, user_id).await?;
            let updated_at = touch(&mut transaction, trip_id).await?;
            transaction.commit().await?;
            Ok((Saved { ids, updated_at }, released))
        })
        .await?;
        release(&released);
        Ok(saved)
    }
}

pub async fn save_bookings(
    connection: &mut MySqlConnection,
    trip_id: &str,
    bookings: &[EditedBooking],
) -> sqlx::Result<(SavedIds, Vec<String>)> {
    let attached = find_attached(connection, trip_id).await?;
    let rows: Vec<Edited<Booking>> = bookings.iter().map(|booking| booking.booking.clone()).collect();
    let ids = reconcile(connection, trip_id, &rows).await?;
    let mut attachment_ids = Vec::with_capacity(ids.len());
    for (id, booking) in ids.iter().zip(bookings) {
        attachment_ids.push(reconcile::<Attachment>(connection, id, &booking.attachments).await?);
    }
    let released = if attached.is_empty() {
        Vec::new()
    } else {
        released(attached, &find_attached(connection, trip_id).await?)
    };
    let saved = SavedIds {
        ids,
        attachment_ids: Some(attachment_ids),
        block_ids: None,
    };
    Ok((saved, released))
}

pub async fn save_sections(connection: &mut MySqlConnection, trip_id: &str, sections: &[EditedSection]) -> sqlx::Result<SavedIds> {
    let rows: Vec<Edited<InfoSection>> = sections.iter().map(|section| section.section.clone()).collect();
    let ids = reconcile(connection, trip_id, &rows).await?;
    let mut block_ids = Vec::with_capacity(ids.len());
    for (id, section) in ids.iter().zip(sections) {
        block_ids.push(reconcile(connection, id, &section.blocks).await?);
    }
    Ok(SavedIds {
        ids,
        attachment_ids: None,
        block_ids: Some(block_ids),
    })
}
