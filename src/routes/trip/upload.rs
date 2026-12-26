use axum::{
    extract::{FromRequest, Multipart, Request, State},
    http::{HeaderMap, StatusCode, header::CONTENT_LENGTH},
};

use super::visitor::{FromOwnPage, TripUser};
use crate::{
    response::Success,
    trip::{EMPTY, INVALID, MAX_PICTURE_BYTES, NewPicture, Result, SavedPicture, TOO_LARGE, Trip},
};

/// The form around a picture is a little larger than the picture.
pub const MAX_BODY_BYTES: usize = MAX_PICTURE_BYTES + 64 * 1024;

pub async fn create(State(trip): State<Trip>, user: TripUser, _: FromOwnPage, request: Request) -> Result<Success<SavedPicture>> {
    trip.require_picture_storage()?;
    if content_length(request.headers()).is_some_and(|length| length > MAX_BODY_BYTES as u64) {
        return Err(TOO_LARGE.into());
    }
    let new = read_form(request).await?;
    trip.save_picture(user.id, new).await.map(Success)
}

fn content_length(headers: &HeaderMap) -> Option<u64> {
    headers.get(CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

/// Reads the first field of each name, as browsers do. What is wrong with the purpose counts first.
async fn read_form(request: Request) -> Result<NewPicture> {
    let mut form = Multipart::from_request(request, &()).await.map_err(|_| INVALID)?;
    let refuse = |status: StatusCode| {
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            TOO_LARGE
        } else {
            INVALID
        }
    };
    let (mut kind, mut file) = (None, None);
    while let Some(field) = form.next_field().await.map_err(|error| refuse(error.status()))? {
        let is_file = field.file_name().is_some();
        match field.name() {
            Some("purpose") if kind.is_none() => {
                let purpose = field.text().await.map_err(|error| refuse(error.status()))?;
                kind = Some(purpose.parse().ok().filter(|_| !is_file));
            }
            Some("file") if file.is_none() => {
                let declared_type = field.content_type().unwrap_or_default().to_ascii_lowercase();
                let content = field.bytes().await.map_err(|error| refuse(error.status()))?;
                file = Some(is_file.then_some((declared_type, content)));
            }
            _ => {}
        }
    }
    let kind = kind.flatten().ok_or(INVALID)?;
    let (declared_type, content) = file.flatten().ok_or(EMPTY)?;
    Ok(NewPicture {
        kind,
        declared_type,
        content,
    })
}
